//! Surface bodies (open shells) and the operations of the SURFACE tab:
//! patch, loft, offset, thicken, stitch, unstitch and reverse normal.
//! Extrude and revolve of open curves live next to their solid versions
//! ([`crate::extrude::extrude_surface`], [`crate::revolve::revolve_surface`]).

use crate::builder::{build_shells, curve_to_3d, key2, loop_uv_area, name_from, orient_loop};
use crate::{ModelError, ModelResult};
use cad_brep::{Body, EdgeId, FaceId, LoopId, TopoName, VertexId};
use cad_geom::curve3::{Circle3, Line3};
use cad_geom::pcurve::linear_uv;
use cad_geom::{Curve2, Curve3, Nurbs, NurbsSurface, Surface, TessTol};
use cad_math::{DVec4, Frame, Interval, Point2, Point3, Tolerance, Transform, Vec2, Vec3};
use cad_sketch::{Profile, ProfileSegment};
use std::collections::HashMap;

mod bspline;

// ---------------------------------------------------------------------
// Chains of sketch curves
// ---------------------------------------------------------------------

/// Orders sketch curve pieces into chains joined head to tail: every
/// closed piece (a circle, a closed spline) is a chain of its own, open
/// pieces sharing end points join. Open chains come first, from their free
/// ends. Curves that branch (three or more meeting at a point) are refused.
pub fn chain_segments(
    segs: Vec<ProfileSegment>,
    tol: &Tolerance,
) -> ModelResult<Vec<Vec<ProfileSegment>>> {
    let merge = tol.linear.max(1e-9) * 100.0;
    let mut nodes: Vec<Point2> = Vec::new();
    let mut node_of = |p: Point2| -> usize {
        if let Some(i) = nodes.iter().position(|q| q.distance(p) <= merge) {
            return i;
        }
        nodes.push(p);
        nodes.len() - 1
    };
    let mut closed: Vec<Vec<ProfileSegment>> = Vec::new();
    let mut open: Vec<(usize, usize, ProfileSegment)> = Vec::new();
    for s in segs {
        let (a, b) = (s.start(), s.end());
        if a.distance(b) <= merge {
            closed.push(vec![s]);
            continue;
        }
        let na = node_of(a);
        let nb = node_of(b);
        open.push((na, nb, s));
    }
    let mut degree = vec![0usize; nodes.len()];
    for (a, b, _) in &open {
        degree[*a] += 1;
        degree[*b] += 1;
    }
    if let Some(n) = degree.iter().position(|&d| d > 2) {
        return Err(ModelError::InvalidProfile(format!(
            "the curves branch at ({:.3}, {:.3}); pick curves that form chains",
            nodes[n].x, nodes[n].y
        )));
    }
    let mut used = vec![false; open.len()];
    let mut chains = Vec::new();
    let starts: Vec<usize> = (0..nodes.len())
        .filter(|&n| degree[n] == 1)
        .chain(0..nodes.len())
        .collect();
    for start in starts {
        let mut chain = Vec::new();
        let mut at = start;
        while let Some(i) =
            (0..open.len()).find(|&i| !used[i] && (open[i].0 == at || open[i].1 == at))
        {
            used[i] = true;
            let mut s = open[i].2.clone();
            let next = if open[i].0 == at {
                open[i].1
            } else {
                s.reversed = !s.reversed;
                open[i].0
            };
            chain.push(s);
            at = next;
            if at == start {
                break;
            }
        }
        if !chain.is_empty() {
            chains.push(chain);
        }
    }
    chains.extend(closed);
    Ok(chains)
}

/// The pieces of sketch curves a surface feature builds on: the given
/// curve entities, or every curve that is neither construction geometry
/// nor a centerline when `ids` is empty. Ellipses become exact rational
/// B-splines (the side-face builders take lines, arcs and B-splines).
pub fn sketch_segments(
    sketch: &cad_sketch::Sketch,
    ids: &[cad_sketch::EntityId],
) -> Vec<ProfileSegment> {
    let chosen: Vec<cad_sketch::EntityId> = if ids.is_empty() {
        sketch
            .curves()
            .filter(|&id| !sketch.is_construction(id) && !sketch.is_centerline(id))
            .collect()
    } else {
        ids.iter()
            .copied()
            .filter(|&id| sketch.is_curve(id))
            .collect()
    };
    let mut out = Vec::with_capacity(chosen.len());
    for id in chosen {
        let Some(g) = sketch.curve(id) else {
            continue;
        };
        let (curve, interval) = match &g.curve {
            Curve2::Ellipse(e) => {
                let (t0, t1) = if e.cw {
                    (-g.interval.t1, -g.interval.t0)
                } else {
                    (g.interval.t0, g.interval.t1)
                };
                match cad_sketch::profile::ellipse_arc_nurbs(e, t0, t1) {
                    Some(n) => (Curve2::BSpline(n), Interval::raw(0.0, 1.0)),
                    None => continue,
                }
            }
            Curve2::Polyline(_) => continue,
            c => (c.clone(), g.interval),
        };
        out.push(ProfileSegment {
            entity: id,
            curve,
            interval,
            reversed: false,
        });
    }
    out
}

/// Is a chain closed (its end meets its start)?
pub fn chain_is_closed(chain: &[ProfileSegment], tol: &Tolerance) -> bool {
    match (chain.first(), chain.last()) {
        (Some(a), Some(b)) => a.start().distance(b.end()) <= tol.linear.max(1e-9) * 100.0,
        _ => false,
    }
}

// ---------------------------------------------------------------------
// Patch
// ---------------------------------------------------------------------

/// Patch: a planar surface body filling a closed sketch profile (its holes
/// stay open).
pub fn patch(profile: &Profile, frame: &Frame, feature: u32, tol: Tolerance) -> ModelResult<Body> {
    if profile.outer.is_empty() {
        return Err(ModelError::Degenerate("empty profile".into()));
    }
    let mut body = Body {
        tol,
        ..Default::default()
    };
    let face = body.add_face(Surface::plane(*frame), true, TopoName::new(feature, 1));
    let merge = tol.linear.max(1e-9) * 10.0;
    let mut verts: HashMap<(i64, i64), VertexId> = HashMap::new();
    let mut vertex = |body: &mut Body, p: Point2| -> VertexId {
        let key = key2(p, merge);
        *verts.entry(key).or_insert_with(|| {
            let tag = ((key.0 as u64) << 32) ^ (key.1 as u64 & 0xffff_ffff);
            body.add_vertex(frame.uv_to_world(p), name_from(feature, "patch_v", &[tag]))
        })
    };
    for (li, lp) in profile.loops().enumerate() {
        let l = body.add_loop(face, li == 0);
        for (si, seg) in lp.iter().enumerate() {
            let keys = [seg.entity.0 as u64, li as u64, si as u64];
            let a = vertex(&mut body, seg.curve.eval(seg.interval.t0));
            let b = vertex(&mut body, seg.curve.eval(seg.interval.t1));
            let e = body.add_edge(
                curve_to_3d(&seg.curve, frame, 0.0),
                seg.interval,
                a,
                b,
                name_from(feature, "patch_edge", &keys),
            );
            body.add_coedge(l, e, !seg.reversed, seg.curve.clone());
        }
        orient_loop(&mut body, l);
    }
    build_shells(&mut body);
    Ok(body)
}

// ---------------------------------------------------------------------
// Loft
// ---------------------------------------------------------------------

/// A loft section: a chain of sketch curves (ordered head to tail, see
/// [`chain_segments`]) and the plane of its sketch.
#[derive(Clone, Debug)]
pub struct LoftSection<'a> {
    /// The curves.
    pub chain: &'a [ProfileSegment],
    /// Sketch placement.
    pub frame: Frame,
}

