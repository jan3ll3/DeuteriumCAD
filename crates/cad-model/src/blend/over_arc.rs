//! Blends larger than a corner arc's radius. A wall's convex corner arc
//! (a circle between a plane square to its axis and the coaxial cylinder
//! that rounds the corner, the material inside it) whose radius is no more
//! than the blend's size cannot be followed: the round's spine, a
//! chamfer's contact on the plane, folds back over the whole arc. An
//! edge's curvature is no limit to the size, though (Janelle: such a blend
//! is to be resolved, not refused). The arc is left out of the chain and
//! the blends on either side meet over it as at a sharp corner. Extended
//! past the arc, they are trimmed against each other along their crossing
//! (the crease), from where their contacts on the plane cross down to
//! where the crease meets the arc's cylinder. Each is then trimmed by the
//! cylinder from there to its own contact on the wall beside the arc. The
//! cylinder keeps what lies below the blends, and the arc goes.

use super::chain::Chain;
use super::corner::{
    Corner, CornerEnd, CornerKind, MITRE_SAMPLES, Via, closest_params, end_section, solve3,
};
use super::station::{Section, Sides, Solver, sides};
use super::surface::BlendSurface;
use super::topology::{CornerState, Fail, detach, replace_run};
use cad_brep::validate::pcurve_tolerance;
use cad_brep::{Body, EdgeId, FaceId, VertexId};
use cad_geom::{Curve2, Curve3, Nurbs, Surface};
use cad_math::{Interval, Point3, Vec2, Vec3};
use std::collections::HashMap;

/// A corner arc left out of the chains, and the chain ends on either side
/// of it.
#[derive(Clone, Debug)]
pub(crate) struct OverArc {
    pub arc: EdgeId,
    /// The plane the arc lies on (the two blends share it).
    pub shared: FaceId,
    /// The arc's cylinder.
    pub wall: FaceId,
    /// `(chain, chain_end)`: the end before the arc, then the one after.
    pub ends: [(usize, bool); 2],
}

fn topo(msg: impl Into<String>) -> Fail {
    Fail::Topology(msg.into())
}

/// For a wall's convex corner arc: its plane, its cylinder and radius.
fn arc_faces(body: &Body, e: EdgeId) -> Option<(FaceId, FaceId, f64)> {
    let edge = &body.edges[e];
    let Curve3::Circle(c) = &edge.curve else {
        return None;
    };
    let faces = body.edge_faces(e);
    if faces.len() != 2 {
        return None;
    }
    let axis = c.frame.z;
    let pm = edge.curve.eval(edge.interval.mid());
    let square = |f: FaceId| matches!(&body.faces[f].surface, Surface::Plane(p) if p.frame.z.cross(axis).length() < 1e-9);
    let outer_wall = |f: FaceId| match &body.faces[f].surface {
        Surface::Cylinder(cy) => {
            let o = cy.frame.origin;
            let radial = (pm - o) - axis * (pm - o).dot(axis);
            let uv = body.faces[f].surface.closest_point(pm);
            cy.frame.z.cross(axis).length() < 1e-9
                && (c.frame.origin - o).cross(axis).length() < body.tol.linear * 10.0
                && body.face_normal_at(f, Vec2::new(uv.0, uv.1)).dot(radial) > 0.0
        }
        _ => false,
    };
    let (shared, wall) = if square(faces[0]) && outer_wall(faces[1]) {
        (faces[0], faces[1])
    } else if square(faces[1]) && outer_wall(faces[0]) {
        (faces[1], faces[0])
    } else {
        return None;
    };
    sides(body, e).ok().filter(|s| s.convex)?;
    Some((shared, wall, c.radius))
}

/// Whether a blend reaching `size` into its faces cannot go round edge
/// `e`, a wall's convex corner arc no wider than `size`.
pub(crate) fn folds_whole(body: &Body, e: EdgeId, size: f64) -> bool {
    arc_faces(body, e).is_some_and(|(_, _, r)| r <= size * (1.0 + 1e-9))
}

