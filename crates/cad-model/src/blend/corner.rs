//! Corners: a vertex where three blended chains meet. With equal radii
//! the three rolling balls coincide there in one ball touching all three
//! faces, every blend ends on it with a great-circle arc, and the corner
//! is the spherical triangle between the arcs; equal-distance chamfers
//! end on the lines between the points where their set-back curves
//! cross on each face, and the corner is the flat triangle through them.

use super::chain::Chain;
use super::station::{Section, Solver, Station, sides};
use super::topology::Fail;
use cad_brep::{Body, EdgeId, FaceId, VertexId};
use cad_geom::{Circle3, Curve3, Line3, Surface};
use cad_math::{Frame, Interval, Point3, Vec2, Vec3};
use std::collections::HashMap;

mod patch;

/// One chain's end at a corner: where its blend stops and what closes
/// it.
#[derive(Clone, Debug)]
pub(crate) struct CornerEnd {
    /// The corner's vertex.
    pub vertex: VertexId,
    /// The piece's own parameters where its left and right contact
    /// curves end.
    pub tl: f64,
    pub tr: f64,
    /// The contact points there (shared with the neighbouring chains).
    pub pl: Point3,
    pub pr: Point3,
    /// The curve closing the blend, from the left contact to the right.
    pub curve: Curve3,
    pub iv: Interval,
    /// The contact's end on this side (`true`: the right side) lies on
    /// this unblended edge of the body, which is split there (a mitre:
    /// the edge the two blends meet on).
    pub on_edge: Option<(bool, EdgeId)>,
    /// The closing curve's pcurve on the blend, in the curve's own
    /// parameter, when it is known (a mitre: fitting it would cost a
    /// second).
    pub pc_blend: Option<cad_geom::Curve2>,
    /// A closing of two edges through a vertex between them (over a corner
    /// arc, [`super::over_arc`]): `curve` is the first, from the left
    /// contact's end to the vertex, and this the second, on to the right.
    pub via: Option<Box<Via>>,
}

/// The second edge of a closing that goes through a vertex.
#[derive(Clone, Debug)]
pub(crate) struct Via {
    /// The corner's identity, shared by the two blends that meet over the
    /// arc (their own end vertices differ): the vertices on the faces and
    /// the edge they share are keyed by it.
    pub key: VertexId,
    /// The arc the blends meet over: it leaves the plane's loop with the
    /// first of them.
    pub arc: EdgeId,
    /// The vertex between the two edges and the face it lies on.
    pub point: Point3,
    pub face: FaceId,
    /// The second edge, from the vertex to the right contact's end.
    pub curve: Curve3,
    pub iv: Interval,
    /// Its pcurve on the blend, in its own parameter.
    pub pc_blend: cad_geom::Curve2,
    /// Which of the two is the edge the blends share (the crease); the
    /// other is the blend's own trim on the arc's wall.
    pub first_shared: bool,
}

/// The corner's own geometry.
#[derive(Clone, Debug)]
pub(crate) enum CornerKind {
    /// The ball touching the three faces (convex: inside the material).
    Ball { center: Point3, radius: f64 },
    /// The flat triangle through the three crossing points.
    Flat { normal: Vec3 },
    /// Two blends meeting at a vertex whose third edge is not blended:
    /// they are trimmed against each other along their intersection
    /// (the mitre), from where their contacts on the shared face cross to
    /// where they meet on the third edge. The ends are precomputed, in
    /// the order of `Corner::ends`.
    Mitre { ends: Vec<CornerEnd> },
    /// Two blends meeting over a corner arc they cannot go round, as at a
    /// sharp corner ([`super::over_arc`]): the ends are precomputed, in the
    /// order of `Corner::ends`; `arc` is left out of the chains and goes,
    /// and the arc's `wall` is trimmed by the blends.
    OverArc {
        ends: Vec<CornerEnd>,
        arc: EdgeId,
        wall: FaceId,
    },
    /// A rational triangular transition between three non-circular rounds.
    Patch {
        ends: Vec<CornerEnd>,
        surface: Box<Surface>,
        same_sense: bool,
        points: [Point3; 3],
    },
}

/// A corner: the vertex, the chains that end there and the geometry.
#[derive(Clone, Debug)]
pub(crate) struct Corner {
    pub vertex: VertexId,
    /// `(chain, chain_end)` of the three chains, in chain order.
    pub ends: Vec<(usize, bool)>,
    pub kind: CornerKind,
    /// The contact point on each face around the vertex.
    pub feet: HashMap<FaceId, Point3>,
    pub convex: bool,
}

/// The vertices where the ends of open chains meet, with the ends there.
pub(crate) fn corner_vertices(
    body: &Body,
    chains: &[Chain],
) -> Vec<(VertexId, Vec<(usize, bool)>)> {
    let mut at: Vec<(VertexId, Vec<(usize, bool)>)> = Vec::new();
    for (ci, c) in chains.iter().enumerate() {
        if c.closed {
            continue;
        }
        for end in [false, true] {
            let v = c.vertex(body, end);
            match at.iter_mut().find(|(x, _)| *x == v) {
                Some((_, ends)) => ends.push((ci, end)),
                None => at.push((v, vec![(ci, end)])),
            }
        }
    }
    at.into_iter().filter(|(_, ends)| ends.len() > 1).collect()
}