/// One curve piece of a section in space, traversed over `s ∈ [0, 1]`.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub(crate) curve: Curve3,
    pub(crate) interval: Interval,
    pub(crate) reversed: bool,
}

impl Piece {
    /// A sketch curve piece placed in space.
    pub(crate) fn of(seg: &ProfileSegment, frame: &Frame) -> Self {
        Piece {
            curve: curve_to_3d(&seg.curve, frame, 0.0),
            interval: seg.interval,
            reversed: seg.reversed,
        }
    }
    /// Unit tangent in traversal direction.
    pub(crate) fn tangent(&self, s: f64) -> Vec3 {
        let s = if self.reversed { 1.0 - s } else { s };
        let t = self.curve.tangent(self.interval.lerp(s));
        if self.reversed { -t } else { t }
    }
    /// How many samples skin this piece faithfully: two for a line.
    pub(crate) fn sample_count(&self) -> usize {
        match &self.curve {
            Curve3::Line(_) => 2,
            Curve3::BSpline(n) => (4 * n.ctrl.len() + 1).clamp(25, 97),
            _ => 25,
        }
    }
    pub(crate) fn at(&self, s: f64) -> Point3 {
        let s = if self.reversed { 1.0 - s } else { s };
        self.curve.eval(self.interval.lerp(s))
    }
    pub(crate) fn is_line(&self) -> bool {
        matches!(self.curve, Curve3::Line(_))
    }
    /// Samples a dense polyline in traversal order.
    pub(crate) fn polyline(&self) -> Vec<Point3> {
        let tess = TessTol {
            chord: 0.005,
            angle: 5f64.to_radians(),
            max_len: 0.0,
        };
        let mut ts = self.curve.tessellate(self.interval, &tess);
        if self.reversed {
            ts.reverse();
        }
        ts.into_iter().map(|t| self.curve.eval(t)).collect()
    }
}

/// Loft: a surface through two or more sections, in order. Sections with
/// the same number of curves are joined curve by curve (a face per curve,
/// so a square to a square gives four flat faces); otherwise each section
/// is resampled into one smooth curve and the loft is a single face. Two
/// sections give a ruled surface. With `solid`, closed sections are capped
/// with their planar regions and the result is a solid.
pub fn loft(
    sections: &[LoftSection],
    solid: bool,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    if sections.len() < 2 {
        return Err(ModelError::Degenerate(
            "a loft needs two or more sections".into(),
        ));
    }
    let merge = tol.linear.max(1e-9) * 100.0;
    let mut secs: Vec<Vec<Piece>> = Vec::with_capacity(sections.len());
    for s in sections {
        if s.chain.is_empty() {
            return Err(ModelError::Degenerate("an empty loft section".into()));
        }
        secs.push(
            s.chain
                .iter()
                .map(|seg| Piece {
                    curve: curve_to_3d(&seg.curve, &s.frame, 0.0),
                    interval: seg.interval,
                    reversed: seg.reversed,
                })
                .collect(),
        );
    }
    let is_closed = |sec: &[Piece]| sec[0].at(0.0).distance(sec[sec.len() - 1].at(1.0)) <= merge;
    let closed = is_closed(&secs[0]);
    if secs.iter().any(|s| is_closed(s) != closed) {
        return Err(ModelError::InvalidProfile(
            "loft sections must be all open or all closed".into(),
        ));
    }
    if solid && !closed {
        return Err(ModelError::InvalidProfile(
            "a solid loft needs closed sections".into(),
        ));
    }
    // Run every section the same way as the one before it.
    for k in 1..secs.len() {
        let (prev, cur) = (&secs[k - 1], &secs[k]);
        let flip = if closed {
            let n0 = newell(&prev.iter().flat_map(Piece::polyline).collect::<Vec<_>>());
            let n1 = newell(&cur.iter().flat_map(Piece::polyline).collect::<Vec<_>>());
            n0.dot(n1) < 0.0
        } else {
            let (a0, a1) = (prev[0].at(0.0), prev[prev.len() - 1].at(1.0));
            let (b0, b1) = (cur[0].at(0.0), cur[cur.len() - 1].at(1.0));
            a0.distance(b0) + a1.distance(b1) > a0.distance(b1) + a1.distance(b0)
        };
        if flip {
            let cur = &mut secs[k];
            cur.reverse();
            for p in cur.iter_mut() {
                p.reversed = !p.reversed;
            }
        }
    }
    let count = secs[0].len();
    let piecewise = secs.iter().all(|s| s.len() == count);
    // Sample points per piece: [section][piece][sample].
    let mut samples: Vec<Vec<Vec<Point3>>> = Vec::with_capacity(secs.len());
    if piecewise {
        if closed && count > 1 {
            // Line the pieces up: rotate each section to start nearest the
            // previous one's start.
            for k in 1..secs.len() {
                let best = (0..count)
                    .min_by(|&a, &b| {
                        let cost = |r: usize| -> f64 {
                            (0..count)
                                .map(|p| {
                                    secs[k][(p + r) % count]
                                        .at(0.0)
                                        .distance(secs[k - 1][p].at(0.0))
                                })
                                .sum()
                        };
                        cost(a).total_cmp(&cost(b))
                    })
                    .unwrap_or(0);
                secs[k].rotate_left(best);
            }
        }
        let n_of: Vec<usize> = (0..count)
            .map(|p| {
                if secs.iter().all(|s| s[p].is_line()) {
                    2
                } else {
                    let ctrl = secs
                        .iter()
                        .map(|s| match &s[p].curve {
                            Curve3::BSpline(n) => n.ctrl.len(),
                            _ => 0,
                        })
                        .max()
                        .unwrap_or(0);
                    (4 * ctrl + 1).clamp(25, 97)
                }
            })
            .collect();
        for sec in &secs {
            samples.push(
                sec.iter()
                    .enumerate()
                    .map(|(p, piece)| {
                        let n = n_of[p];
                        (0..n)
                            .map(|i| piece.at(i as f64 / (n - 1) as f64))
                            .collect()
                    })
                    .collect(),
            );
        }
    } else {
        // One smooth curve per section, resampled by arc length.
        let n = (16 * secs.iter().map(Vec::len).max().unwrap_or(1) + 1).clamp(33, 129);
        let mut prev_start: Option<Point3> = None;
        for sec in &secs {
            let mut poly: Vec<Point3> = Vec::new();
            for piece in sec {
                for p in piece.polyline() {
                    if poly.last().is_none_or(|q| q.distance(p) > 1e-12) {
                        poly.push(p);
                    }
                }
            }
            if closed {
                if poly.len() > 1 && poly[0].distance(poly[poly.len() - 1]) <= merge {
                    poly.pop();
                }
                if let Some(s0) = prev_start {
                    let i = (0..poly.len())
                        .min_by(|&a, &b| poly[a].distance(s0).total_cmp(&poly[b].distance(s0)))
                        .unwrap_or(0);
                    poly.rotate_left(i);
                }
                poly.push(poly[0]);
            }
            prev_start = Some(poly[0]);
            samples.push(vec![resample(&poly, n)]);
        }
    }
    build_loft(&samples, sections, closed, solid, feature, tol)
}

/// Newell normal of a polygon (unnormalised).
fn newell(poly: &[Point3]) -> Vec3 {
    let mut n = Vec3::ZERO;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        n += Vec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    n
}