/// Opens the chains at the corner arcs a blend reaching `size` cannot go
/// round: each arc leaves its chain (a closed chain opens there, an open
/// one splits), and the two chain ends either side of it are paired. An
/// arc without a blended edge on both sides is left where it was.
pub(crate) fn open_chains(body: &Body, chains: &[Chain], size: f64) -> (Vec<Chain>, Vec<OverArc>) {
    let mut out: Vec<Chain> = Vec::with_capacity(chains.len());
    let mut arcs: Vec<OverArc> = Vec::new();
    for c in chains {
        let n = c.edges.len();
        let folded: Vec<usize> = (0..n)
            .filter(|&k| folds_whole(body, c.edges[k].0, size))
            .collect();
        let neighbours = |k: usize| -> (Option<usize>, Option<usize>) {
            let prev = if k > 0 {
                Some(k - 1)
            } else if c.closed {
                Some(n - 1)
            } else {
                None
            };
            let next = if k + 1 < n {
                Some(k + 1)
            } else if c.closed {
                Some(0)
            } else {
                None
            };
            (prev, next)
        };
        let fine = !folded.is_empty()
            && n > folded.len()
            && folded.iter().all(|&k| match neighbours(k) {
                (Some(p), Some(q)) => !folded.contains(&p) && !folded.contains(&q),
                _ => false,
            });
        if !fine {
            out.push(c.clone());
            continue;
        }
        let order: Vec<usize> = if c.closed {
            (0..n).map(|i| (folded[0] + 1 + i) % n).collect()
        } else {
            (0..n).collect()
        };
        let mut segments: Vec<Vec<(EdgeId, bool)>> = vec![Vec::new()];
        let mut between: Vec<EdgeId> = Vec::new();
        for &k in &order {
            if folded.contains(&k) {
                between.push(c.edges[k].0);
                segments.push(Vec::new());
            } else {
                segments.last_mut().unwrap().push(c.edges[k]);
            }
        }
        if c.closed {
            // The walk ended on the first arc: nothing follows it.
            segments.pop();
        }
        let base = out.len();
        let count = segments.len();
        for s in segments {
            out.push(Chain {
                edges: s,
                closed: false,
            });
        }
        for (i, &arc) in between.iter().enumerate() {
            let (shared, wall, _) = arc_faces(body, arc).expect("a folded arc has its faces");
            let after = if c.closed { (i + 1) % count } else { i + 1 };
            arcs.push(OverArc {
                arc,
                shared,
                wall,
                ends: [(base + i, true), (base + after, false)],
            });
        }
    }
    (out, arcs)
}

/// The contact samples the overlap check leaves out near the corner arcs
/// (the two blends cross there by design): per end edge, the arc's end
/// and the reach of two contacts of this size meeting at the corner's
/// angle, as at a sharp corner, plus the arc's width.
pub(crate) fn strip_cuts(
    body: &Body,
    chains: &[Chain],
    arcs: &[OverArc],
    size: f64,
) -> Vec<(EdgeId, Point3, f64)> {
    let mut out = Vec::new();
    for oa in arcs {
        let radius = match &body.edges[oa.arc].curve {
            Curve3::Circle(c) => c.radius,
            _ => 0.0,
        };
        let mut at = Vec::with_capacity(2);
        let mut dirs = Vec::with_capacity(2);
        for &(ci, end) in &oa.ends {
            let (e, _) = if end {
                *chains[ci].edges.last().unwrap()
            } else {
                chains[ci].edges[0]
            };
            let v = chains[ci].vertex(body, end);
            let ed = &body.edges[e];
            dirs.push(if ed.start == v {
                ed.curve.tangent(ed.interval.t0)
            } else {
                -ed.curve.tangent(ed.interval.t1)
            });
            at.push((e, body.vertices[v].point));
        }
        let half = 0.5 * dirs[0].dot(dirs[1]).clamp(-1.0, 1.0).acos();
        let cot = if half.sin() < 1e-9 {
            f64::INFINITY
        } else {
            half.cos() / half.sin()
        };
        let reach = (2.0 * size * cot + 2.0 * radius).min(4.0 * (size + radius));
        for (e, p) in at {
            out.push((e, p, reach));
        }
    }
    out
}