/// The section of chain `ci` at its end `end` (the piece there, in that
/// piece's terms).
pub(crate) fn end_section(
    chain: &Chain,
    sections: &[Section],
    end: bool,
) -> (EdgeId, bool, Section) {
    let k = if end { chain.edges.len() - 1 } else { 0 };
    let (e, fwd) = chain.edges[k];
    (e, fwd, sections[k].clone())
}

/// Solves the corners: every vertex where chain ends meet must be a
/// vertex of exactly three edges, either all three blended with the same
/// section and convexity (a ball or flat corner) or two of them (a
/// mitre against the third).
pub(crate) fn corners(
    body: &Body,
    chains: &[Chain],
    sections: &[Vec<Section>],
    weight_scale: f64,
) -> Result<Vec<Corner>, Fail> {
    let tol = body.tol;
    let mut out = Vec::new();
    for (v, ends) in corner_vertices(body, chains) {
        let valence = body.vertices[v].edges.len();
        if valence != 3 || !(ends.len() == 3 || ends.len() == 2) {
            return Err(Fail::Topology(format!(
                "{} blends meet at a vertex of {valence} edges; corners are handled where three blended edges meet, or two with the third edge left alone, and nothing else",
                ends.len()
            )));
        }
        // The pieces, their sections and sides.
        let mut pieces = Vec::with_capacity(3);
        for &(ci, end) in &ends {
            let (e, fwd, section) = end_section(&chains[ci], &sections[ci], end);
            let sd = sides(body, e).map_err(|e| Fail::Topology(e.to_string()))?;
            pieces.push((e, fwd, section, sd));
        }
        if ends.len() == 2 {
            out.push(mitre_corner(body, v, &ends, &pieces, weight_scale)?);
            continue;
        }
        if weight_scale < 1.0
            || pieces
                .iter()
                .any(|p| matches!(p.2, Section::TwoLengths { .. }))
        {
            out.push(patch::build(body, v, &ends, &pieces, weight_scale)?);
            continue;
        }
        let first = pieces[0].2.clone();
        let same = pieces.iter().all(|p| match (&p.2, &first) {
            (Section::Ball(a), Section::Ball(b)) => (a - b).abs() <= tol.linear,
            (Section::Cut { left: a, right: b }, Section::Cut { left: c, right: d }) => {
                (a - b).abs() <= tol.linear
                    && (a - c).abs() <= tol.linear
                    && (a - d).abs() <= tol.linear
            }
            _ => false,
        });
        if !same {
            return Err(Fail::Topology(
                "blends of different sizes (or distance-angle chamfers, variable or chord fillets) meet at a corner; equal constant sizes only for now".into(),
            ));
        }
        let convex = pieces[0].3.convex;
        if pieces.iter().any(|p| p.3.convex != convex) {
            return Err(Fail::Topology(
                "convex and concave blends meet at a corner".into(),
            ));
        }
        let faces: Vec<FaceId> = body.vertex_faces(v);
        if faces.len() != 3 {
            return Err(Fail::Topology(format!(
                "{} faces meet at a corner vertex; three are needed",
                faces.len()
            )));
        }
        let corner = match first {
            Section::Ball(r) => ball_corner(body, v, &ends, &pieces, &faces, r, convex)?,
            Section::Cut { left: d, .. } => {
                flat_corner(body, v, &ends, &pieces, &faces, d, convex)?
            }
            _ => unreachable!(),
        };
        out.push(corner);
    }
    Ok(out)
}

/// A face's point and outward normal nearest `p`.
fn foot(body: &Body, f: FaceId, p: Point3, hint: Option<Vec2>) -> (Point3, Vec3, Vec2) {
    let s = &body.faces[f].surface;
    let uv = match hint {
        Some(h) => s.closest_point_near(p, h),
        None => {
            let (u, v) = s.closest_point(p);
            Vec2::new(u, v)
        }
    };
    (s.eval(uv.x, uv.y), body.face_normal_at(f, uv), uv)
}