/// `n` points evenly spaced by arc length along a polyline.
fn resample(poly: &[Point3], n: usize) -> Vec<Point3> {
    let mut acc = vec![0.0];
    for w in poly.windows(2) {
        acc.push(acc[acc.len() - 1] + w[0].distance(w[1]));
    }
    let total = *acc.last().unwrap_or(&0.0);
    let mut out = Vec::with_capacity(n);
    let mut j = 0;
    for i in 0..n {
        let s = total * i as f64 / (n - 1) as f64;
        while j + 2 < acc.len() && acc[j + 1] < s {
            j += 1;
        }
        let seg = (acc[j + 1] - acc[j]).max(1e-300);
        let f = ((s - acc[j]) / seg).clamp(0.0, 1.0);
        out.push(poly[j].lerp(poly[j + 1], f));
    }
    out
}

fn uniform_params(n: usize) -> Vec<f64> {
    (0..n).map(|i| i as f64 / (n - 1) as f64).collect()
}

/// A curve interpolating `pts` at `params`: straight for two points.
pub(crate) fn interp(pts: &[Point3], params: &[f64]) -> ModelResult<Nurbs> {
    let degree = if pts.len() == 2 { 1 } else { 3 };
    Nurbs::interpolate_with_params(pts, params, degree)
        .map_err(|e| ModelError::Degenerate(format!("cannot fit a curve: {e}")))
}

fn build_loft(
    samples: &[Vec<Vec<Point3>>],
    sections: &[LoftSection],
    closed: bool,
    solid: bool,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    let k_count = samples.len();
    let pieces = samples[0].len();
    // Parameters across the sections: averaged chord lengths.
    let mut vparams = vec![0.0; k_count];
    for k in 1..k_count {
        let mut d = 0.0;
        let mut m = 0;
        for p in 0..pieces {
            for (a, b) in samples[k - 1][p].iter().zip(&samples[k][p]) {
                d += a.distance(*b);
                m += 1;
            }
        }
        vparams[k] = vparams[k - 1] + (d / m.max(1) as f64).max(1e-9);
    }
    let total = vparams[k_count - 1];
    for v in &mut vparams {
        *v /= total;
    }
    let mut body = Body {
        tol,
        ..Default::default()
    };
    let sk = skin(&mut body, samples, &vparams, closed, feature, 0)?;
    if solid {
        let frames = (sections[0].frame, sections[k_count - 1].frame);
        cap(&mut body, &[sk], frames, feature);
    }
    build_shells(&mut body);
    if solid {
        make_outward(&mut body);
    }
    Ok(body)
}

/// The boundary of a skinned loop: its first and last section edges and
/// curves, per piece.
pub(crate) struct Skin {
    bottoms: Vec<EdgeId>,
    tops: Vec<EdgeId>,
    first: Vec<Nurbs>,
    last: Vec<Nurbs>,
}

/// Skins one loop: `samples[section][piece][point]` (every section with
/// the same piece and point counts) at section parameters `vparams` (0
/// to 1). A face per piece; rails between pieces; `closed` loops share the
/// first rail.
pub(crate) fn skin(
    body: &mut Body,
    samples: &[Vec<Vec<Point3>>],
    vparams: &[f64],
    closed: bool,
    feature: u32,
    tag: u64,
) -> ModelResult<Skin> {
    let k_count = samples.len();
    let pieces = samples[0].len();
    let degree_v = (k_count - 1).min(3);
    // Per piece: the section curves and the skinned surface.
    let mut curves: Vec<Vec<Nurbs>> = Vec::with_capacity(pieces);
    let mut surfaces: Vec<NurbsSurface> = Vec::with_capacity(pieces);
    let mut rails: Vec<Nurbs> = Vec::with_capacity(pieces + 1);
    for p in 0..pieces {
        let params = uniform_params(samples[0][p].len());
        let cs: Vec<Nurbs> = (0..k_count)
            .map(|k| interp(&samples[k][p], &params))
            .collect::<ModelResult<_>>()?;
        let nu = cs[0].ctrl.len();
        let mut ctrl = vec![DVec4::ZERO; nu * k_count];
        let mut knots_v = Vec::new();
        let mut first_col: Vec<DVec4> = Vec::new();
        let mut last_col: Vec<DVec4> = Vec::new();
        for i in 0..nu {
            let column: Vec<Point3> = cs.iter().map(|c| c.point(i)).collect();
            let q = Nurbs::interpolate_with_params(&column, vparams, degree_v)
                .map_err(|e| ModelError::Degenerate(format!("cannot skin the sections: {e}")))?;
            for (j, c) in q.ctrl.iter().enumerate() {
                ctrl[i * k_count + j] = *c;
            }
            if i == 0 {
                first_col = q.ctrl.clone();
            }
            if i + 1 == nu {
                last_col = q.ctrl.clone();
            }
            knots_v = q.knots;
        }
        let rail = |c: Vec<DVec4>| Nurbs {
            degree: degree_v,
            knots: knots_v.clone(),
            ctrl: c,
        };
        rails.push(rail(first_col));
        if p + 1 == pieces {
            rails.push(rail(last_col));
        }
        surfaces.push(NurbsSurface {
            degree_u: cs[0].degree,
            degree_v,
            knots_u: cs[0].knots.clone(),
            knots_v: knots_v.clone(),
            nu,
            nv: k_count,
            ctrl,
        });
        curves.push(cs);
    }
    let unit = Interval::raw(0.0, 1.0);
    let vcount = if closed { pieces } else { pieces + 1 };
    let key = |p: usize| [tag, p as u64];
    let mut vb = Vec::with_capacity(vcount);
    let mut vt = Vec::with_capacity(vcount);
    for p in 0..vcount {
        vb.push(body.add_vertex(rails[p].eval(0.0), name_from(feature, "loft_vb", &key(p))));
        vt.push(body.add_vertex(rails[p].eval(1.0), name_from(feature, "loft_vt", &key(p))));
    }
    let vi = |p: usize| if closed { p % pieces } else { p };
    let rail_edges: Vec<EdgeId> = (0..vcount)
        .map(|p| {
            body.add_edge(
                Curve3::BSpline(rails[p].clone()),
                unit,
                vb[p],
                vt[p],
                name_from(feature, "loft_rail", &key(p)),
            )
        })
        .collect();
    let mut out = Skin {
        bottoms: Vec::with_capacity(pieces),
        tops: Vec::with_capacity(pieces),
        first: Vec::with_capacity(pieces),
        last: Vec::with_capacity(pieces),
    };
    for (p, (cs, surface)) in curves.into_iter().zip(surfaces).enumerate() {
        let b = body.add_edge(
            Curve3::BSpline(cs[0].clone()),
            unit,
            vb[vi(p)],
            vb[vi(p + 1)],
            name_from(feature, "loft_bottom", &key(p)),
        );
        let t = body.add_edge(
            Curve3::BSpline(cs[k_count - 1].clone()),
            unit,
            vt[vi(p)],
            vt[vi(p + 1)],
            name_from(feature, "loft_top", &key(p)),
        );
        let face = body.add_face(
            Surface::BSpline(surface),
            true,
            name_from(feature, "loft", &key(p)),
        );
        let l = body.add_loop(face, true);
        body.add_coedge(l, b, true, linear_uv(Vec2::ZERO, Vec2::X, unit));
        body.add_coedge(
            l,
            rail_edges[vi(p + 1)],
            true,
            linear_uv(Vec2::X, Vec2::ONE, unit),
        );
        body.add_coedge(l, t, false, linear_uv(Vec2::Y, Vec2::ONE, unit));
        body.add_coedge(
            l,
            rail_edges[vi(p)],
            false,
            linear_uv(Vec2::ZERO, Vec2::Y, unit),
        );
        out.bottoms.push(b);
        out.tops.push(t);
        let mut cs = cs;
        out.last.push(cs.pop().expect("two or more sections"));
        out.first.push(cs.swap_remove(0));
    }
    Ok(out)
}