/// A cubic through `pts` at `params`.
fn fit3(pts: &[Point3], params: &[f64], what: &str) -> Result<Curve3, Fail> {
    Ok(Curve3::BSpline(
        Nurbs::interpolate_with_params(pts, params, 3)
            .map_err(|e| Fail::Other(format!("{what}: {e}")))?,
    ))
}

/// A cubic pcurve through `uvs` at `params`.
fn fit2(uvs: &[Vec2], params: &[f64], what: &str) -> Result<Curve2, Fail> {
    let pts: Vec<Vec3> = uvs.iter().map(|p| Vec3::new(p.x, p.y, 0.0)).collect();
    Ok(Curve2::BSpline(
        Nurbs::interpolate_with_params(&pts, params, 3)
            .map_err(|e| Fail::Other(format!("{what}: {e}")))?,
    ))
}

/// A curve and its pcurve on a blend, sampled from one end to the other,
/// fitted both ways round: `(forward, reversed)`, each on `[0, 1]`.
#[allow(clippy::type_complexity)]
fn both_ways(
    pts: &[Point3],
    uvs: &[Vec2],
    params: &[f64],
    what: &str,
) -> Result<((Curve3, Curve2), (Curve3, Curve2)), Fail> {
    let rp: Vec<f64> = params.iter().rev().map(|l| 1.0 - l).collect();
    let rpts: Vec<Point3> = pts.iter().rev().copied().collect();
    let ruvs: Vec<Vec2> = uvs.iter().rev().copied().collect();
    Ok((
        (fit3(pts, params, what)?, fit2(uvs, params, what)?),
        (fit3(&rpts, &rp, what)?, fit2(&ruvs, &rp, what)?),
    ))
}