/// The ball touching the three faces near `v`: Newton on the footpoints
/// (the three offsets meet), seeded from the first piece's station at
/// the vertex.
fn ball_corner(
    body: &Body,
    v: VertexId,
    ends: &[(usize, bool)],
    pieces: &[(EdgeId, bool, Section, super::station::Sides)],
    faces: &[FaceId],
    r: f64,
    convex: bool,
) -> Result<Corner, Fail> {
    let tol = body.tol;
    let sigma = if convex { -1.0 } else { 1.0 };
    // Seed: the first piece's station at the vertex.
    let (e, fwd, section, sd) = pieces[0].clone();
    let solver = Solver::new(body, sd, section);
    let edge = &body.edges[e];
    let t_v = if fwd == ends[0].1 {
        edge.interval.t1
    } else {
        edge.interval.t0
    };
    let st: Station = solver
        .solve(t_v, None)
        .map_err(|tr| Fail::Station(t_v, tr))?;
    let mut uvs: Vec<Vec2> = faces
        .iter()
        .map(|&f| foot(body, f, st.center, None).2)
        .collect();
    // Unknowns: the three footpoints; equations: F1 + σ r n1 = F2 + σ r n2
    // = F3 + σ r n3 (six), solved by Gauss-Newton with a numerical
    // Jacobian.
    let residual = |uvs: &[Vec2]| -> ([f64; 6], Point3) {
        let c: Vec<Point3> = (0..3)
            .map(|i| {
                let (p, n, _) = foot(body, faces[i], Point3::ZERO, Some(uvs[i]));
                let _ = p;
                let s = &body.faces[faces[i]].surface;
                s.eval(uvs[i].x, uvs[i].y) + n * (sigma * r)
            })
            .collect();
        let d1 = c[0] - c[1];
        let d2 = c[1] - c[2];
        (
            [d1.x, d1.y, d1.z, d2.x, d2.y, d2.z],
            (c[0] + c[1] + c[2]) / 3.0,
        )
    };
    let norm = |f: &[f64; 6]| f.iter().map(|x| x * x).sum::<f64>().sqrt();
    let (mut f, mut center) = residual(&uvs);
    for _ in 0..60 {
        if norm(&f) < 1e-11 * r.max(1.0) {
            break;
        }
        // Jacobian 6 × 6 by central differences.
        let mut j = [[0.0; 6]; 6];
        for k in 0..6 {
            let h = 1e-6 * (1.0 + uvs[k / 2][k % 2].abs());
            let mut up = uvs.clone();
            let mut dn = uvs.clone();
            up[k / 2][k % 2] += h;
            dn[k / 2][k % 2] -= h;
            let (fu, _) = residual(&up);
            let (fd, _) = residual(&dn);
            for row in 0..6 {
                j[row][k] = (fu[row] - fd[row]) / (2.0 * h);
            }
        }
        let rhs: [f64; 6] = [-f[0], -f[1], -f[2], -f[3], -f[4], -f[5]];
        let Some(dx) = solve6(j, rhs) else {
            return Err(Fail::Topology("the corner ball could not be solved".into()));
        };
        let n0 = norm(&f);
        let mut step = 1.0;
        let mut accepted = false;
        for _ in 0..12 {
            let mut trial = uvs.clone();
            for k in 0..6 {
                trial[k / 2][k % 2] += dx[k] * step;
            }
            let (ft, ct) = residual(&trial);
            if norm(&ft) < n0 || step < 1e-3 {
                uvs = trial;
                f = ft;
                center = ct;
                accepted = true;
                break;
            }
            step *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    if norm(&f) > tol.linear * 1e-2 {
        return Err(Fail::Topology(
            "the three faces at the corner have no ball touching them all".into(),
        ));
    }
    let mut feet = HashMap::new();
    for (i, &fc) in faces.iter().enumerate() {
        let s = &body.faces[fc].surface;
        feet.insert(fc, s.eval(uvs[i].x, uvs[i].y));
    }
    Ok(Corner {
        vertex: v,
        ends: ends.to_vec(),
        kind: CornerKind::Ball { center, radius: r },
        feet,
        convex,
    })
}

/// The parameters of the closest approach of two curves over their
/// intervals (a coarse grid, then alternating projections) and the
/// distance there.
pub(crate) fn closest_params(
    a: &Curve3,
    ia: Interval,
    b: &Curve3,
    ib: Interval,
) -> (f64, f64, f64) {
    const N: usize = 48;
    let pa: Vec<(f64, Point3)> = (0..=N)
        .map(|i| {
            let t = ia.lerp(i as f64 / N as f64);
            (t, a.eval(t))
        })
        .collect();
    let pb: Vec<(f64, Point3)> = (0..=N)
        .map(|i| {
            let t = ib.lerp(i as f64 / N as f64);
            (t, b.eval(t))
        })
        .collect();
    let mut best = (ia.t0, ib.t0, f64::INFINITY);
    for &(ta, p) in &pa {
        for &(tb, q) in &pb {
            let d = p.distance(q);
            if d < best.2 {
                best = (ta, tb, d);
            }
        }
    }
    let (ta, tb) = refine_closest(a, ia, b, ib, best.0, best.1);
    (ta, tb, a.eval(ta).distance(b.eval(tb)))
}

/// Refines `(ta, tb)` to the closest approach of curves `a` and `b` over
/// their intervals.
pub(crate) fn refine_closest(
    a: &Curve3,
    ia: Interval,
    b: &Curve3,
    ib: Interval,
    mut ta: f64,
    mut tb: f64,
) -> (f64, f64) {
    // Gauss-Newton on |a(ta) - b(tb)|: quadratic where the curves cross.
    // (Projecting each point on the other curve in turn converges by the
    // factor cos^2 of their angle per step: contacts of two blends whose
    // edges turn by a few degrees were left microns apart and the mitre
    // refused.)
    for _ in 0..50 {
        let r = a.eval(ta) - b.eval(tb);
        let (da, db) = (a.deriv(ta), -b.deriv(tb));
        let (m11, m12, m22) = (da.dot(da), da.dot(db), db.dot(db));
        let (g1, g2) = (da.dot(r), db.dot(r));
        let det = m11 * m22 - m12 * m12;
        if det.abs() <= 1e-300 {
            break;
        }
        let na = ia.clamp(ta + (-g1 * m22 + g2 * m12) / det);
        let nb = ib.clamp(tb + (-g2 * m11 + g1 * m12) / det);
        let moved = (na - ta).abs() + (nb - tb).abs();
        ta = na;
        tb = nb;
        if moved < 1e-13 * (1.0 + ta.abs() + tb.abs()) {
            break;
        }
    }
    // Where the curves do not cross (or an end stopped the step), the
    // alternate projections settle on the nearest points.
    for _ in 0..40 {
        let (na, pa) = a.closest_point_in(b.eval(tb), ia);
        let (nb, _) = b.closest_point_in(pa, ib);
        let moved = (na - ta).abs() + (nb - tb).abs();
        ta = na;
        tb = nb;
        if moved < 1e-13 * (1.0 + ta.abs() + tb.abs()) {
            break;
        }
    }
    (ta, tb)
}

/// Solves a 3 × 3 system by Gaussian elimination with partial pivoting.
pub(crate) fn solve3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let mut piv = col;
        for r in col + 1..3 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for r in col + 1..3 {
            let f = a[r][col] / a[col][col];
            for c in col..3 {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = [0.0; 3];
    for r in (0..3).rev() {
        let mut s = b[r];
        for c in r + 1..3 {
            s -= a[r][c] * x[c];
        }
        x[r] = s / a[r][r];
    }
    Some(x)
}

/// The number of samples along a mitre curve.
pub(crate) const MITRE_SAMPLES: usize = 24;

/// Two blends meeting at vertex `v` with the third edge left alone: the
/// blend surfaces (extended past the vertex) are intersected from the
/// point where their contact curves on the shared face cross to the
/// point where their contacts on the other two faces meet, on the third
/// edge. Each blend ends on that curve; nothing closes the corner.
fn mitre_corner(
    body: &Body,
    v: VertexId,
    ends: &[(usize, bool)],
    pieces: &[(EdgeId, bool, Section, super::station::Sides)],
    weight_scale: f64,
) -> Result<Corner, Fail> {
    use super::surface::BlendSurface;
    let tol = body.tol;
    let fit_tol = cad_brep::validate::pcurve_tolerance(&tol) * 0.25;
    let (sd1, sd2) = (pieces[0].3, pieces[1].3);
    // The shared face and each piece's other face.
    let shared = [sd1.left, sd1.right]
        .into_iter()
        .find(|f| *f == sd2.left || *f == sd2.right)
        .ok_or_else(|| {
            Fail::Topology("two blends meet at a vertex without a face in common".into())
        })?;
    let wall = |sd: &super::station::Sides| if sd.left == shared { sd.right } else { sd.left };
    let (w1, w2) = (wall(&sd1), wall(&sd2));
    if w1 == w2 {
        return Err(Fail::Topology(
            "two blends meet at a vertex on the same two faces".into(),
        ));
    }
    // The third edge, between the two other faces.
    let third = body.vertices[v]
        .edges
        .iter()
        .copied()
        .find(|&e| {
            e != pieces[0].0 && e != pieces[1].0 && {
                let f = body.edge_faces(e);
                f.len() == 2 && f.contains(&w1) && f.contains(&w2)
            }
        })
        .ok_or_else(|| Fail::Topology("no edge between the other faces at the corner".into()))?;
    if pieces[0].3.convex != pieces[1].3.convex {
        return Err(Fail::Topology(
            "convex and concave blends meet at a corner".into(),
        ));
    }
    // Both blends, extended past the vertex.
    let mut surfs: Vec<BlendSurface> = Vec::with_capacity(2);
    for (e, _, section, sd) in pieces.iter().take(2) {
        let solver = Solver::new(body, *sd, section.clone());
        let ext = 2.0 * section.size() + 100.0 * tol.linear;
        let mut stations = solver
            .stations(fit_tol, ext, false, false)
            .map_err(|(t, tr)| Fail::Station(t, tr))?;
        stations.weight_scale = weight_scale;
        if !stations.monotone() {
            return Err(Fail::SelfIntersecting);
        }
        let surf = BlendSurface::build(
            stations,
            &body.edges[*e].curve,
            (&body.faces[sd.left].surface, &body.faces[sd.right].surface),
            &tol,
            fit_tol,
        )
        .map_err(|e| Fail::Other(e.to_string()))?;
        surfs.push(surf);
    }
    let shared_right = [sd1.right == shared, sd2.right == shared];
    // X: where the contacts on the shared face cross; W: where the
    // contacts on the other faces meet, on the third edge.
    // The search stays near the corner: an edge may end at the same
    // vertex with both ends (the two arcs of a figure-8).
    let ranges: Vec<Interval> = (0..2)
        .map(|k| {
            let (e, fwd, section, _) = &pieces[k];
            let edge = &body.edges[*e];
            let own_end = *fwd == ends[k].1;
            let t_v = if own_end {
                edge.interval.t1
            } else {
                edge.interval.t0
            };
            let reach = 2.0 * section.size() / edge.curve.deriv(t_v).length().max(1e-12);
            let range = surfs[k].stations.range();
            if own_end {
                Interval::raw((t_v - reach).max(range.t0), range.t1)
            } else {
                Interval::raw(range.t0, (t_v + reach).min(range.t1))
            }
        })
        .collect();
    let cross = |right: [bool; 2]| -> (f64, f64, Point3, f64) {
        let (c1, c2) = (surfs[0].contact(right[0]), surfs[1].contact(right[1]));
        let (t1, t2, d) = closest_params(c1, ranges[0], c2, ranges[1]);
        (t1, t2, (c1.eval(t1) + c2.eval(t2)) * 0.5, d)
    };
    let near = fit_tol * 8.0;
    let (tx1, tx2, x, dx) = cross(shared_right);
    if dx > near {
        return Err(Fail::Topology(format!(
            "the two blends' contact curves on their common face do not cross (off by {dx:.2e} mm)"
        )));
    }
    let (tw1, tw2, w, dw) = cross([!shared_right[0], !shared_right[1]]);
    if dw > near {
        return Err(Fail::Topology(format!(
            "the two blends' contacts on the faces across the corner do not meet (off by {dw:.2e} mm)"
        )));
    }
    let third_edge = &body.edges[third];
    let (_, on_third) = third_edge.curve.closest_point_in(w, third_edge.interval);
    if on_third.distance(w) > near {
        return Err(Fail::Topology(format!(
            "the two blends meet off the edge between the faces across the corner (at {w:?}, {:.2e} mm from it)",
            on_third.distance(w)
        )));
    }
    // The mitre: S1(t1, s1) = S2(t2, s2), walked in s1 from the shared
    // face's contact to the other one.
    let s_of = |right: bool, lambda: f64| if right { 1.0 - lambda } else { lambda };
    // Walked from W, where the surfaces cross squarely, towards X, where
    // both are tangent to the shared face and so to each other (the
    // solve loses its footing there; the last samples are left to the
    // interpolation through X).
    let mut samples: Vec<(f64, Point3)> = vec![(1.0, w)];
    let mut uvs: [Vec<(f64, Vec2)>; 2] = [
        vec![(1.0, surfs[0].uv(tw1, s_of(shared_right[0], 1.0)))],
        vec![(1.0, surfs[1].uv(tw2, s_of(shared_right[1], 1.0)))],
    ];
    let mut guess = [tw1, tw2, s_of(shared_right[1], 1.0)];
    let mut lost = false;
    for k in (1..MITRE_SAMPLES).rev() {
        let lambda = k as f64 / MITRE_SAMPLES as f64;
        let s1 = s_of(shared_right[0], lambda);
        let residual =
            |q: &[f64; 3]| -> Vec3 { surfs[0].eval(q[0], s1) - surfs[1].eval(q[1], q[2]) };
        let mut q = guess;
        let mut f = residual(&q);
        for _ in 0..60 {
            if f.length() < 1e-10 * (1.0 + x.distance(w)) {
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
        if f.length() > near {
            if lambda < 0.3 {
                lost = true;
                break;
            }
            return Err(Fail::Topology(format!(
                "the two blends do not meet along a mitre (off by {:.2e} mm)",
                f.length()
            )));
        }
        guess = q;
        samples.push((lambda, surfs[0].eval(q[0], s1)));
        uvs[0].push((lambda, surfs[0].uv(q[0], s1)));
        uvs[1].push((lambda, surfs[1].uv(q[1], q[2])));
    }
    let _ = lost;
    samples.push((0.0, x));
    uvs[0].push((0.0, surfs[0].uv(tx1, s_of(shared_right[0], 0.0))));
    uvs[1].push((0.0, surfs[1].uv(tx2, s_of(shared_right[1], 0.0))));
    samples.reverse();
    uvs[0].reverse();
    uvs[1].reverse();
    let params: Vec<f64> = samples.iter().map(|s| s.0).collect();
    let pts: Vec<Point3> = samples.iter().map(|s| s.1).collect();
    // The mitre's pcurves on each blend, in the direction of its end's
    // curve (left contact to right).
    let pc_fit = |uv: &[(f64, Vec2)], reverse: bool| -> Result<cad_geom::Curve2, Fail> {
        let (params, pts): (Vec<f64>, Vec<Vec3>) = if reverse {
            uv.iter()
                .rev()
                .map(|(l, p)| (1.0 - l, Vec3::new(p.x, p.y, 0.0)))
                .unzip()
        } else {
            uv.iter()
                .map(|(l, p)| (*l, Vec3::new(p.x, p.y, 0.0)))
                .unzip()
        };
        Ok(cad_geom::Curve2::BSpline(
            cad_geom::Nurbs::interpolate_with_params(&pts, &params, 3)
                .map_err(|e| Fail::Other(format!("mitre pcurve: {e}")))?,
        ))
    };
    let pcs: Vec<cad_geom::Curve2> = (0..2)
        .map(|k| pc_fit(&uvs[k], shared_right[k]))
        .collect::<Result<_, _>>()?;
    let fit = |pts: &[Point3], params: &[f64]| -> Result<Curve3, Fail> {
        Ok(Curve3::BSpline(
            cad_geom::Nurbs::interpolate_with_params(pts, params, 3)
                .map_err(|e| Fail::Other(format!("mitre curve: {e}")))?,
        ))
    };
    let x_to_w = fit(&pts, &params)?;
    let reversed: Vec<Point3> = pts.iter().rev().copied().collect();
    let rparams: Vec<f64> = params.iter().rev().map(|l| 1.0 - l).collect();
    let w_to_x = fit(&reversed, &rparams)?;
    let iv = Interval::raw(0.0, 1.0);
    let mut corner_ends = Vec::with_capacity(2);
    for (k, (sr, (tx, tw))) in shared_right
        .iter()
        .zip([(tx1, tw1), (tx2, tw2)])
        .enumerate()
    {
        // From the left contact's end to the right one's.
        corner_ends.push(if *sr {
            CornerEnd {
                vertex: v,
                tl: tw,
                tr: tx,
                pl: w,
                pr: x,
                curve: w_to_x.clone(),
                iv,
                on_edge: Some((false, third)),
                via: None,
                pc_blend: Some(pcs[k].clone()),
            }
        } else {
            CornerEnd {
                vertex: v,
                tl: tx,
                tr: tw,
                pl: x,
                pr: w,
                curve: x_to_w.clone(),
                iv,
                on_edge: Some((true, third)),
                via: None,
                pc_blend: Some(pcs[k].clone()),
            }
        });
    }
    let mut feet = HashMap::new();
    feet.insert(shared, x);
    feet.insert(w1, w);
    feet.insert(w2, w);
    Ok(Corner {
        vertex: v,
        ends: ends.to_vec(),
        kind: CornerKind::Mitre { ends: corner_ends },
        feet,
        convex: pieces[0].3.convex,
    })
}

/// Solves a 6 × 6 system by Gaussian elimination with partial pivoting.
fn solve6(mut a: [[f64; 6]; 6], mut b: [f64; 6]) -> Option<[f64; 6]> {
    for col in 0..6 {
        let mut piv = col;
        for r in col + 1..6 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for r in col + 1..6 {
            let f = a[r][col] / a[col][col];
            for c in col..6 {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = [0.0; 6];
    for r in (0..6).rev() {
        let mut s = b[r];
        for c in r + 1..6 {
            s -= a[r][c] * x[c];
        }
        x[r] = s / a[r][r];
    }
    Some(x)
}

/// The flat corner of three equal chamfers: on each face the two
/// set-back curves cross at the point `d` from both edges.
fn flat_corner(
    body: &Body,
    v: VertexId,
    ends: &[(usize, bool)],
    pieces: &[(EdgeId, bool, Section, super::station::Sides)],
    faces: &[FaceId],
    d: f64,
    convex: bool,
) -> Result<Corner, Fail> {
    let mut feet = HashMap::new();
    for &fc in faces {
        // The two chain edges on this face.
        let on_face: Vec<usize> = (0..3)
            .filter(|&k| pieces[k].3.left == fc || pieces[k].3.right == fc)
            .collect();
        if on_face.len() != 2 {
            return Err(Fail::Topology(
                "a corner face does not border two of the edges".into(),
            ));
        }
        let (ka, kb) = (on_face[0], on_face[1]);
        let (ea, fwd_a, section_a, sd_a) = pieces[ka].clone();
        let other = &body.edges[pieces[kb].0];
        let solver = Solver::new(body, sd_a, section_a);
        let edge = &body.edges[ea];
        let right = sd_a.right == fc;
        let contact = |t: f64| -> Result<Point3, Fail> {
            let st = solver.solve(t, None).map_err(|tr| Fail::Station(t, tr))?;
            Ok(if right { st.cr } else { st.cl })
        };
        // Along the edge from its vertex end: the contact's distance to
        // the other edge grows from 0 to d.
        let at_v = fwd_a == ends[ka].1;
        let (t_v, t_far) = if at_v {
            (edge.interval.t1, edge.interval.t0)
        } else {
            (edge.interval.t0, edge.interval.t1)
        };
        let dist = |t: f64| -> Result<f64, Fail> {
            let p = contact(t)?;
            let (_, q) = other.curve.closest_point_in(p, other.interval);
            Ok(q.distance(p) - d)
        };
        let (mut a, mut b) = (t_v, t_far);
        let (mut ga, mut gb) = (dist(a)?, dist(b)?);
        if ga.signum() == gb.signum() {
            return Err(Fail::TooShort);
        }
        for _ in 0..80 {
            let m = 0.5 * (a + b);
            let gm = dist(m)?;
            if gm.abs() < body.tol.linear * 1e-3 {
                a = m;
                b = m;
                break;
            }
            if gm.signum() == ga.signum() {
                a = m;
                ga = gm;
            } else {
                b = m;
                gb = gm;
            }
        }
        let _ = gb;
        feet.insert(fc, contact(0.5 * (a + b))?);
    }
    let pts: Vec<Point3> = faces.iter().map(|f| feet[f]).collect();
    let mut normal = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalize_or_zero();
    // Outward: at a convex corner the material lies beyond the triangle
    // (away from the vertex), so the outward normal points back towards
    // the vertex; the other way round at a concave one.
    let away = (pts[0] + pts[1] + pts[2]) / 3.0 - body.vertices[v].point;
    if normal.dot(away) * if convex { -1.0 } else { 1.0 } < 0.0 {
        normal = -normal;
    }
    Ok(Corner {
        vertex: v,
        ends: ends.to_vec(),
        kind: CornerKind::Flat { normal },
        feet,
        convex,
    })
}

impl Corner {
    /// The end of chain `ci` (at `end`) on this corner: the piece's
    /// parameters where its contacts reach the corner's feet, the feet
    /// and the closing curve.
    pub fn end_of(
        &self,
        body: &Body,
        ci: usize,
        chain: &Chain,
        sections: &[Section],
        end: bool,
    ) -> Result<CornerEnd, Fail> {
        if let CornerKind::Mitre { ends }
        | CornerKind::Patch { ends, .. }
        | CornerKind::OverArc { ends, .. } = &self.kind
        {
            let k = self
                .ends
                .iter()
                .position(|&(c, e)| c == ci && e == end)
                .ok_or_else(|| Fail::Topology("a chain end is not on its corner".into()))?;
            return Ok(ends[k].clone());
        }
        let (e, fwd, section) = end_section(chain, sections, end);
        let sd = sides(body, e).map_err(|e| Fail::Topology(e.to_string()))?;
        let solver = Solver::new(body, sd, section.clone());
        let edge = &body.edges[e];
        let own_end = fwd == end;
        let (t_v, t_far) = if own_end {
            (edge.interval.t1, edge.interval.t0)
        } else {
            (edge.interval.t0, edge.interval.t1)
        };
        let pl = self.feet[&sd.left];
        let pr = self.feet[&sd.right];
        // The parameter where a contact curve reaches its foot: the
        // contact nearest the foot, found by bisection on the sign of the
        // tangent component.
        let reach = |right: bool, target: Point3| -> Result<f64, Fail> {
            let g = |t: f64| -> Result<f64, Fail> {
                let st = solver.solve(t, None).map_err(|tr| Fail::Station(t, tr))?;
                let c = if right { st.cr } else { st.cl };
                Ok((c - target).dot(st.d))
            };
            let ext = 2.0 * section.size() / edge.curve.deriv(t_v).length().max(1e-12);
            let beyond = if own_end { t_v + ext } else { t_v - ext };
            let (mut a, mut b) = (t_far, beyond);
            let (mut ga, gb) = (g(a)?, g(b)?);
            if ga.signum() == gb.signum() {
                return Err(Fail::TooShort);
            }
            for _ in 0..80 {
                let m = 0.5 * (a + b);
                let gm = g(m)?;
                if gm.abs() < body.tol.linear * 1e-4 {
                    return Ok(m);
                }
                if gm.signum() == ga.signum() {
                    a = m;
                    ga = gm;
                } else {
                    b = m;
                }
            }
            Ok(0.5 * (a + b))
        };
        let tl = reach(false, pl)?;
        let tr = reach(true, pr)?;
        let (curve, iv) = match self.kind {
            CornerKind::Ball { center, radius } => {
                let x = (pl - center) / radius;
                let b = (pr - center).normalize_or_zero();
                let z = x.cross(b).normalize_or_zero();
                let phi = b.dot(x).clamp(-1.0, 1.0).acos();
                (
                    Curve3::Circle(Circle3 {
                        frame: Frame {
                            origin: center,
                            x,
                            y: z.cross(x),
                            z,
                        },
                        radius,
                    }),
                    Interval::raw(0.0, phi),
                )
            }
            CornerKind::Flat { .. } => {
                let len = (pr - pl).length();
                (
                    Curve3::Line(Line3 {
                        origin: pl,
                        dir: (pr - pl) / len,
                    }),
                    Interval::raw(0.0, len),
                )
            }
            CornerKind::Mitre { .. } | CornerKind::Patch { .. } | CornerKind::OverArc { .. } => {
                unreachable!()
            }
        };
        Ok(CornerEnd {
            vertex: self.vertex,
            tl,
            tr,
            pl,
            pr,
            curve,
            iv,
            on_edge: None,
            via: None,
            pc_blend: None,
        })
    }

    /// The corner's surface, oriented outwards.
    pub fn surface(&self) -> (Surface, bool) {
        let feet: Vec<Point3> = self.feet.values().copied().collect();
        let mean = feet.iter().fold(Vec3::ZERO, |a, p| a + *p) / feet.len() as f64;
        match &self.kind {
            CornerKind::Ball { center, radius } => {
                // The patch around the equator at u = 0, away from the
                // seam and the poles.
                let x = (mean - center).normalize_or_zero();
                let frame = orthonormal(Frame {
                    origin: *center,
                    x,
                    y: Vec3::ZERO,
                    z: Vec3::ZERO,
                });
                (Surface::sphere(frame, *radius), self.convex)
            }
            CornerKind::Flat { normal } => {
                (Surface::plane(Frame::from_normal(mean, *normal)), true)
            }
            CornerKind::Patch {
                surface,
                same_sense,
                ..
            } => (surface.as_ref().clone(), *same_sense),
            CornerKind::Mitre { .. } | CornerKind::OverArc { .. } => unreachable!(),
        }
    }
}

/// Adds the corner's face once every chain has made its closing edge:
/// the face's loop is the cycle of those edges. A mitre has no face: its
/// two blends share the one closing edge.
pub(crate) fn close(
    body: &mut Body,
    corner: &Corner,
    state: &super::topology::CornerState,
    feature: u32,
    role: &str,
) -> Result<Option<FaceId>, Fail> {
    if let CornerKind::OverArc { arc, wall, .. } = &corner.kind {
        super::over_arc::close(body, corner.vertex, *arc, *wall, state)?;
        return Ok(None);
    }
    let edges: Vec<EdgeId> = state
        .edges
        .iter()
        .filter(|(v, _)| *v == corner.vertex)
        .map(|(_, e)| *e)
        .collect();
    if matches!(corner.kind, CornerKind::Mitre { .. }) {
        if edges.len() != 1 {
            return Err(Fail::Topology(format!(
                "a mitre has {} closing edges instead of one",
                edges.len()
            )));
        }
        return Ok(None);
    }
    if edges.len() != 3 {
        return Err(Fail::Topology(format!(
            "a corner has {} closing edges instead of three",
            edges.len()
        )));
    }
    let (surface, same_sense) = corner.surface();
    let vname = body.vertices.get(corner.vertex).map(|v| v.name);
    let name = cad_brep::TopoName::derived(
        feature,
        &format!("{role}_corner"),
        &[vname.unwrap_or(cad_brep::TopoName::NONE)],
    );
    let shell = body.faces[body.coedge_face(body.edges[edges[0]].coedges[0])].shell;
    let face = body.add_face(surface.clone(), same_sense, name);
    let lp = body.add_loop(face, true);
    // The cycle: start along the first edge, then the edge at its end.
    let mut remaining: Vec<EdgeId> = edges[1..].to_vec();
    let mut cur = (edges[0], true);
    let mut at = body.edges[edges[0]].end;
    for _ in 0..3 {
        let (e, forward) = cur;
        // The pcurve continues from the previous coedge's end (the
        // periodic branch of the sphere).
        if let CornerKind::Patch { points, .. } = &corner.kind {
            patch::add_boundary(body, lp, e, forward, points, feature, name)?;
        } else {
            body.add_coedge_auto(lp, e, forward);
        }
        if remaining.is_empty() {
            break;
        }
        let next = remaining
            .iter()
            .position(|&x| body.edges[x].start == at || body.edges[x].end == at)
            .ok_or_else(|| Fail::Topology("a corner's edges do not form a cycle".into()))?;
        let ne = remaining.remove(next);
        let forward = body.edges[ne].start == at;
        at = if forward {
            body.edges[ne].end
        } else {
            body.edges[ne].start
        };
        cur = (ne, forward);
    }
    let area = crate::builder::loop_uv_area(body, lp);
    if (area > 0.0) != same_sense {
        crate::builder::reverse_loop(body, lp);
    }
    body.faces[face].shell = shell;
    if let Some(s) = shell {
        body.shells[s].faces.push(face);
    }
    Ok(Some(face))
}

/// A right-handed frame with the given `x`.
fn orthonormal(frame: Frame) -> Frame {
    let x = frame.x.normalize();
    let helper = if x.z.abs() < 0.9 { Vec3::Z } else { Vec3::Y };
    let y = helper.cross(x).normalize();
    let z = x.cross(y);
    Frame {
        origin: frame.origin,
        x,
        y,
        z,
    }
}