/// Caps skinned loops with planar faces at both ends: the first skin is
/// the outer boundary, the others holes. The cap loops run against the
/// skins so the shell is consistently oriented.
pub(crate) fn cap(body: &mut Body, skins: &[Skin], frames: (Frame, Frame), feature: u32) {
    for (top, frame) in [(false, frames.0), (true, frames.1)] {
        let face = body.add_face(
            Surface::plane(frame),
            true,
            TopoName::new(feature, 1 + u64::from(top)),
        );
        let mut outer = None;
        for (si, s) in skins.iter().enumerate() {
            let l = body.add_loop(face, si == 0);
            let (edges, curves) = if top {
                (&s.tops, &s.last)
            } else {
                (&s.bottoms, &s.first)
            };
            let order: Vec<usize> = if top {
                (0..edges.len()).collect()
            } else {
                (0..edges.len()).rev().collect()
            };
            for p in order {
                body.add_coedge(l, edges[p], top, plane_pcurve(&curves[p], &frame));
            }
            outer.get_or_insert(l);
        }
        if let Some(l) = outer {
            fit_sense(body, face, l);
        }
    }
}

/// The image of a curve lying in a plane in the plane's `(u, v)`
/// coordinates (exact: an affine map of the control points).
fn plane_pcurve(c: &Nurbs, frame: &Frame) -> Curve2 {
    let ctrl = c
        .ctrl
        .iter()
        .map(|h| {
            let p = frame.world_to_uv(Vec3::new(h.x, h.y, h.z) / h.w);
            DVec4::new(p.x * h.w, p.y * h.w, 0.0, h.w)
        })
        .collect();
    Curve2::BSpline(Nurbs {
        degree: c.degree,
        knots: c.knots.clone(),
        ctrl,
    })
}

/// Makes a face's orientation follow the direction of its (outer) loop,
/// which was built to agree with the neighbouring faces.
pub(crate) fn fit_sense(body: &mut Body, face: FaceId, l: LoopId) {
    let area = loop_uv_area(body, l);
    body.faces[face].same_sense = area > 0.0;
}

/// Signed volume of a body from a coarse tessellation.
fn signed_volume(body: &Body) -> f64 {
    let mesh = cad_brep::tess::tessellate(body, &TessTol::default());
    cad_brep::mass_props(&mesh).volume
}

/// Turns a closed body inside out when its faces point inwards.
pub(crate) fn make_outward(body: &mut Body) {
    if body.shells.iter().all(|(_, s)| s.closed) && signed_volume(body) < 0.0 {
        body.reverse_all();
    }
}

// ---------------------------------------------------------------------
// Offset
// ---------------------------------------------------------------------

/// Where the faces and edges of an offset came from.
#[derive(Default)]
struct OffsetMap {
    /// New edges made from each source edge (two when the faces on either
    /// side of a sharp edge separate).
    edges: HashMap<EdgeId, Vec<EdgeId>>,
    /// New vertices made from each source vertex.
    vertices: HashMap<VertexId, Vec<VertexId>>,
    /// Did a sharp edge split?
    split: bool,
}

/// Offset: a surface body of the given faces (all faces when `faces` is
/// empty) moved `distance` along their normals. Faces meeting smoothly
/// stay joined; faces meeting at a sharp edge separate there.
pub fn offset_faces(
    body: &Body,
    faces: &[FaceId],
    distance: f64,
    feature: u32,
) -> ModelResult<Body> {
    reject_mesh(body)?;
    let faces: Vec<FaceId> = if faces.is_empty() {
        body.faces.ids()
    } else {
        faces.to_vec()
    };
    let mut out = Body {
        tol: body.tol,
        ..Default::default()
    };
    offset_into(body, &faces, distance, feature, "offset", &mut out)?;
    build_shells(&mut out);
    Ok(out)
}

fn reject_mesh(body: &Body) -> ModelResult<()> {
    if body.is_mesh() {
        return Err(ModelError::MeshBody);
    }
    if body.faces.is_empty() {
        return Err(ModelError::Degenerate("the body has no faces".into()));
    }
    Ok(())
}

/// The surface `distance` from a face along its normal, with the same
/// parameterisation (so the face's pcurves stay valid).
pub(crate) fn offset_surface(body: &Body, face: FaceId, distance: f64) -> ModelResult<Surface> {
    let f = &body.faces[face];
    // Along the surface's own normal.
    let d = if f.same_sense { distance } else { -distance };
    let small = |r: f64| -> ModelResult<f64> {
        if r <= body.tol.linear * 10.0 {
            Err(ModelError::InvalidProfile(
                "the offset is larger than a radius of curvature".into(),
            ))
        } else {
            Ok(r)
        }
    };
    Ok(match &f.surface {
        Surface::Plane(p) => Surface::plane(p.frame.translated(p.frame.z * d)),
        Surface::Cylinder(c) => Surface::cylinder(c.frame, small(c.radius + d)?),
        Surface::Sphere(s) => Surface::sphere(s.frame, small(s.radius + d)?),
        Surface::Torus(t) => Surface::torus(t.frame, t.major, small(t.minor + d)?),
        Surface::Cone(c) => {
            let (sa, ca) = c.half_angle.sin_cos();
            Surface::cone(
                c.frame.translated(-c.frame.z * (d * sa)),
                c.radius + d * ca,
                c.half_angle,
            )
        }
        // A revolution or an extrusion offsets into its own kind; any other
        // B-spline through a grid of points. Both run on past the face so
        // that a neighbour moved outwards still meets the offset.
        Surface::BSpline(s) => {
            let margin = OFFSET_RUN_ON * distance.abs();
            match bspline::offset_structured(s, d, margin, &body.tol) {
                Some(n) => Surface::BSpline(n),
                None => Surface::BSpline(offset_grid(body, face, d, margin)?),
            }
        }
    })
}

/// How far past a B-spline face its offset runs on, in offset distances:
/// far enough for a neighbour that moved out by the same distance to meet
/// it at a slant.
const OFFSET_RUN_ON: f64 = 4.0;