/// The corner over arc `oa`: the two blends' surfaces extended past the
/// arc, the crossing `X` of their contacts on the plane, the crease from
/// `X` to `W` on the arc's cylinder, and each blend's trim on the cylinder
/// from `W` to its contact on the wall beside the arc (`Q`, where that
/// wall meets the cylinder).
pub(crate) fn corner(
    body: &Body,
    oa: &OverArc,
    chains: &[Chain],
    sections: &[Vec<Section>],
    weight_scale: f64,
) -> Result<Corner, Fail> {
    let tol = body.tol;
    let fit_tol = pcurve_tolerance(&tol) * 0.25;
    let near = fit_tol * 8.0;
    let arc = &body.edges[oa.arc];
    let Curve3::Circle(circle) = &arc.curve else {
        return Err(topo("the corner arc is not circular"));
    };
    let radius = circle.radius;
    // The end pieces: edge, whether the chain ends at the edge's own end,
    // section, sides, the end vertex and the edge's parameter there.
    struct Piece {
        edge: EdgeId,
        own_end: bool,
        section: Section,
        sd: Sides,
        v: VertexId,
        t_v: f64,
    }
    let mut pieces: Vec<Piece> = Vec::with_capacity(2);
    for &(ci, end) in &oa.ends {
        let (e, fwd, section) = end_section(&chains[ci], &sections[ci], end);
        let sd = sides(body, e).map_err(|x| topo(x.to_string()))?;
        let own_end = fwd == end;
        let edge = &body.edges[e];
        let v = if own_end { edge.end } else { edge.start };
        if v != arc.start && v != arc.end {
            return Err(topo("a blend does not end at the corner arc it meets over"));
        }
        if sd.left != oa.shared && sd.right != oa.shared {
            return Err(topo(
                "a blend beside the corner arc is not on the arc's plane",
            ));
        }
        if !sd.convex {
            return Err(topo("a concave blend meets over a corner arc"));
        }
        let t_v = if own_end {
            edge.interval.t1
        } else {
            edge.interval.t0
        };
        pieces.push(Piece {
            edge: e,
            own_end,
            section,
            sd,
            v,
            t_v,
        });
    }
    let shared_right = [
        pieces[0].sd.right == oa.shared,
        pieces[1].sd.right == oa.shared,
    ];
    let wall_of = |sd: &Sides| {
        if sd.left == oa.shared {
            sd.right
        } else {
            sd.left
        }
    };
    // The seam at each end: the edge between the blend's wall and the arc's
    // cylinder.
    let seams: Vec<EdgeId> = pieces
        .iter()
        .map(|p| {
            let w = wall_of(&p.sd);
            body.vertices[p.v].edges.iter().copied().find(|&x| {
                x != oa.arc && x != p.edge && {
                    let f = body.edge_faces(x);
                    f.len() == 2 && f.contains(&w) && f.contains(&oa.wall)
                }
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| topo("no edge between a wall and the corner arc's cylinder"))?;
    // Both blends, extended past the arc.
    let size = pieces[0].section.size().max(pieces[1].section.size());
    let ext = 2.0 * size + 4.0 * radius + 100.0 * tol.linear;
    let mut surfs: Vec<BlendSurface> = Vec::with_capacity(2);
    for p in &pieces {
        let solver = Solver::new(body, p.sd, p.section.clone());
        let mut stations = solver
            .stations(fit_tol, ext, false, false)
            .map_err(|(t, tr)| Fail::Station(t, tr))?;
        stations.weight_scale = weight_scale;
        if !stations.monotone() {
            return Err(Fail::SelfIntersecting);
        }
        let surf = BlendSurface::build(
            stations,
            &body.edges[p.edge].curve,
            (
                &body.faces[p.sd.left].surface,
                &body.faces[p.sd.right].surface,
            ),
            &tol,
            fit_tol,
        )
        .map_err(|e| Fail::Other(e.to_string()))?;
        surfs.push(surf);
    }
    // Searches stay near the arc: from a reach inside the edge to the end
    // of the extension past it.
    let ranges: Vec<Interval> = pieces
        .iter()
        .zip(&surfs)
        .map(|(p, s)| {
            let edge = &body.edges[p.edge];
            let reach = (2.0 * size + 2.0 * radius) / edge.curve.deriv(p.t_v).length().max(1e-12);
            let range = s.stations.range();
            if p.own_end {
                Interval::raw((p.t_v - reach).max(range.t0), range.t1)
            } else {
                Interval::raw(range.t0, (p.t_v + reach).min(range.t1))
            }
        })
        .collect();
    let cross = |right: [bool; 2]| -> (f64, f64, Point3, f64) {
        let (c1, c2) = (surfs[0].contact(right[0]), surfs[1].contact(right[1]));
        let (t1, t2, d) = closest_params(c1, ranges[0], c2, ranges[1]);
        (t1, t2, (c1.eval(t1) + c2.eval(t2)) * 0.5, d)
    };
    let (tx1, tx2, x, dx) = cross(shared_right);
    if dx > near {
        return Err(topo(format!(
            "the two blends' contacts on the plane do not cross over the corner arc (off by {dx:.2e} mm)"
        )));
    }
    // Where the contacts on the walls meet: the sharp corner the arc rounds.
    let (tv1, tv2, v0, dv) = cross([!shared_right[0], !shared_right[1]]);
    if dv > near {
        return Err(topo(format!(
            "the two blends' contacts on the walls do not meet beyond the corner arc (off by {dv:.2e} mm)"
        )));
    }
    // Outside the arc's cylinder (> 0: beyond the material).
    let wall_face = &body.faces[oa.wall];
    let outside = |p: Point3| -> f64 {
        let (u, v) = wall_face.surface.closest_point(p);
        let q = wall_face.surface.eval(u, v);
        (p - q).dot(body.face_normal_at(oa.wall, Vec2::new(u, v)))
    };
    if outside(v0) <= 0.0 {
        return Err(topo(
            "the corner arc does not round the corner the blends meet at",
        ));
    }
    // The crease: S1(t1, s1) = S2(t2, s2), walked in s1 from the walls'
    // side (V0, where the surfaces cross squarely) towards the plane's
    // (X, where both are tangent to the plane).
    let s_of = |right: bool, lambda: f64| if right { 1.0 - lambda } else { lambda };
    let solve = |lambda: f64, guess: [f64; 3]| -> ([f64; 3], f64) {
        let s1 = s_of(shared_right[0], lambda);
        let residual =
            |q: &[f64; 3]| -> Vec3 { surfs[0].eval(q[0], s1) - surfs[1].eval(q[1], q[2]) };
        let mut q = guess;
        let mut f = residual(&q);
        for _ in 0..60 {
            if f.length() < 1e-10 * (1.0 + x.distance(v0)) {
                break;
            }
            let mut j = [[0.0; 3]; 3];
            for col in 0..3 {
                let h = 1e-6 * (1.0 + q[col].abs());
                let (mut up, mut dn) = (q, q);
                up[col] += h;
                dn[col] -= h;
                let (fu, fd) = (residual(&up), residual(&dn));
                for row in 0..3 {
                    j[row][col] = (fu[row] - fd[row]) / (2.0 * h);
                }
            }
            let Some(dq) = solve3(j, [-f.x, -f.y, -f.z]) else {
                break;
            };
            let n0 = f.length();
            let mut step = 1.0;
            for _ in 0..12 {
                let trial = [
                    q[0] + dq[0] * step,
                    q[1] + dq[1] * step,
                    q[2] + dq[2] * step,
                ];
                let ft = residual(&trial);
                if ft.length() < n0 || step < 1e-3 {
                    q = trial;
                    f = ft;
                    break;
                }
                step *= 0.5;
            }
        }
        (q, f.length())
    };
    // Walk down to where the crease enters the cylinder.
    let mut prev = (1.0, [tv1, tv2, s_of(shared_right[1], 1.0)]);
    let mut entry: Option<((f64, [f64; 3]), (f64, [f64; 3]))> = None;
    for k in (0..MITRE_SAMPLES).rev() {
        let lambda = k as f64 / MITRE_SAMPLES as f64;
        let (q, res) = solve(lambda, prev.1);
        if res > near {
            break;
        }
        let p = surfs[0].eval(q[0], s_of(shared_right[0], lambda));
        if outside(p) <= 0.0 {
            entry = Some((prev, (lambda, q)));
            break;
        }
        prev = (lambda, q);
    }
    let Some(((mut l_out, mut q_out), (mut l_in, mut q_in))) = entry else {
        return Err(topo(
            "the two blends' crease does not meet the corner arc's cylinder",
        ));
    };
    for _ in 0..50 {
        let lambda = 0.5 * (l_out + l_in);
        let (q, _) = solve(lambda, q_out);
        let p = surfs[0].eval(q[0], s_of(shared_right[0], lambda));
        if outside(p) > 0.0 {
            l_out = lambda;
            q_out = q;
        } else {
            l_in = lambda;
            q_in = q;
        }
        if (l_out - l_in).abs() < 1e-12 {
            break;
        }
    }
    let (lambda_w, q_w) = (0.5 * (l_out + l_in), q_in);
    let (q_w, res) = solve(lambda_w, q_w);
    if res > near {
        return Err(topo(
            "the crease is lost where it meets the corner arc's cylinder",
        ));
    }
    let w = surfs[0].eval(q_w[0], s_of(shared_right[0], lambda_w));
    // The crease from X (lambda 0) to W (lambda_w), with its pcurves on
    // both blends; near X the surfaces are tangent and the solve loses its
    // footing, the interpolation through X takes over there.
    let mut cpts: Vec<(f64, Point3, Vec2, Vec2)> = vec![(
        1.0,
        w,
        surfs[0].uv(q_w[0], s_of(shared_right[0], lambda_w)),
        surfs[1].uv(q_w[1], q_w[2]),
    )];
    let mut guess = q_w;
    let steps = MITRE_SAMPLES;
    for k in (1..steps).rev() {
        let f = k as f64 / steps as f64;
        let lambda = lambda_w * f;
        let (q, res) = solve(lambda, guess);
        if res > near {
            if lambda < 0.3 * lambda_w.max(1e-9) || f < 0.3 {
                break;
            }
            return Err(topo(format!(
                "the two blends do not meet along a crease over the corner arc (off by {res:.2e} mm)"
            )));
        }
        guess = q;
        let s1 = s_of(shared_right[0], lambda);
        cpts.push((
            f,
            surfs[0].eval(q[0], s1),
            surfs[0].uv(q[0], s1),
            surfs[1].uv(q[1], q[2]),
        ));
    }
    cpts.push((
        0.0,
        x,
        surfs[0].uv(tx1, s_of(shared_right[0], 0.0)),
        surfs[1].uv(tx2, s_of(shared_right[1], 0.0)),
    ));
    cpts.reverse();
    let params: Vec<f64> = cpts.iter().map(|c| c.0).collect();
    let pts: Vec<Point3> = cpts.iter().map(|c| c.1).collect();
    let uv1: Vec<Vec2> = cpts.iter().map(|c| c.2).collect();
    let uv2: Vec<Vec2> = cpts.iter().map(|c| c.3).collect();
    let crease_uv = [uv1, uv2];
    // Each blend's trim on the cylinder, from W to Q, its contact on the
    // wall at the arc's end (on the seam).
    let iv = Interval::raw(0.0, 1.0);
    let key = arc.start;
    let mut corner_ends = Vec::with_capacity(2);
    for k in 0..2 {
        let p = &pieces[k];
        let (t_w, s_w) = if k == 0 {
            (q_w[0], s_of(shared_right[0], lambda_w))
        } else {
            (q_w[1], q_w[2])
        };
        let s_wall = s_of(shared_right[k], 1.0);
        let q_point = surfs[k].eval(p.t_v, s_wall);
        const DOWN: usize = 16;
        let mut dpts = Vec::with_capacity(DOWN + 1);
        let mut duvs = Vec::with_capacity(DOWN + 1);
        let mut dparams = Vec::with_capacity(DOWN + 1);
        for i in 0..=DOWN {
            let f = i as f64 / DOWN as f64;
            let s = s_w + (s_wall - s_w) * f;
            let t = if i == 0 {
                t_w
            } else if i == DOWN {
                p.t_v
            } else {
                // Between the arc's end (inside the cylinder) and W's
                // station (outside it, nearer the wall).
                let g = |t: f64| outside(surfs[k].eval(t, s));
                let (mut a, mut b) = (p.t_v, t_w);
                let (ga, gb) = (g(a), g(b));
                if ga > 0.0 || gb <= 0.0 {
                    return Err(topo("a blend's trim on the corner arc's cylinder is lost"));
                }
                for _ in 0..80 {
                    let m = 0.5 * (a + b);
                    if g(m) > 0.0 {
                        b = m;
                    } else {
                        a = m;
                    }
                    if (b - a).abs() < 1e-13 * (1.0 + a.abs()) {
                        break;
                    }
                }
                0.5 * (a + b)
            };
            dpts.push(if i == DOWN {
                q_point
            } else {
                surfs[k].eval(t, s)
            });
            duvs.push(surfs[k].uv(t, s));
            dparams.push(f);
        }
        let ((down, down_pc), (up, up_pc)) =
            both_ways(&dpts, &duvs, &dparams, "trim on the arc's cylinder")?;
        let ((crease, crease_pc), (rcrease, rcrease_pc)) =
            both_ways(&pts, &crease_uv[k], &params, "crease over the arc")?;
        let tx = if k == 0 { tx1 } else { tx2 };
        corner_ends.push(if shared_right[k] {
            // Left contact on the wall: Q, then W, then X on the plane.
            CornerEnd {
                vertex: p.v,
                tl: p.t_v,
                tr: tx,
                pl: q_point,
                pr: x,
                curve: up,
                iv,
                on_edge: Some((false, seams[k])),
                via: Some(Box::new(Via {
                    key,
                    arc: oa.arc,
                    point: w,
                    face: oa.wall,
                    curve: rcrease,
                    iv,
                    pc_blend: rcrease_pc,
                    first_shared: false,
                })),
                pc_blend: Some(up_pc),
            }
        } else {
            // Left contact on the plane: X, then W, then Q on the wall.
            CornerEnd {
                vertex: p.v,
                tl: tx,
                tr: p.t_v,
                pl: x,
                pr: q_point,
                curve: crease,
                iv,
                on_edge: Some((true, seams[k])),
                via: Some(Box::new(Via {
                    key,
                    arc: oa.arc,
                    point: w,
                    face: oa.wall,
                    curve: down,
                    iv,
                    pc_blend: down_pc,
                    first_shared: true,
                })),
                pc_blend: Some(crease_pc),
            }
        });
    }
    let mut feet = HashMap::new();
    feet.insert(oa.shared, x);
    feet.insert(oa.wall, w);
    Ok(Corner {
        vertex: key,
        ends: oa.ends.to_vec(),
        kind: CornerKind::OverArc {
            ends: corner_ends,
            arc: oa.arc,
            wall: oa.wall,
        },
        feet,
        convex: true,
    })
}

/// Closes the corner over `arc` once both blends are applied: in the
/// cylinder's loop, the arc and the seams' pieces above the blends give way
/// to the two blends' trims, and the arc goes.
pub(crate) fn close(
    body: &mut Body,
    key: VertexId,
    arc: EdgeId,
    wall: FaceId,
    state: &CornerState,
) -> Result<(), Fail> {
    let fit_tol = pcurve_tolerance(&body.tol) * 0.25;
    let trims: Vec<EdgeId> = state
        .over_arc
        .iter()
        .filter(|(k, _)| *k == key)
        .map(|(_, e)| *e)
        .collect();
    if trims.len() != 2 {
        return Err(topo(format!(
            "a corner over an arc has {} trims on the cylinder instead of two",
            trims.len()
        )));
    }
    let mut run: Vec<EdgeId> = state
        .splits
        .iter()
        .filter(|((k, _), _)| *k == key)
        .map(|(_, &(_, d))| d)
        .collect();
    run.push(arc);
    // The trims in the loop's order: the first goes on from where the run
    // started (the lower end of the first seam piece).
    let from = run_start(body, wall, &run)
        .ok_or_else(|| topo("the corner arc is not in its cylinder's loop"))?;
    let touches = |e: EdgeId| body.edges[e].start == from || body.edges[e].end == from;
    let seq = if touches(trims[0]) {
        [trims[0], trims[1]]
    } else {
        [trims[1], trims[0]]
    };
    replace_run(
        body,
        wall,
        &run,
        &[(seq[0], None, None), (seq[1], None, None)],
        fit_tol,
    )
    .map_err(|e| Fail::Other(e.to_string()))?;
    if let Some(edge) = body.edges.get(arc) {
        let cs: Vec<_> = edge.coedges.to_vec();
        for c in cs {
            detach(body, c);
        }
        body.remove_edge(arc);
    }
    Ok(())
}

/// The vertex a run of edges in `face`'s loop starts from.
fn run_start(body: &Body, face: FaceId, run: &[EdgeId]) -> Option<VertexId> {
    for &l in &body.faces[face].loops {
        let cs = &body.loops[l].coedges;
        let n = cs.len();
        let is_run = |i: usize| run.contains(&body.coedges[cs[i]].edge);
        if !(0..n).any(is_run) {
            continue;
        }
        let start = (0..n).find(|&i| is_run(i) && !is_run((i + n - 1) % n))?;
        return Some(body.coedge_start(cs[start]));
    }
    None
}