/// A B-spline through a grid of offset points over the face's parameter
/// box, interpolated at the grid's own parameters. The box runs on by
/// about `margin` (a length) where the surface is not closed, past the
/// surface's domain along its end polynomials.
fn offset_grid(body: &Body, face: FaceId, d: f64, margin: f64) -> ModelResult<NurbsSurface> {
    let f = &body.faces[face];
    let Surface::BSpline(src) = &f.surface else {
        unreachable!()
    };
    let (du, dv) = src.domain();
    let mut lo = Vec2::splat(f64::INFINITY);
    let mut hi = Vec2::splat(f64::NEG_INFINITY);
    for &l in &f.loops {
        for p in crate::builder::loop_uv_polygon(body, l) {
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    let (u0, u1) = (lo.x.max(du.t0), hi.x.min(du.t1));
    let (v0, v1) = (lo.y.max(dv.t0), hi.y.min(dv.t1));
    if !(u1 > u0 && v1 > v0) {
        return Err(ModelError::Degenerate("a face with no area".into()));
    }
    // The run-on in parameters, from the mean speed along each direction;
    // none across a seam where the surface closes on itself.
    let same = body.tol.linear * 10.0;
    let probe = |k: usize| k as f64 / 4.0;
    let closed_u = (0..=4).all(|k| {
        let v = dv.lerp(probe(k));
        src.eval(du.t0, v).distance(src.eval(du.t1, v)) <= same
    });
    let closed_v = (0..=4).all(|k| {
        let u = du.lerp(probe(k));
        src.eval(u, dv.t0).distance(src.eval(u, dv.t1)) <= same
    });
    let speed = |along_u: bool| -> f64 {
        let mut s = 0.0;
        for i in 0..=4 {
            for j in 0..=4 {
                let p = src.derivs(du.lerp(probe(i)), dv.lerp(probe(j)), 1);
                s += if along_u { p[1][0] } else { p[0][1] }.length();
            }
        }
        (s / 25.0).max(1e-12)
    };
    // At most half the parameter range each way: a polynomial run on much
    // further strays.
    let run_u = if closed_u {
        0.0
    } else {
        (margin / speed(true)).min(du.length() * 0.5)
    };
    let run_v = if closed_v {
        0.0
    } else {
        (margin / speed(false)).min(dv.length() * 0.5)
    };
    let (u0, u1) = (u0 - run_u, u1 + run_u);
    let (v0, v1) = (v0 - run_v, v1 + run_v);
    let ext = bspline::extended_surface(
        src,
        ((du.t0 - u0).max(0.0), (u1 - du.t1).max(0.0)),
        ((dv.t0 - v0).max(0.0), (v1 - dv.t1).max(0.0)),
    );
    let src = &ext;
    let n_u = (2 * src.nu + 1).clamp(17, 65);
    let n_v = (2 * src.nv + 1).clamp(17, 65);
    let us: Vec<f64> = (0..n_u)
        .map(|i| u0 + (u1 - u0) * i as f64 / (n_u - 1) as f64)
        .collect();
    let vs: Vec<f64> = (0..n_v)
        .map(|j| v0 + (v1 - v0) * j as f64 / (n_v - 1) as f64)
        .collect();
    let points: Vec<Vec<Point3>> = us
        .iter()
        .map(|&u| vs.iter().map(|&v| src.eval(u, v)).collect())
        .collect();
    let mut normals: Vec<Vec<Vec3>> = us
        .iter()
        .map(|&u| vs.iter().map(|&v| src.normal(u, v)).collect())
        .collect();
    // A face closed on itself (a tube lofted or swept from a closed curve)
    // may meet its seam at a slight crease; the two sides then offset
    // apart and the offset tube opens along the seam. Both sides take the
    // mean normal, so the offset closes where the face does.
    let same = body.tol.linear * 10.0;
    let (last_u, last_v) = (n_u - 1, n_v - 1);
    if (0..n_v).all(|j| points[0][j].distance(points[last_u][j]) <= same) {
        for j in 0..n_v {
            let n = (normals[0][j] + normals[last_u][j]).normalize_or_zero();
            normals[0][j] = n;
            normals[last_u][j] = n;
        }
    }
    if (0..n_u).all(|i| points[i][0].distance(points[i][last_v]) <= same) {
        for i in 0..n_u {
            let n = (normals[i][0] + normals[i][last_v]).normalize_or_zero();
            normals[i][0] = n;
            normals[i][last_v] = n;
        }
    }
    let grid: Vec<Vec<Point3>> = points
        .iter()
        .zip(&normals)
        .map(|(ps, ns)| ps.iter().zip(ns).map(|(p, n)| *p + *n * d).collect())
        .collect();
    interpolate_grid(&grid, &us, &vs)
}

/// A bicubic surface interpolating `grid[i][j]` at `(us[i], vs[j])`.
pub(crate) fn interpolate_grid(
    grid: &[Vec<Point3>],
    us: &[f64],
    vs: &[f64],
) -> ModelResult<NurbsSurface> {
    let err = |e: cad_geom::GeomError| ModelError::Degenerate(format!("cannot fit a surface: {e}"));
    // Along u for every v, then along v through the control points.
    let rows: Vec<Nurbs> = (0..vs.len())
        .map(|j| {
            let pts: Vec<Point3> = grid.iter().map(|col| col[j]).collect();
            Nurbs::interpolate_with_params(&pts, us, 3).map_err(err)
        })
        .collect::<ModelResult<_>>()?;
    let nu = rows[0].ctrl.len();
    let nv = vs.len();
    let mut ctrl = vec![DVec4::ZERO; nu * nv];
    let mut knots_v = Vec::new();
    let mut degree_v = 3;
    for i in 0..nu {
        let pts: Vec<Point3> = rows.iter().map(|r| r.point(i)).collect();
        let q = Nurbs::interpolate_with_params(&pts, vs, 3).map_err(err)?;
        for j in 0..nv {
            ctrl[i * nv + j] = q.ctrl[j];
        }
        degree_v = q.degree;
        knots_v = q.knots;
    }
    Ok(NurbsSurface {
        degree_u: rows[0].degree,
        degree_v,
        knots_u: rows[0].knots.clone(),
        knots_v,
        nu,
        nv,
        ctrl,
    })
}

/// The curve of a coedge on an offset surface: `S'(pcurve(t))` over the
/// edge's interval, kept in the edge's parameterisation (exact for
/// translated curves and circles, interpolated otherwise). Returns the
/// curve and the largest deviation of an interpolated one.
fn offset_edge_curve(
    src: &Curve3,
    interval: Interval,
    pcurve: &Curve2,
    surf: &Surface,
) -> (Curve3, f64) {
    let target = |t: f64| {
        let uv = pcurve.eval(t);
        surf.eval(uv.x, uv.y)
    };
    let probe: Vec<f64> = (0..=6).map(|i| interval.lerp(i as f64 / 6.0)).collect();
    let close = |c: &Curve3| probe.iter().all(|&t| c.eval(t).distance(target(t)) <= 1e-9);
    // A translated copy.
    let shift = target(interval.t0) - src.eval(interval.t0);
    let moved = src.transformed(&Transform::translation(shift));
    if close(&moved) {
        return (moved, 0.0);
    }
    // A circle with the same axis directions, moved and resized.
    if let Curve3::Circle(c) = src {
        let (a, b) = (interval.t0, interval.lerp(0.5));
        let dir = |t: f64| c.frame.x * t.cos() + c.frame.y * t.sin();
        let chord = dir(a) - dir(b);
        let pa = target(a);
        let r = (pa - target(b)).dot(chord) / chord.length_squared().max(1e-300);
        if r > 1e-9 {
            let cand = Curve3::Circle(Circle3 {
                frame: Frame {
                    origin: pa - dir(a) * r,
                    ..c.frame
                },
                radius: r,
            });
            if close(&cand) {
                return (cand, 0.0);
            }
        }
    }
    if let Curve3::Line(_) = src {
        let (p0, p1) = (target(interval.t0), target(interval.t1));
        if let Some(dir) = (p1 - p0).try_normalize() {
            let len = interval.t1 - interval.t0;
            let speed = p0.distance(p1) / len;
            if (speed - 1.0).abs() < 1e-9 {
                let cand = Curve3::Line(Line3 {
                    origin: p0 - dir * interval.t0,
                    dir,
                });
                if close(&cand) {
                    return (cand, 0.0);
                }
            }
        }
    }
    let n = match src {
        Curve3::BSpline(b) => (4 * b.ctrl.len() + 1).clamp(33, 257),
        _ => 65,
    };
    let ts: Vec<f64> = (0..n)
        .map(|i| interval.lerp(i as f64 / (n - 1) as f64))
        .collect();
    let pts: Vec<Point3> = ts.iter().map(|&t| target(t)).collect();
    match Nurbs::interpolate_with_params(&pts, &ts, 3) {
        Ok(fit) => {
            let dev = ts
                .windows(2)
                .map(|w| {
                    let t = 0.5 * (w[0] + w[1]);
                    fit.eval(t).distance(target(t))
                })
                .fold(0.0, f64::max);
            (Curve3::BSpline(fit), dev)
        }
        Err(_) => (moved, f64::INFINITY),
    }
}

/// Offsets `faces` of `src` by `distance` into `out`.
fn offset_into(
    src: &Body,
    faces: &[FaceId],
    distance: f64,
    feature: u32,
    role: &str,
    out: &mut Body,
) -> ModelResult<OffsetMap> {
    let tol = src.tol;
    let same = tol.linear * 10.0;
    let mut map = OffsetMap::default();
    let mut verts: Vec<(Point3, VertexId, VertexId)> = Vec::new();
    // (source edge) -> new edges with their curves.
    let mut made: HashMap<EdgeId, Vec<EdgeId>> = HashMap::new();
    let surfaces: Vec<ModelResult<Surface>> = faces
        .iter()
        .map(|&f| offset_surface(src, f, distance))
        .collect();
    for (&f, surface) in faces.iter().zip(surfaces) {
        let surface = surface?;
        let face = &src.faces[f];
        let nf = out.add_face(
            surface.clone(),
            face.same_sense,
            TopoName::derived(feature, role, &[face.name]),
        );
        for &l in &face.loops {
            let lp = &src.loops[l];
            let nl = out.add_loop(nf, lp.outer);
            for &c in &lp.coedges {
                let ce = &src.coedges[c];
                let e = &src.edges[ce.edge];
                let mut vertex = |out: &mut Body, p: Point3, from: VertexId| -> VertexId {
                    if let Some(&(_, _, v)) = verts
                        .iter()
                        .find(|(q, s, _)| *s == from && q.distance(p) <= same)
                    {
                        return v;
                    }
                    let v = out.add_vertex(
                        p,
                        TopoName::derived(feature, role, &[src.vertices[from].name]),
                    );
                    verts.push((p, from, v));
                    let list = map.vertices.entry(from).or_default();
                    if !list.is_empty() {
                        map.split = true;
                    }
                    list.push(v);
                    v
                };
                let ne = if e.degenerate {
                    let uv = ce.pcurve.eval(e.interval.t0);
                    let v = vertex(out, surface.eval(uv.x, uv.y), e.start);
                    let ne = out.add_degenerate_edge(
                        v,
                        e.interval,
                        TopoName::derived(feature, role, &[e.name]),
                    );
                    map.edges.entry(ce.edge).or_default().push(ne);
                    ne
                } else {
                    // Reuse the edge already made from the face on the other
                    // side when the two offsets meet there: within the made
                    // edge's own tolerance, which holds the error of a fitted
                    // curve (the seam of a swept tube used to split, so the
                    // tube would not thicken).
                    let probe = [0.25, 0.5, 0.75].map(|s| {
                        let t = e.interval.lerp(s);
                        let uv = ce.pcurve.eval(t);
                        (t, surface.eval(uv.x, uv.y))
                    });
                    let existing = made.get(&ce.edge).and_then(|list| {
                        list.iter().copied().find(|&ne| {
                            let fit = out.edges[ne].tolerance;
                            let near = if fit.is_finite() { same.max(fit) } else { same };
                            probe
                                .iter()
                                .all(|(t, p)| out.edges[ne].curve.eval(*t).distance(*p) <= near)
                        })
                    });
                    match existing {
                        Some(ne) => ne,
                        None => {
                            let (curve, dev) =
                                offset_edge_curve(&e.curve, e.interval, &ce.pcurve, &surface);
                            let a = vertex(out, curve.eval(e.interval.t0), e.start);
                            let b = vertex(out, curve.eval(e.interval.t1), e.end);
                            let ne = out.add_edge(
                                curve,
                                e.interval,
                                a,
                                b,
                                TopoName::derived(feature, role, &[e.name]),
                            );
                            out.edges[ne].tolerance = e.tolerance.max(dev * 2.0);
                            let list = made.entry(ce.edge).or_default();
                            if !list.is_empty() {
                                map.split = true;
                            }
                            list.push(ne);
                            map.edges.entry(ce.edge).or_default().push(ne);
                            ne
                        }
                    }
                };
                out.add_coedge(nl, ne, ce.forward, ce.pcurve.clone());
            }
        }
    }
    Ok(map)
}

// ---------------------------------------------------------------------
// Thicken
// ---------------------------------------------------------------------

/// Thicken: a solid from a surface body, `thickness` along the faces'
/// normals (negative: against them), or half each way when `symmetric`.
/// The faces must meet smoothly (no sharp edges between them).
pub fn thicken(body: &Body, thickness: f64, symmetric: bool, feature: u32) -> ModelResult<Body> {
    reject_mesh(body)?;
    let tol = body.tol;
    if thickness.abs() <= tol.linear * 10.0 {
        return Err(ModelError::Degenerate("the thickness is zero".into()));
    }
    let (d0, d1) = if symmetric {
        (-thickness.abs() / 2.0, thickness.abs() / 2.0)
    } else if thickness > 0.0 {
        (0.0, thickness)
    } else {
        (thickness, 0.0)
    };
    let faces = body.faces.ids();
    let mut out = Body {
        tol,
        ..Default::default()
    };
    let lo = offset_into(body, &faces, d0, feature, "thicken_a", &mut out)?;
    let a_faces = out.faces.ids();
    let hi = offset_into(body, &faces, d1, feature, "thicken_b", &mut out)?;
    if lo.split || hi.split {
        return Err(ModelError::Unsupported(
            "thicken of faces meeting at sharp edges".into(),
        ));
    }
    // Material lies between the two sheets: the lower one faces away.
    for f in a_faces {
        out.reverse_face(f);
    }
    // Walls along the boundary edges.
    let mut links: HashMap<VertexId, EdgeId> = HashMap::new();
    let boundary: Vec<(EdgeId, bool)> = body
        .edges
        .iter()
        .filter(|(_, e)| !e.degenerate && e.coedges.len() == 1)
        .map(|(id, e)| (id, body.coedges[e.coedges[0]].forward))
        .collect();
    for (e, forward) in boundary {
        let ea = lo.edges[&e][0];
        let eb = hi.edges[&e][0];
        let src = &body.edges[e];
        let mut link = |out: &mut Body, v: VertexId| -> EdgeId {
            *links.entry(v).or_insert_with(|| {
                let a = lo.vertices[&v][0];
                let b = hi.vertices[&v][0];
                let (pa, pb) = (out.vertices[a].point, out.vertices[b].point);
                let len = pa.distance(pb);
                let dir = (pb - pa) / len.max(1e-300);
                out.add_edge(
                    Curve3::Line(Line3 { origin: pa, dir }),
                    Interval::raw(0.0, len),
                    a,
                    b,
                    TopoName::derived(feature, "thicken_link", &[body.vertices[v].name]),
                )
            })
        };
        let (start, end) = if forward {
            (src.start, src.end)
        } else {
            (src.end, src.start)
        };
        let l_end = link(&mut out, end);
        let l_start = link(&mut out, start);
        let name = TopoName::derived(feature, "thicken_wall", &[src.name]);
        wall(&mut out, ea, eb, forward, l_start, l_end, name)?;
    }
    build_shells(&mut out);
    if !out.shells.iter().all(|(_, s)| s.closed) {
        return Err(ModelError::Unsupported(
            "thicken did not close: the surface has edges it cannot wall".into(),
        ));
    }
    // Outward by construction: the material lies between the two sheets,
    // the lower one turned away from it, the walls agreeing with both. (A
    // volume check here tessellated the whole solid: two thirds of the time
    // of a freeform thicken.)
    Ok(out)
}

/// A side wall of a thickened sheet between edge `ea` (lower sheet) and
/// `eb` (upper sheet), which share their parameterisation. The loop runs
/// `ea` (`forward`), the link at the end, `eb` back, the link at the start
/// back, so it agrees with the reversed lower sheet and the upper sheet.
pub(crate) fn wall(
    out: &mut Body,
    ea: EdgeId,
    eb: EdgeId,
    forward: bool,
    l_start: EdgeId,
    l_end: EdgeId,
    name: TopoName,
) -> ModelResult<()> {
    let (ca, cb, iv) = {
        let (a, b) = (&out.edges[ea], &out.edges[eb]);
        (a.curve.clone(), b.curve.clone(), a.interval)
    };
    let pts: Vec<Point3> = (0..=8)
        .flat_map(|i| {
            let t = iv.lerp(i as f64 / 8.0);
            [ca.eval(t), cb.eval(t)]
        })
        .collect();
    let tol = out.tol;
    if let Some(frame) = common_plane(&pts, tol.linear * 10.0) {
        // Flat wall: pcurves from the curves themselves.
        let face = out.add_face(Surface::plane(frame), true, name);
        let l = out.add_loop(face, true);
        out.add_coedge_auto(l, ea, forward);
        out.add_coedge_auto(l, l_end, true);
        out.add_coedge_auto(l, eb, !forward);
        out.add_coedge_auto(l, l_start, false);
        fit_sense(out, face, l);
        return Ok(());
    }
    let (link_start, link_end) = (out.edges[l_start].interval, out.edges[l_end].interval);
    // Ruled between the two curves, `u` the edge parameter, `v` 0..1.
    let n = match &ca {
        Curve3::BSpline(b) => (4 * b.ctrl.len() + 1).clamp(33, 257),
        _ => 65,
    };
    let ts: Vec<f64> = (0..n).map(|i| iv.lerp(i as f64 / (n - 1) as f64)).collect();
    let fa = interp(&ts.iter().map(|&t| ca.eval(t)).collect::<Vec<_>>(), &ts)?;
    let fb = interp(&ts.iter().map(|&t| cb.eval(t)).collect::<Vec<_>>(), &ts)?;
    let dev = |fit: &Nurbs, c: &Curve3| {
        ts.windows(2)
            .map(|w| {
                let t = 0.5 * (w[0] + w[1]);
                fit.eval(t).distance(c.eval(t))
            })
            .fold(0.0, f64::max)
    };
    let (da, db) = (dev(&fa, &ca), dev(&fb, &cb));
    out.edges[ea].tolerance = out.edges[ea].tolerance.max(da * 2.0);
    out.edges[eb].tolerance = out.edges[eb].tolerance.max(db * 2.0);
    let nu = fa.ctrl.len();
    let mut ctrl = Vec::with_capacity(nu * 2);
    for i in 0..nu {
        ctrl.push(fa.ctrl[i]);
        ctrl.push(fb.ctrl[i]);
    }
    let surf = NurbsSurface {
        degree_u: fa.degree,
        degree_v: 1,
        knots_u: fa.knots.clone(),
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
        nu,
        nv: 2,
        ctrl,
    };
    let face = out.add_face(Surface::BSpline(surf), true, name);
    let l = out.add_loop(face, true);
    let (u_start, u_end) = if forward {
        (iv.t0, iv.t1)
    } else {
        (iv.t1, iv.t0)
    };
    out.add_coedge(
        l,
        ea,
        forward,
        linear_uv(Vec2::new(iv.t0, 0.0), Vec2::new(iv.t1, 0.0), iv),
    );
    out.add_coedge(
        l,
        l_end,
        true,
        linear_uv(Vec2::new(u_end, 0.0), Vec2::new(u_end, 1.0), link_end),
    );
    out.add_coedge(
        l,
        eb,
        !forward,
        linear_uv(Vec2::new(iv.t0, 1.0), Vec2::new(iv.t1, 1.0), iv),
    );
    out.add_coedge(
        l,
        l_start,
        false,
        linear_uv(Vec2::new(u_start, 0.0), Vec2::new(u_start, 1.0), link_start),
    );
    fit_sense(out, face, l);
    Ok(())
}

/// A plane through all the points, if they are coplanar.
fn common_plane(pts: &[Point3], tol: f64) -> Option<Frame> {
    let p0 = pts[0];
    let far = pts
        .iter()
        .copied()
        .max_by(|a, b| a.distance(p0).total_cmp(&b.distance(p0)))?;
    let x = (far - p0).try_normalize()?;
    let normal = pts
        .iter()
        .map(|p| x.cross(*p - p0))
        .max_by(|a, b| a.length().total_cmp(&b.length()))?
        .try_normalize()?;
    if pts.iter().any(|p| (*p - p0).dot(normal).abs() > tol) {
        return None;
    }
    Some(Frame {
        origin: p0,
        x,
        y: normal.cross(x),
        z: normal,
    })
}

// ---------------------------------------------------------------------
// Stitch, unstitch, reverse normal
// ---------------------------------------------------------------------

/// Stitch: joins surface bodies along boundary edges that coincide within
/// `tolerance`, turning faces so the result is consistently oriented. A
/// result with no open edges is a solid (its faces point outwards).
pub fn stitch(bodies: &[&Body], tolerance: f64, feature: u32) -> ModelResult<Body> {
    if bodies
        .iter()
        .enumerate()
        .any(|(i, a)| bodies[..i].iter().any(|b| std::ptr::eq(*a, *b)))
    {
        // Its open edges would fold onto their own copies.
        return Err(ModelError::InvalidProfile(
            "a body cannot be stitched to itself".into(),
        ));
    }
    let mut it = bodies.iter();
    let first = it
        .next()
        .ok_or_else(|| ModelError::Degenerate("nothing to stitch".into()))?;
    reject_mesh(first)?;
    let mut out: Body = (*first).clone();
    for b in it {
        reject_mesh(b)?;
        out.absorb((*b).clone());
    }
    let tol = out.tol;
    let tolerance = tolerance.max(tol.linear * 10.0);
    let boundary = |out: &Body| -> Vec<EdgeId> {
        out.edges
            .iter()
            .filter(|(_, e)| !e.degenerate && e.coedges.len() == 1)
            .map(|(id, _)| id)
            .collect()
    };
    let edges = boundary(&out);
    let mut gone: Vec<bool> = vec![false; edges.len()];
    let mut joined = 0;
    // Edges that coincide have their chord midpoints within the tolerance
    // of each other (either way round): a grid of the midpoints gives each
    // edge its few candidates, in place of trying every pair. Candidates
    // are tried in index order, so the pairing is the one the all-pairs
    // scan made.
    let mid = |e: EdgeId| {
        let ed = &out.edges[e];
        ed.curve
            .eval(ed.interval.t0)
            .lerp(ed.curve.eval(ed.interval.t1), 0.5)
    };
    let mids: Vec<Point3> = edges.iter().map(|&e| mid(e)).collect();
    let mut grid = cad_math::SpatialHash3::new(tolerance * 2.0);
    for (j, p) in mids.iter().enumerate() {
        grid.insert(*p, j);
    }
    let mut near: Vec<usize> = Vec::new();
    for i in 0..edges.len() {
        if gone[i] {
            continue;
        }
        near.clear();
        grid.query(mids[i], tolerance * 1.001, |_, j| {
            if j > i {
                near.push(j);
            }
        });
        near.sort_unstable();
        for &j in &near {
            if gone[j] {
                continue;
            }
            let (keep, drop) = (edges[i], edges[j]);
            let Some(same_dir) = coincide(&out, keep, drop, tolerance) else {
                continue;
            };
            merge_edge(&mut out, keep, drop, same_dir, feature);
            gone[j] = true;
            joined += 1;
            break;
        }
    }
    if joined == 0 {
        return Err(ModelError::InvalidProfile(
            "no edges meet within the stitch tolerance".into(),
        ));
    }
    orient_consistently(&mut out);
    build_shells(&mut out);
    make_outward(&mut out);
    Ok(out)
}

/// Do two edges coincide? `Some(true)` when they run the same way.
fn coincide(body: &Body, a: EdgeId, b: EdgeId, tol: f64) -> Option<bool> {
    let (ea, eb) = (&body.edges[a], &body.edges[b]);
    let pa = |s: f64| ea.curve.eval(ea.interval.lerp(s));
    let pb = |s: f64| eb.curve.eval(eb.interval.lerp(s));
    let (a0, a1) = (pa(0.0), pa(1.0));
    let (b0, b1) = (pb(0.0), pb(1.0));
    let same = a0.distance(b0) <= tol && a1.distance(b1) <= tol;
    let flipped = a0.distance(b1) <= tol && a1.distance(b0) <= tol;
    if !same && !flipped {
        return None;
    }
    // Interior points of one lie on the other.
    for s in [0.25, 0.5, 0.75] {
        let (_, q) = eb.curve.closest_point_in(pa(s), eb.interval);
        if q.distance(pa(s)) > tol {
            return None;
        }
    }
    let tm = ea.interval.lerp(0.5);
    let (tb, _) = eb.curve.closest_point_in(ea.curve.eval(tm), eb.interval);
    Some(ea.curve.tangent(tm).dot(eb.curve.tangent(tb)) > 0.0)
}

/// Moves the coedge of `drop` onto `keep`, merging their vertices.
fn merge_edge(body: &mut Body, keep: EdgeId, drop: EdgeId, same_dir: bool, feature: u32) {
    let _ = feature;
    let end_of = |body: &Body, e: EdgeId, start: bool| {
        if start {
            body.edges[e].start
        } else {
            body.edges[e].end
        }
    };
    let ks = body.edges[keep].start;
    replace_vertex(body, end_of(body, drop, same_dir), ks);
    // The other ends, read again: a closed edge (a full circle) has one
    // vertex at both ends, which the first merge has moved onto `ks`
    // already.
    let (ke, to_e) = (body.edges[keep].end, end_of(body, drop, !same_dir));
    if to_e != ks {
        replace_vertex(body, to_e, ke);
    }
    let c = body.edges[drop].coedges[0];
    let face = body.coedge_face(c);
    let forward = body.coedges[c].forward;
    let new_forward = if same_dir { forward } else { !forward };
    // Re-fit the pcurve in the kept edge's parameterisation, starting where
    // the old one started its traversal.
    let old = body.coedges[c].pcurve.clone();
    let div = body.edges[drop].interval;
    let start_uv = old.eval(if forward { div.t0 } else { div.t1 });
    let (curve, interval) = (body.edges[keep].curve.clone(), body.edges[keep].interval);
    let surface = body.faces[face].surface.clone();
    let tol = body.tol;
    let pc = cad_geom::pcurve::fit_pcurve_hinted(
        &curve,
        interval,
        &surface,
        &tol,
        tol.linear * 10.0,
        Some(start_uv),
        !new_forward,
    );
    {
        let ce = &mut body.coedges[c];
        ce.edge = keep;
        ce.forward = new_forward;
        ce.pcurve = pc;
    }
    body.edges[drop].coedges.clear();
    body.edges[keep].coedges.push(c);
    let tol_drop = body.edges[drop].tolerance;
    body.edges[keep].tolerance = body.edges[keep].tolerance.max(tol_drop);
    body.remove_edge(drop);
}

/// Points every use of vertex `from` at `to`.
fn replace_vertex(body: &mut Body, from: VertexId, to: VertexId) {
    if from == to {
        return;
    }
    // Every caller passes live vertices; a stale one would be a vertex
    // merged twice (debug builds stop there, release builds leave it).
    let live = body.vertices.get(from).is_some() && body.vertices.get(to).is_some();
    debug_assert!(live, "replace_vertex: a vertex that was already merged");
    if !live {
        return;
    }
    let edges: Vec<EdgeId> = body.vertices[from].edges.iter().copied().collect();
    for e in edges {
        let edge = &mut body.edges[e];
        if edge.start == from {
            edge.start = to;
        }
        if edge.end == from {
            edge.end = to;
        }
        if !body.vertices[to].edges.contains(&e) {
            body.vertices[to].edges.push(e);
        }
    }
    let gap = body.vertices[from].point.distance(body.vertices[to].point);
    let t = body.vertices[to].tolerance.max(gap * 1.01);
    body.vertices[to].tolerance = t;
    body.vertices.remove(from);
}

/// Turns faces so that every shared edge is used once in each direction
/// (breadth first from each shell's first face).
fn orient_consistently(body: &mut Body) {
    let ids = body.faces.ids();
    let mut seen: HashMap<FaceId, ()> = HashMap::new();
    for &start in &ids {
        if seen.insert(start, ()).is_some() {
            continue;
        }
        let mut queue = std::collections::VecDeque::from([start]);
        while let Some(f) = queue.pop_front() {
            for c in body.face_coedges(f) {
                let e = body.coedges[c].edge;
                let fwd = body.coedges[c].forward;
                let others: Vec<_> = body.edges[e]
                    .coedges
                    .iter()
                    .copied()
                    .filter(|&o| o != c)
                    .collect();
                for o in others {
                    let g = body.coedge_face(o);
                    if g == f || seen.contains_key(&g) {
                        continue;
                    }
                    if body.coedges[o].forward == fwd {
                        body.reverse_face(g);
                    }
                    seen.insert(g, ());
                    queue.push_back(g);
                }
            }
        }
    }
}

/// Unstitch: every face of a body becomes a surface body of its own.
pub fn unstitch(body: &Body) -> ModelResult<Vec<Body>> {
    reject_mesh(body)?;
    Ok(body
        .faces
        .ids()
        .into_iter()
        .map(|f| extract_faces(body, &[f]))
        .collect())
}

/// A body holding copies of some faces of another (edges shared between
/// them stay shared).
pub fn extract_faces(body: &Body, faces: &[FaceId]) -> Body {
    let mut out = Body {
        tol: body.tol,
        ..Default::default()
    };
    let mut vmap: HashMap<VertexId, VertexId> = HashMap::new();
    let mut emap: HashMap<EdgeId, EdgeId> = HashMap::new();
    for &f in faces {
        let face = &body.faces[f];
        let nf = out.add_face(face.surface.clone(), face.same_sense, face.name);
        for &l in &face.loops {
            let lp = &body.loops[l];
            let nl = out.add_loop(nf, lp.outer);
            for &c in &lp.coedges {
                let ce = &body.coedges[c];
                let ne = match emap.get(&ce.edge) {
                    Some(&ne) => ne,
                    None => {
                        let e = &body.edges[ce.edge];
                        let mut v = |out: &mut Body, id: VertexId| -> VertexId {
                            *vmap.entry(id).or_insert_with(|| {
                                let src = &body.vertices[id];
                                let nv = out.add_vertex(src.point, src.name);
                                out.vertices[nv].tolerance = src.tolerance;
                                nv
                            })
                        };
                        let ne = if e.degenerate {
                            let s = v(&mut out, e.start);
                            out.add_degenerate_edge(s, e.interval, e.name)
                        } else {
                            let s = v(&mut out, e.start);
                            let t = v(&mut out, e.end);
                            out.add_edge(e.curve.clone(), e.interval, s, t, e.name)
                        };
                        out.edges[ne].tolerance = e.tolerance;
                        emap.insert(ce.edge, ne);
                        ne
                    }
                };
                out.add_coedge(nl, ne, ce.forward, ce.pcurve.clone());
            }
        }
    }
    build_shells(&mut out);
    out
}

/// Reverse Normal: flips every face of a body.
pub fn reverse_normals(body: &Body) -> ModelResult<Body> {
    reject_mesh(body)?;
    let mut out = body.clone();
    out.reverse_all();
    Ok(out)
}
