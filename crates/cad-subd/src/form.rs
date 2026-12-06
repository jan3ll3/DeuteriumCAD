//! Freeform (FORM) cages: open cages, the primitives of FORM > CREATE and
//! the edits of FORM > MODIFY and SYMMETRY, as plain functions on [`Cage`].
//!
//! An open cage (edges used by one quad) is evaluated with its open edges
//! as creases ([`Cage::topology_open`]): its patches depend on its own
//! vertices only, its boundary follows the cubic B-spline of the boundary
//! vertices, and a boundary vertex with a single quad is a corner the
//! surface passes through.

use crate::acc::{control_nets, limit_positions, limit_stencil};
use crate::{Cage, SubdError, SubdResult};
use cad_brep::Body;
use cad_math::{Frame, Point3, SpatialHash3, Tolerance, Transform, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};

fn err(m: impl Into<String>) -> SubdError {
    SubdError::Edit(m.into())
}

// ---------------------------------------------------------------------
// Boundaries and evaluation
// ---------------------------------------------------------------------

/// Every directed edge of the quads.
fn directed_edges(c: &Cage) -> HashSet<(u32, u32)> {
    let mut s = HashSet::with_capacity(c.quads.len() * 4);
    for q in &c.quads {
        for k in 0..4 {
            s.insert((q[k], q[(k + 1) % 4]));
        }
    }
    s
}

/// The boundary edges (used by one quad), directed as in their quad.
pub fn boundary_edges(c: &Cage) -> Vec<[u32; 2]> {
    let set = directed_edges(c);
    let mut out: Vec<[u32; 2]> = c
        .quads
        .iter()
        .flat_map(|q| (0..4).map(move |k| (q[k], q[(k + 1) % 4])))
        .filter(|(a, b)| !set.contains(&(*b, *a)))
        .map(|(a, b)| [a, b])
        .collect();
    out.sort_unstable();
    out
}

/// Has the cage open edges?
pub fn is_open(c: &Cage) -> bool {
    !boundary_edges(c).is_empty()
}

/// The boundary loops, each in the direction of its quads' edges.
pub fn boundary_loops(c: &Cage) -> Vec<Vec<u32>> {
    let edges = boundary_edges(c);
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    for [a, b] in &edges {
        next.entry(*a).or_default().push(*b);
    }
    let mut used: HashSet<(u32, u32)> = HashSet::new();
    let mut loops = Vec::new();
    for [a, b] in &edges {
        if used.contains(&(*a, *b)) {
            continue;
        }
        let start = *a;
        let mut lp = vec![start];
        let (mut u, mut v) = (*a, *b);
        loop {
            used.insert((u, v));
            if v == start {
                break;
            }
            lp.push(v);
            let Some(n) = next
                .get(&v)
                .and_then(|ns| ns.iter().copied().find(|w| !used.contains(&(v, *w))))
            else {
                break;
            };
            u = v;
            v = n;
        }
        loops.push(lp);
    }
    loops
}

/// The limit surface as a body: a solid for a closed cage, a sheet for an
/// open one; a bicubic face per quad.
pub fn surface_body(c: &Cage, feature: u32, tol: Tolerance) -> SubdResult<Body> {
    if c.quads.is_empty() {
        return Err(err("the form has no faces"));
    }
    let topo = c.topology_open()?;
    let nets: Vec<Vec<Point3>> = control_nets(c, &topo)
        .into_iter()
        .map(|b| b.to_vec())
        .collect();
    crate::brep::nets_to_faces(&c.quads, &nets, 4, feature, tol, !is_open(c))
}

/// The limit position of every vertex (open cages too).
pub fn limit_points(c: &Cage) -> SubdResult<Vec<Point3>> {
    let topo = c.topology_open()?;
    Ok(limit_positions(c, &topo))
}

/// Checks that the cage can be evaluated (manifold, consistent; open
/// edges allowed).
pub fn check(c: &Cage) -> SubdResult<()> {
    c.topology_open().map(|_| ())
}

/// Checks that vertices, edges and faces picked by number are the cage's.
pub fn check_refs(c: &Cage, verts: &[u32], edges: &[[u32; 2]], faces: &[u32]) -> SubdResult<()> {
    let (nv, nq) = (c.positions.len(), c.quads.len());
    if let Some(v) = verts.iter().find(|v| **v as usize >= nv) {
        return Err(err(format!(
            "the form has {nv} vertices (0 to {}), not {v}",
            nv.saturating_sub(1)
        )));
    }
    if let Some(f) = faces.iter().find(|f| **f as usize >= nq) {
        return Err(err(format!(
            "the form has {nq} faces (0 to {}), not {f}",
            nq.saturating_sub(1)
        )));
    }
    if !edges.is_empty() {
        let all = directed_edges(c);
        for [a, b] in edges {
            if !all.contains(&(*a, *b)) && !all.contains(&(*b, *a)) {
                return Err(err(format!("{a}-{b} is not an edge of the form")));
            }
        }
    }
    Ok(())
}

/// Finds cage vertices by position: the lowest-numbered vertex closer than
/// `tol` to a point (a hash grid, so many lookups stay fast).
pub struct VertexLookup {
    grid: SpatialHash3<u32>,
    tol: f64,
}

impl VertexLookup {
    /// A lookup over `points`.
    pub fn new(points: &[Point3], tol: f64) -> Self {
        let tol = tol.max(1e-12);
        let mut grid = SpatialHash3::new(tol);
        for (i, p) in points.iter().enumerate() {
            grid.insert(*p, i as u32);
        }
        Self { grid, tol }
    }

    /// The lowest-numbered vertex closer than the tolerance to `p`.
    pub fn find(&self, p: Point3) -> Option<u32> {
        let mut best: Option<u32> = None;
        self.grid.query(p, self.tol, |q, v| {
            if q.distance(p) < self.tol && best.is_none_or(|b| v < b) {
                best = Some(v);
            }
        });
        best
    }
}

// ---------------------------------------------------------------------
// Building cages
// ---------------------------------------------------------------------

/// A cage from quads given by their corner points, vertices that coincide
/// (within 1e-7) joined.
pub fn weld_quads(polys: &[[Point3; 4]]) -> Cage {
    let key = |p: Point3| {
        let s = 1e7;
        (
            (p.x * s).round() as i64,
            (p.y * s).round() as i64,
            (p.z * s).round() as i64,
        )
    };
    let mut index: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut positions = Vec::new();
    let mut quads = Vec::with_capacity(polys.len());
    for poly in polys {
        let q = poly.map(|p| {
            *index.entry(key(p)).or_insert_with(|| {
                positions.push(p);
                positions.len() as u32 - 1
            })
        });
        quads.push(q);
    }
    Cage {
        positions,
        quads,
        creases: vec![],
        corners: vec![],
    }
}

/// A grid of points as quads: `rows[i][j]`, `u` along `j`, closed (wrapped)
/// in `u` and/or `v`. The quads face `du × dv`.
pub fn grid(rows: &[Vec<Point3>], wrap_u: bool, wrap_v: bool) -> Cage {
    let nv = rows.len();
    let nu = rows.first().map_or(0, |r| r.len());
    let mut positions = Vec::with_capacity(nu * nv);
    for r in rows {
        positions.extend(r.iter().copied());
    }
    let id = |i: usize, j: usize| ((i % nv) * nu + (j % nu)) as u32;
    let (cu, cv) = (
        if wrap_u { nu } else { nu.saturating_sub(1) },
        if wrap_v { nv } else { nv.saturating_sub(1) },
    );
    let mut quads = Vec::with_capacity(cu * cv);
    for i in 0..cv {
        for j in 0..cu {
            quads.push([id(i, j), id(i, j + 1), id(i + 1, j + 1), id(i + 1, j)]);
        }
    }
    Cage {
        positions,
        quads,
        creases: vec![],
        corners: vec![],
    }
}

/// How much a ring of `n` points on a circle shrinks on the limit surface
/// (the cubic B-spline of a regular polygon).
pub fn ring_shrink(n: usize) -> f64 {
    (4.0 + 2.0 * (std::f64::consts::TAU / n as f64).cos()) / 6.0
}

/// FORM > Box: a box cage `size` about `center`, `faces` along x, y, z.
pub fn box_cage(center: Point3, size: Vec3, faces: [usize; 3]) -> Cage {
    let n = faces.map(|f| f.max(1));
    let lo = center - size * 0.5;
    let mut polys: Vec<[Point3; 4]> = Vec::new();
    // Each side: its normal axis and side, and the axes u, v with u × v
    // along the outward normal.
    let sides: [(usize, bool, usize, usize); 6] = [
        (0, true, 1, 2),
        (0, false, 2, 1),
        (1, true, 2, 0),
        (1, false, 0, 2),
        (2, true, 0, 1),
        (2, false, 1, 0),
    ];
    for (axis, high, u, v) in sides {
        for i in 0..n[v] {
            for j in 0..n[u] {
                let at = |a: usize, b: usize| {
                    let mut p = [0.0; 3];
                    p[axis] = if high { size[axis] } else { 0.0 };
                    p[u] = size[u] * a as f64 / n[u] as f64;
                    p[v] = size[v] * b as f64 / n[v] as f64;
                    lo + Vec3::new(p[0], p[1], p[2])
                };
                polys.push([at(j, i), at(j + 1, i), at(j + 1, i + 1), at(j, i + 1)]);
            }
        }
    }
    weld_quads(&polys)
}

/// FORM > Plane: a flat sheet `size` (x, y) about `frame`'s origin in its
/// xy plane, facing its z.
pub fn plane_cage(frame: &Frame, size: [f64; 2], faces: [usize; 2]) -> Cage {
    let n = faces.map(|f| f.max(1));
    let rows: Vec<Vec<Point3>> = (0..=n[1])
        .map(|i| {
            (0..=n[0])
                .map(|j| {
                    let x = size[0] * (j as f64 / n[0] as f64 - 0.5);
                    let y = size[1] * (i as f64 / n[1] as f64 - 0.5);
                    frame.origin + frame.x * x + frame.y * y
                })
                .collect()
        })
        .collect();
    grid(&rows, false, false)
}

/// FORM > Cylinder: `radius` (of the surface), `height` along `frame`'s z
/// from its origin, `faces` around and along; ends open unless `capped`.
pub fn cylinder_cage(
    frame: &Frame,
    radius: f64,
    height: f64,
    faces: [usize; 2],
    capped: bool,
) -> Cage {
    let around = faces[0].max(4) & !1;
    let along = faces[1].max(1);
    let r = radius / ring_shrink(around);
    let rows: Vec<Vec<Point3>> = (0..=along)
        .map(|i| {
            let z = height * i as f64 / along as f64;
            (0..around)
                .map(|j| {
                    let a = std::f64::consts::TAU * j as f64 / around as f64;
                    frame.origin + (frame.x * a.cos() + frame.y * a.sin()) * r + frame.z * z
                })
                .collect()
        })
        .collect();
    let mut c = grid(&rows, true, false);
    if capped {
        for (row, top) in [(0usize, false), (along, true)] {
            let ring: Vec<u32> = (0..around).map(|j| (row * around + j) as u32).collect();
            let center = c.positions.len() as u32;
            c.positions
                .push(frame.origin + frame.z * (height * row as f64 / along as f64));
            for k in 0..around / 2 {
                let (a, b, d) = (ring[2 * k], ring[2 * k + 1], ring[(2 * k + 2) % around]);
                c.quads.push(if top {
                    [center, a, b, d]
                } else {
                    [center, d, b, a]
                });
            }
        }
    }
    c
}

/// FORM > Sphere: `radius`, `faces` around (even) and from pole to pole;
/// the poles are star points.
pub fn sphere_cage(frame: &Frame, radius: f64, faces: [usize; 2]) -> SubdResult<Cage> {
    let around = faces[0].max(4) & !1;
    let lat = faces[1].max(2);
    // Rings between the poles, then the two poles.
    let mut rows: Vec<Vec<Point3>> = Vec::new();
    for i in 1..lat {
        let phi = std::f64::consts::PI * i as f64 / lat as f64;
        let (s, z) = (phi.sin(), -phi.cos());
        rows.push(
            (0..around)
                .map(|j| {
                    let a = std::f64::consts::TAU * j as f64 / around as f64;
                    frame.origin + (frame.x * a.cos() + frame.y * a.sin()) * s + frame.z * z
                })
                .collect(),
        );
    }
    let mut c = grid(&rows, true, false);
    let last = (rows.len() - 1) * around;
    for (south, ring0) in [(true, 0usize), (false, last)] {
        let pole = c.positions.len() as u32;
        c.positions
            .push(frame.origin + frame.z * if south { -1.0 } else { 1.0 });
        for k in 0..around / 2 {
            let r = |j: usize| (ring0 + j % around) as u32;
            let (a, b, d) = (r(2 * k), r(2 * k + 1), r(2 * k + 2));
            c.quads.push(if south {
                [pole, d, b, a]
            } else {
                [pole, a, b, d]
            });
        }
    }
    fit_radius(&mut c, frame.origin, radius)?;
    Ok(c)
}

/// FORM > Quadball: a cube of `faces` per side projected onto the sphere.
pub fn quadball_cage(center: Point3, radius: f64, faces: usize) -> SubdResult<Cage> {
    let n = faces.max(1);
    let mut c = box_cage(Point3::ZERO, Vec3::splat(2.0), [n, n, n]);
    for p in &mut c.positions {
        *p = p.normalize();
    }
    fit_radius(&mut c, Point3::ZERO, radius)?;
    for p in &mut c.positions {
        *p += center;
    }
    Ok(c)
}

/// Scales the cage about `center` so its limit surface's mean distance
/// from it is `radius`.
fn fit_radius(c: &mut Cage, center: Point3, radius: f64) -> SubdResult<()> {
    let lim = limit_points(c)?;
    let mean = lim.iter().map(|p| p.distance(center)).sum::<f64>() / lim.len() as f64;
    if mean > 1e-12 {
        let k = radius / mean;
        for p in &mut c.positions {
            *p = center + (*p - center) * k;
        }
    }
    Ok(())
}

/// FORM > Torus: `major` and `minor` radii (of the surface), `faces` around
/// the axis and around the tube.
pub fn torus_cage(frame: &Frame, major: f64, minor: f64, faces: [usize; 2]) -> Cage {
    let (nu, nv) = (faces[0].max(3), faces[1].max(3));
    let (rr, r) = (major / ring_shrink(nu), minor / ring_shrink(nv));
    // Rows along the tube's circle (v), columns around the axis (u); the
    // quads face outward: u × v points out of the tube.
    let rows: Vec<Vec<Point3>> = (0..nv)
        .map(|i| {
            let b = std::f64::consts::TAU * i as f64 / nv as f64;
            (0..nu)
                .map(|j| {
                    let a = std::f64::consts::TAU * j as f64 / nu as f64;
                    let dir = frame.x * a.cos() + frame.y * a.sin();
                    frame.origin + dir * (rr + r * b.cos()) + frame.z * (r * b.sin())
                })
                .collect()
        })
        .collect();
    grid(&rows, true, true)
}

// ---------------------------------------------------------------------
// Edits
// ---------------------------------------------------------------------

/// Moves vertices by a transform.
pub fn transform_vertices(c: &mut Cage, verts: &[u32], t: &Transform) {
    for &v in verts {
        if let Some(p) = c.positions.get_mut(v as usize) {
            *p = t.point(*p);
        }
    }
}

/// The vertices of faces and edges, and vertices, without repeats.
pub fn vertices_of(c: &Cage, verts: &[u32], edges: &[[u32; 2]], faces: &[u32]) -> Vec<u32> {
    let mut s: BTreeSet<u32> = verts.iter().copied().collect();
    for e in edges {
        s.extend(e.iter().copied());
    }
    for f in faces {
        if let Some(q) = c.quads.get(*f as usize) {
            s.extend(q.iter().copied());
        }
    }
    s.into_iter().collect()
}

/// The quad with the directed edge `a → b` and that edge's index.
fn quad_with(c: &Cage, a: u32, b: u32) -> Option<(usize, usize)> {
    c.quads.iter().enumerate().find_map(|(q, quad)| {
        (0..4)
            .find(|&k| quad[k] == a && quad[(k + 1) % 4] == b)
            .map(|k| (q, k))
    })
}

/// Frames along a polyline: each square to it (its `z` along the
/// tangent) and carried along it without twisting (rotation minimising,
/// by double reflection). On a closed polyline the turn left over after
/// going round is spread evenly, so the last frame leads into the first.
pub fn transport_frames(points: &[Point3], closed: bool) -> Vec<Frame> {
    let n = points.len();
    if n == 0 {
        return vec![];
    }
    // Tangents: central differences; at the ends of an open polyline the
    // one-sided second-order difference (exact on circles and parabolas of
    // evenly spaced points).
    let tangents: Vec<Vec3> = (0..n)
        .map(|i| {
            let d = if closed {
                points[(i + 1) % n] - points[(i + n - 1) % n]
            } else if n >= 3 && i == 0 {
                points[1] * 4.0 - points[0] * 3.0 - points[2]
            } else if n >= 3 && i + 1 == n {
                points[n - 1] * 3.0 - points[n - 2] * 4.0 + points[n - 3]
            } else {
                points[(i + 1).min(n - 1)] - points[i.saturating_sub(1)]
            };
            d.try_normalize().unwrap_or(Vec3::Z)
        })
        .collect();
    // Double reflection (Wang, Jüttler, Zheng and Liu 2008).
    let carry = |r: Vec3, t0: Vec3, p0: Point3, p1: Point3, t1: Vec3| -> Vec3 {
        let v1 = p1 - p0;
        let c1 = v1.length_squared();
        let (rl, tl) = if c1 > 1e-24 {
            (
                r - v1 * (2.0 / c1 * v1.dot(r)),
                t0 - v1 * (2.0 / c1 * v1.dot(t0)),
            )
        } else {
            (r, t0)
        };
        let v2 = t1 - tl;
        let c2 = v2.length_squared();
        if c2 > 1e-24 {
            rl - v2 * (2.0 / c2 * v2.dot(rl))
        } else {
            rl
        }
    };
    let first = Frame::from_normal(points[0], tangents[0]);
    let mut out = vec![first];
    let mut r = first.x;
    for i in 0..n - 1 {
        r = carry(r, tangents[i], points[i], points[i + 1], tangents[i + 1]);
        let f = Frame::from_normal_x(points[i + 1], tangents[i + 1], r);
        r = f.x;
        out.push(f);
    }
    if closed && n > 2 {
        let back = carry(r, tangents[n - 1], points[n - 1], points[0], tangents[0]);
        let t0 = tangents[0];
        let angle = first.x.cross(back).dot(t0).atan2(first.x.dot(back));
        for (i, f) in out.iter_mut().enumerate() {
            let a = -angle * i as f64 / n as f64;
            let (s, c) = a.sin_cos();
            let x = f.x * c + f.y * s;
            *f = Frame::from_normal_x(f.origin, f.z, x);
        }
    }
    out
}

/// FORM > Pipe: a ring of `around` (even, at least four) vertices square
/// to the polyline at each of its points, carried along it without
/// twisting, sized so the surface has `radius`.
pub fn pipe_cage(points: &[Point3], closed: bool, radius: f64, around: usize) -> Cage {
    let k = around.max(4) & !1;
    let rr = radius / ring_shrink(k);
    let rows: Vec<Vec<Point3>> = transport_frames(points, closed)
        .iter()
        .map(|f| {
            (0..k)
                .map(|j| {
                    let a = std::f64::consts::TAU * j as f64 / k as f64;
                    f.origin + (f.x * a.cos() + f.y * a.sin()) * rr
                })
                .collect()
        })
        .collect();
    grid(&rows, true, closed)
}

/// FORM > Sweep: the profile points carried along the path, turning with
/// it (kept where they are relative to the path's frame at its start).
pub fn sweep_cage(
    profile: &[Point3],
    profile_closed: bool,
    path: &[Point3],
    path_closed: bool,
) -> Cage {
    let frames = transport_frames(path, path_closed);
    let Some(f0) = frames.first() else {
        return Cage::default();
    };
    let local: Vec<Vec3> = profile
        .iter()
        .map(|p| {
            let d = *p - f0.origin;
            Vec3::new(d.dot(f0.x), d.dot(f0.y), d.dot(f0.z))
        })
        .collect();
    let rows: Vec<Vec<Point3>> = frames
        .iter()
        .map(|f| {
            local
                .iter()
                .map(|l| f.origin + f.x * l.x + f.y * l.y + f.z * l.z)
                .collect()
        })
        .collect();
    grid(&rows, profile_closed, path_closed)
}

/// FORM > Revolve: the profile points turned about the axis (`origin`,
/// unit `axis`) by `angle` (radians; a full turn closes around) in `faces`
/// steps. A profile end on the axis becomes a pole (a star point, as the
/// sphere's) when the turn is full; a profile that touches the axis
/// anywhere else, or a partial turn that touches it, is refused.
pub fn revolve_cage(
    profile: &[Point3],
    profile_closed: bool,
    origin: Point3,
    axis: Vec3,
    angle: f64,
    faces: usize,
    tol: f64,
) -> SubdResult<Cage> {
    let full = (angle.abs() - std::f64::consts::TAU).abs() < 1e-9;
    let on_axis = |p: &Point3| {
        let d = *p - origin;
        (d - axis * d.dot(axis)).length() <= tol
    };
    let n = profile.len();
    if n < 2 {
        return Err(err("the profile needs two points or more"));
    }
    let start_pole = !profile_closed && on_axis(&profile[0]);
    let end_pole = !profile_closed && on_axis(&profile[n - 1]);
    let inner = if profile_closed {
        0..n
    } else {
        usize::from(start_pole)..n - usize::from(end_pole)
    };
    if profile[inner.clone()].iter().any(on_axis) {
        return Err(err(
            "the profile touches the axis between its ends: move it off the axis",
        ));
    }
    if (start_pole || end_pole) && !full {
        return Err(err(
            "a partial revolve cannot touch its axis: turn it all the way or move it off",
        ));
    }
    if inner.len() < 2 && !(start_pole || end_pole) {
        return Err(err("the profile lies on the axis"));
    }
    // Poles take a star of quads, two steps each: an even number of steps.
    let m = if start_pole || end_pole {
        (faces.max(4) + 1) & !1
    } else {
        faces.max(1)
    };
    let steps = if full { m } else { m + 1 };
    let pts = &profile[inner];
    let rows: Vec<Vec<Point3>> = (0..steps)
        .map(|i| {
            let t = Transform::rotation_about(origin, axis, angle * i as f64 / m as f64);
            pts.iter().map(|p| t.point(*p)).collect()
        })
        .collect();
    let mut c = grid(&rows, profile_closed, full);
    let nu = pts.len();
    let ring = |i: usize, j: usize| -> u32 { ((i % m) * nu + j) as u32 };
    for (pole_at, j, first) in [(start_pole, 0usize, true), (end_pole, nu - 1, false)] {
        if !pole_at {
            continue;
        }
        let p = if first { profile[0] } else { profile[n - 1] };
        let pole = c.positions.len() as u32;
        c.positions.push(p);
        for k in 0..m / 2 {
            let (a, b, d) = (ring(2 * k, j), ring(2 * k + 1, j), ring(2 * k + 2, j));
            // Against the grid's own direction along the ring.
            c.quads.push(if first {
                [pole, a, b, d]
            } else {
                [pole, d, b, a]
            });
        }
    }
    if !is_open(&c) {
        orient_outward(&mut c);
    }
    Ok(c)
}

/// Turns every quad of a closed cage over when the cage encloses a
/// negative volume (its faces looked inward).
pub fn orient_outward(c: &mut Cage) {
    let p = &c.positions;
    let vol: f64 = c
        .quads
        .iter()
        .map(|q| {
            let [a, b, cc, d] = q.map(|v| p[v as usize]);
            a.dot(b.cross(cc)) + a.dot(cc.cross(d))
        })
        .sum();
    if vol < 0.0 {
        for q in &mut c.quads {
            q.reverse();
        }
    }
}

/// FORM > Insert Edge: an edge loop through the ring of quads across the
/// edge `a`–`b`, at `t` from `a`'s side (0 < t < 1). Creases crossed are
/// split and stay creases.
pub fn insert_edge_loop(c: &mut Cage, a: u32, b: u32, t: f64) -> SubdResult<()> {
    let t = t.clamp(0.01, 0.99);
    let start = quad_with(c, a, b)
        .map(|(q, k)| (q, k, true))
        .or_else(|| quad_with(c, b, a).map(|(q, k)| (q, k, false)))
        .ok_or_else(|| err(format!("{a}-{b} is not an edge of the form")))?;
    // Walk the ring both ways: (quad, crossed edge, whether its start is
    // on a's side).
    let mut ring: Vec<(usize, usize, bool)> = vec![start];
    let mut seen: HashSet<usize> = HashSet::from([start.0]);
    let step = |c: &Cage, q: usize, k: usize, a_first: bool| -> Option<(usize, usize, bool)> {
        // The opposite edge, from q[k+2] to q[k+3]; a's side is the vertex
        // next to the crossed edge's a-side vertex.
        let quad = c.quads[q];
        let (u, w) = (quad[(k + 2) % 4], quad[(k + 3) % 4]);
        let a_side = if a_first { w } else { u };
        let (nq, nk) = quad_with(c, w, u)?;
        Some((nq, nk, c.quads[nq][nk] == a_side))
    };
    let mut cur = start;
    while let Some(n) = step(c, cur.0, cur.1, cur.2) {
        if !seen.insert(n.0) {
            break;
        }
        ring.push(n);
        cur = n;
    }
    // The other way: across the starting edge itself.
    let quad = c.quads[start.0];
    let (s0, s1) = (quad[start.1], quad[(start.1 + 1) % 4]);
    if let Some((bq, bk)) = quad_with(c, s1, s0)
        && !seen.contains(&bq)
    {
        // In the quad across, the shared edge is the one entered; walk on
        // away from the start.
        let a_side = if start.2 { s0 } else { s1 };
        let entered = (bq, bk, c.quads[bq][bk] == a_side);
        seen.insert(bq);
        ring.push(entered);
        let mut cur = entered;
        while let Some(n) = step(c, cur.0, cur.1, cur.2) {
            if !seen.insert(n.0) {
                break;
            }
            ring.push(n);
            cur = n;
        }
    }
    let creases: HashSet<(u32, u32)> = c
        .creases
        .iter()
        .map(|[x, y]| ((*x).min(*y), (*x).max(*y)))
        .collect();
    let mut split: HashMap<(u32, u32), u32> = HashMap::new();
    let mut new_creases: Vec<[u32; 2]> = Vec::new();
    let mut point = |c: &mut Cage, aside: u32, bside: u32| -> u32 {
        let key = (aside.min(bside), aside.max(bside));
        if let Some(v) = split.get(&key) {
            return *v;
        }
        let p = c.positions[aside as usize].lerp(c.positions[bside as usize], t);
        let v = c.positions.len() as u32;
        c.positions.push(p);
        split.insert(key, v);
        if creases.contains(&key) {
            new_creases.push([aside, v]);
            new_creases.push([v, bside]);
        }
        v
    };
    let mut replaced: Vec<(usize, [[u32; 4]; 2])> = Vec::new();
    for &(q, k, a_first) in &ring {
        let quad = c.quads[q];
        let (q0, q1, q2, q3) = (
            quad[k],
            quad[(k + 1) % 4],
            quad[(k + 2) % 4],
            quad[(k + 3) % 4],
        );
        // The crossed edge q0-q1 and the opposite q3-q2, each split at t
        // from a's side.
        let (se, so) = if a_first {
            (point(c, q0, q1), point(c, q3, q2))
        } else {
            (point(c, q1, q0), point(c, q2, q3))
        };
        replaced.push((q, [[q0, se, so, q3], [se, q1, q2, so]]));
    }
    for (q, [first, second]) in replaced {
        c.quads[q] = first;
        c.quads.push(second);
    }
    c.creases
        .retain(|[x, y]| !split.contains_key(&((*x).min(*y), (*x).max(*y))));
    c.creases.extend(new_creases);
    Ok(())
}

/// FORM > Insert Edge: a new edge loop beside the edge `a`–`b`, parallel to
/// it, at `t` across the faces on the side of the quad it bounds
/// (`other_side`: the quad across it).
pub fn insert_edge_beside(
    c: &mut Cage,
    a: u32,
    b: u32,
    t: f64,
    other_side: bool,
) -> SubdResult<()> {
    let (fa, fb) = if other_side { (b, a) } else { (a, b) };
    let (q, k) = match quad_with(c, fa, fb) {
        Some(x) => x,
        None if other_side && quad_with(c, fb, fa).is_some() => {
            return Err(err(format!(
                "{a}-{b} is an open edge: there are no faces on its other side"
            )));
        }
        None => quad_with(c, fb, fa)
            .ok_or_else(|| err(format!("{a}-{b} is not an edge of the form")))?,
    };
    let quad = c.quads[q];
    // The edge from the picked edge's start across the quad: the loop
    // crosses it (and the ring of faces it leads through).
    let (s, across) = (quad[k], quad[(k + 3) % 4]);
    insert_edge_loop(c, s, across, t)
}

/// FORM > Subdivide: every quad split into four at its edge midpoints and
/// centre (`faces` empty), or edge loops through the given quads.
pub fn subdivide(c: &mut Cage, faces: &[u32]) -> SubdResult<()> {
    if !faces.is_empty() {
        // Loops through each face both ways (a loop already through it
        // splits it once).
        let mut corners: Vec<[u32; 4]> = faces
            .iter()
            .filter_map(|f| c.quads.get(*f as usize).copied())
            .collect();
        corners.dedup();
        for q in corners {
            for k in [0usize, 1] {
                let (a, b) = (q[k], q[k + 1]);
                if quad_with(c, a, b).is_some() || quad_with(c, b, a).is_some() {
                    insert_edge_loop(c, a, b, 0.5)?;
                }
            }
        }
        return Ok(());
    }
    let creases: HashSet<(u32, u32)> = c
        .creases
        .iter()
        .map(|[x, y]| ((*x).min(*y), (*x).max(*y)))
        .collect();
    let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
    let mut quads = Vec::with_capacity(c.quads.len() * 4);
    let mut new_creases = Vec::new();
    let old = c.quads.clone();
    for q in &old {
        let mut m = [0u32; 4];
        for k in 0..4 {
            let (a, b) = (q[k], q[(k + 1) % 4]);
            let key = (a.min(b), a.max(b));
            m[k] = *mid.entry(key).or_insert_with(|| {
                let v = c.positions.len() as u32;
                c.positions
                    .push(c.positions[a as usize].lerp(c.positions[b as usize], 0.5));
                if creases.contains(&key) {
                    new_creases.push([a, v]);
                    new_creases.push([v, b]);
                }
                v
            });
        }
        let center = c.positions.len() as u32;
        let p = q
            .iter()
            .fold(Point3::ZERO, |s, v| s + c.positions[*v as usize])
            / 4.0;
        c.positions.push(p);
        for k in 0..4 {
            quads.push([q[k], m[k], center, m[(k + 3) % 4]]);
        }
    }
    c.quads = quads;
    c.creases = new_creases;
    Ok(())
}

/// FORM > Crease / UnCrease.
pub fn set_creases(c: &mut Cage, edges: &[[u32; 2]], on: bool) -> SubdResult<()> {
    let all = directed_edges(c);
    for [a, b] in edges {
        if !all.contains(&(*a, *b)) && !all.contains(&(*b, *a)) {
            return Err(err(format!("{a}-{b} is not an edge of the form")));
        }
    }
    let key = |e: &[u32; 2]| (e[0].min(e[1]), e[0].max(e[1]));
    let sel: HashSet<(u32, u32)> = edges.iter().map(key).collect();
    c.creases.retain(|e| !sel.contains(&key(e)));
    if on {
        c.creases.extend(sel.iter().map(|(a, b)| [*a, *b]));
        c.creases.sort_unstable();
    }
    Ok(())
}

/// Drops vertices no quad uses and renumbers; returns the old → new map.
pub fn compact(c: &mut Cage) -> Vec<Option<u32>> {
    let mut used = vec![false; c.positions.len()];
    for q in &c.quads {
        for v in q {
            used[*v as usize] = true;
        }
    }
    let mut map = vec![None; c.positions.len()];
    let mut positions = Vec::new();
    for (i, u) in used.iter().enumerate() {
        if *u {
            map[i] = Some(positions.len() as u32);
            positions.push(c.positions[i]);
        }
    }
    let m = |v: u32| map[v as usize].expect("used");
    for q in &mut c.quads {
        *q = q.map(m);
    }
    c.creases = c
        .creases
        .iter()
        .filter_map(|[a, b]| Some([map[*a as usize]?, map[*b as usize]?]))
        .collect();
    c.corners = c.corners.iter().filter_map(|v| map[*v as usize]).collect();
    c.positions = positions;
    map
}

/// FORM > Delete: the faces, the faces of the edges and the faces of the
/// vertices removed.
pub fn delete(c: &mut Cage, verts: &[u32], edges: &[[u32; 2]], faces: &[u32]) -> SubdResult<()> {
    let vs: HashSet<u32> = verts.iter().copied().collect();
    let es: HashSet<(u32, u32)> = edges
        .iter()
        .map(|[a, b]| ((*a).min(*b), (*a).max(*b)))
        .collect();
    let fs: HashSet<u32> = faces.iter().copied().collect();
    let keep: Vec<[u32; 4]> = c
        .quads
        .iter()
        .enumerate()
        .filter(|(i, q)| {
            !fs.contains(&(*i as u32))
                && !q.iter().any(|v| vs.contains(v))
                && !(0..4).any(|k| {
                    let (a, b) = (q[k], q[(k + 1) % 4]);
                    es.contains(&(a.min(b), a.max(b)))
                })
        })
        .map(|(_, q)| *q)
        .collect();
    if keep.is_empty() {
        return Err(err("that would delete the whole form"));
    }
    c.quads = keep;
    compact(c);
    Ok(())
}

/// FORM > Fill Hole: the boundary loop through `vertex` closed with quads
/// around a new centre vertex (a loop of odd length gets an edge loop
/// first).
pub fn fill_hole(c: &mut Cage, vertex: u32) -> SubdResult<()> {
    let find = |c: &Cage| boundary_loops(c).into_iter().find(|l| l.contains(&vertex));
    let mut lp = find(c).ok_or_else(|| err("pick a vertex on an open edge"))?;
    if lp.len() % 2 == 1 {
        // An edge loop across one boundary edge adds a vertex to the hole.
        insert_edge_loop(c, lp[0], lp[1], 0.5)?;
        lp = find(c).ok_or_else(|| err("the hole is gone"))?;
        if lp.len() % 2 == 1 {
            return Err(err("the hole has an odd number of edges"));
        }
    }
    let n = lp.len();
    let center = c.positions.len() as u32;
    let p = lp
        .iter()
        .fold(Point3::ZERO, |s, v| s + c.positions[*v as usize])
        / n as f64;
    c.positions.push(p);
    for k in 0..n / 2 {
        let (a, b, d) = (lp[2 * k], lp[2 * k + 1], lp[(2 * k + 2) % n]);
        c.quads.push([center, d, b, a]);
    }
    Ok(())
}

/// FORM > Erase And Fill: `faces` (or the faces around the first of
/// `verts`, a vertex inside the form) removed and the hole they leave
/// filled (Fill Hole's star).
pub fn erase_and_fill(c: &mut Cage, verts: &[u32], faces: &[u32]) -> SubdResult<()> {
    let open: HashSet<u32> = boundary_edges(c).into_iter().flatten().collect();
    let mut region: BTreeSet<u32> = faces
        .iter()
        .copied()
        .filter(|f| (*f as usize) < c.quads.len())
        .collect();
    if let Some(&v) = verts.first() {
        if open.contains(&v) {
            return Err(err(
                "pick a vertex inside the form, not on an open edge (Fill Hole closes openings)",
            ));
        }
        region.extend((0..c.quads.len() as u32).filter(|q| c.quads[*q as usize].contains(&v)));
    }
    if region.is_empty() {
        return Err(err("select a vertex or faces to erase"));
    }
    let kept: HashSet<u32> = c
        .quads
        .iter()
        .enumerate()
        .filter(|(i, _)| !region.contains(&(*i as u32)))
        .flat_map(|(_, q)| q.iter().copied())
        .collect();
    // A vertex of the hole that is not on an opening the form already had.
    let rim: BTreeSet<u32> = region
        .iter()
        .flat_map(|q| c.quads[*q as usize])
        .filter(|v| kept.contains(v))
        .collect();
    let anchor = rim
        .iter()
        .copied()
        .find(|v| !open.contains(v))
        .or_else(|| rim.first().copied())
        .ok_or_else(|| err("that would erase the whole form"))?;
    let region_quads: Vec<[u32; 4]> = c
        .quads
        .iter()
        .enumerate()
        .filter(|(i, _)| !region.contains(&(*i as u32)))
        .map(|(_, q)| *q)
        .collect();
    c.quads = region_quads;
    let map = compact(c);
    let a = map[anchor as usize].ok_or_else(|| err("the hole is gone"))?;
    fill_hole(c, a)
}

/// FORM > Weld Vertices: each pair joined at its middle (quads that
/// collapse are removed).
pub fn weld(c: &mut Cage, pairs: &[[u32; 2]]) -> SubdResult<()> {
    weld_to(c, pairs, false)
}

/// FORM > Weld Vertices: each pair joined at its middle, or at the second
/// vertex (`to_second`); quads that collapse are removed.
pub fn weld_to(c: &mut Cage, pairs: &[[u32; 2]], to_second: bool) -> SubdResult<()> {
    let mut parent: Vec<u32> = (0..c.positions.len() as u32).collect();
    fn root(p: &mut [u32], v: u32) -> u32 {
        let mut r = v;
        while p[r as usize] != r {
            r = p[r as usize];
        }
        p[v as usize] = r;
        r
    }
    for [a, b] in pairs {
        if *a as usize >= c.positions.len() || *b as usize >= c.positions.len() {
            return Err(err(format!("no vertex {a} or {b}")));
        }
        let (ra, rb) = (root(&mut parent, *a), root(&mut parent, *b));
        if ra != rb {
            let to = if to_second {
                c.positions[rb as usize]
            } else {
                c.positions[ra as usize].lerp(c.positions[rb as usize], 0.5)
            };
            c.positions[ra as usize] = to;
            parent[rb as usize] = ra;
        }
    }
    let r: Vec<u32> = (0..parent.len() as u32)
        .map(|v| root(&mut parent, v))
        .collect();
    c.quads = c
        .quads
        .iter()
        .map(|q| q.map(|v| r[v as usize]))
        .filter(|q| {
            let s: HashSet<u32> = q.iter().copied().collect();
            s.len() == 4
        })
        .collect();
    c.creases = c
        .creases
        .iter()
        .map(|[a, b]| [r[*a as usize], r[*b as usize]])
        .filter(|[a, b]| a != b)
        .collect();
    c.corners = c.corners.iter().map(|v| r[*v as usize]).collect();
    c.corners.sort_unstable();
    c.corners.dedup();
    compact(c);
    Ok(())
}

/// Weld Vertices by distance: boundary vertices closer than `tol` joined.
pub fn weld_within(c: &mut Cage, tol: f64) -> SubdResult<usize> {
    let bnd: Vec<u32> = {
        let s: BTreeSet<u32> = boundary_edges(c).into_iter().flatten().collect();
        s.into_iter().collect()
    };
    let mut pairs = Vec::new();
    for (i, a) in bnd.iter().enumerate() {
        for b in &bnd[i + 1..] {
            if c.positions[*a as usize].distance(c.positions[*b as usize]) < tol {
                pairs.push([*a, *b]);
            }
        }
    }
    let n = pairs.len();
    weld(c, &pairs)?;
    Ok(n)
}

/// FORM > UnWeld Edges: the quads on either side of the edges separated
/// (the vertices along them are split where two of the edges meet).
pub fn unweld(c: &mut Cage, edges: &[[u32; 2]]) -> SubdResult<()> {
    let cut: HashSet<(u32, u32)> = edges
        .iter()
        .map(|[a, b]| ((*a).min(*b), (*a).max(*b)))
        .collect();
    let is_cut = |a: u32, b: u32| cut.contains(&(a.min(b), a.max(b)));
    // For each vertex on the cut: group its corners into fans that do not
    // cross a cut edge; every fan after the first gets a vertex of its own.
    let on_cut: BTreeSet<u32> = cut.iter().flat_map(|(a, b)| [*a, *b]).collect();
    for v in on_cut {
        let corners: Vec<(usize, usize)> = c
            .quads
            .iter()
            .enumerate()
            .flat_map(|(q, quad)| (0..4).filter(move |&k| quad[k] == v).map(move |k| (q, k)))
            .collect();
        // Union corners sharing a non-cut edge out of v.
        let mut group: Vec<usize> = (0..corners.len()).collect();
        let find = |g: &mut Vec<usize>, mut i: usize| {
            while g[i] != i {
                i = g[i];
            }
            i
        };
        for i in 0..corners.len() {
            for j in i + 1..corners.len() {
                let (qi, ki) = corners[i];
                let (qj, kj) = corners[j];
                let ni = [c.quads[qi][(ki + 1) % 4], c.quads[qi][(ki + 3) % 4]];
                let nj = [c.quads[qj][(kj + 1) % 4], c.quads[qj][(kj + 3) % 4]];
                if ni.iter().any(|x| nj.contains(x) && !is_cut(v, *x)) {
                    let (a, b) = (find(&mut group, i), find(&mut group, j));
                    group[b] = a;
                }
            }
        }
        let mut roots: Vec<usize> = (0..corners.len()).map(|i| find(&mut group, i)).collect();
        let first = roots[0];
        let mut fresh: HashMap<usize, u32> = HashMap::new();
        for (i, &(q, k)) in corners.iter().enumerate() {
            let r = roots[i];
            if r == first {
                continue;
            }
            let nv = *fresh.entry(r).or_insert_with(|| {
                c.positions.push(c.positions[v as usize]);
                c.positions.len() as u32 - 1
            });
            c.quads[q][k] = nv;
        }
        roots.clear();
    }
    c.creases.retain(|[a, b]| !is_cut(*a, *b));
    Ok(())
}

/// FORM > Bridge: faces joining the boundary loops through `a` and `b`
/// (of equal length), `segments` faces across.
pub fn bridge(c: &mut Cage, a: u32, b: u32, segments: usize) -> SubdResult<()> {
    let loops = boundary_loops(c);
    let la = loops
        .iter()
        .find(|l| l.contains(&a))
        .ok_or_else(|| err("the first pick is not on an open edge"))?
        .clone();
    let lb = loops
        .iter()
        .find(|l| l.contains(&b))
        .ok_or_else(|| err("the second pick is not on an open edge"))?
        .clone();
    if la == lb {
        return Err(err("pick two different openings"));
    }
    if la.len() != lb.len() {
        return Err(err(format!(
            "the openings have {} and {} edges: they must match",
            la.len(),
            lb.len()
        )));
    }
    let n = la.len();
    // The second loop runs the other way, starting at `b` against `a`.
    let ia = la.iter().position(|v| *v == a).expect("on loop");
    let ib = lb.iter().position(|v| *v == b).expect("on loop");
    let ra: Vec<u32> = (0..n).map(|k| la[(ia + k) % n]).collect();
    let rb: Vec<u32> = (0..n).map(|k| lb[(ib + n - k) % n]).collect();
    let segs = segments.max(1);
    // Rings between them.
    let mut rings: Vec<Vec<u32>> = vec![ra.clone()];
    for s in 1..segs {
        let t = s as f64 / segs as f64;
        let ring: Vec<u32> = (0..n)
            .map(|k| {
                let p = c.positions[ra[k] as usize].lerp(c.positions[rb[k] as usize], t);
                c.positions.push(p);
                c.positions.len() as u32 - 1
            })
            .collect();
        rings.push(ring);
    }
    rings.push(rb);
    for s in 0..segs {
        let (r0, r1) = (&rings[s], &rings[s + 1]);
        for k in 0..n {
            let k1 = (k + 1) % n;
            // Against the first loop's direction (its quads use r0[k] →
            // r0[k1]).
            c.quads.push([r0[k1], r0[k], r1[k], r1[k1]]);
        }
    }
    check(c)
}

/// FORM > Slide Edge: the edges' vertices moved along the edges across
/// them by `amount` (a fraction of those edges; negative: the other way).
pub fn slide_edges(c: &mut Cage, edges: &[[u32; 2]], amount: f64) -> SubdResult<()> {
    let mut moves: HashMap<u32, Vec3> = HashMap::new();
    for [a, b] in edges {
        let (q, k, fwd) = quad_with(c, *a, *b)
            .map(|(q, k)| (q, k, true))
            .or_else(|| quad_with(c, *b, *a).map(|(q, k)| (q, k, false)))
            .ok_or_else(|| err(format!("{a}-{b} is not an edge of the form")))?;
        let quad = c.quads[q];
        // The edge q[k] → q[k+1]; across it: q[k] → q[k+3], q[k+1] → q[k+2].
        let (s, e) = (quad[k], quad[(k + 1) % 4]);
        let (ts, te) = (quad[(k + 3) % 4], quad[(k + 2) % 4]);
        let sign = if fwd { 1.0 } else { -1.0 } * amount.signum();
        let f = amount.abs().min(0.95);
        let (s_to, e_to) = if sign > 0.0 {
            (ts, te)
        } else {
            // The quad on the other side.
            match quad_with(c, e, s) {
                Some((oq, ok)) => {
                    let o = c.quads[oq];
                    (o[(ok + 2) % 4], o[(ok + 3) % 4])
                }
                None => return Err(err("there is nothing on that side to slide onto")),
            }
        };
        for (v, to) in [(s, s_to), (e, e_to)] {
            let d = (c.positions[to as usize] - c.positions[v as usize]) * f;
            moves.entry(v).or_insert(d);
        }
    }
    for (v, d) in moves {
        c.positions[v as usize] += d;
    }
    Ok(())
}

/// FORM > Bevel Edge: an edge loop on each side of the edges, at
/// `position` (fraction of the faces next to them), which tightens the
/// surface along them.
pub fn bevel_edges(c: &mut Cage, edges: &[[u32; 2]], position: f64) -> SubdResult<()> {
    let p = position.clamp(0.05, 0.45);
    for [a, b] in edges {
        // The quads on either side, and the edges across them at a.
        let sides: Vec<(u32, u32)> = [quad_with(c, *a, *b), quad_with(c, *b, *a)]
            .into_iter()
            .flatten()
            .map(|(q, k)| {
                let quad = c.quads[q];
                let start = quad[k];
                if start == *a {
                    (quad[k], quad[(k + 3) % 4])
                } else {
                    (quad[(k + 1) % 4], quad[(k + 2) % 4])
                }
            })
            .collect();
        if sides.is_empty() {
            return Err(err(format!("{a}-{b} is not an edge of the form")));
        }
        for (from, to) in sides {
            insert_edge_loop(c, from, to, p)?;
        }
    }
    Ok(())
}

/// The plane through points (best fit): its frame.
pub fn best_plane(points: &[Point3]) -> Option<Frame> {
    if points.len() < 3 {
        return None;
    }
    let c = points.iter().fold(Vec3::ZERO, |a, p| a + *p) / points.len() as f64;
    let mut m = [[0.0f64; 3]; 3];
    for p in points {
        let d = *p - c;
        let d = [d.x, d.y, d.z];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += d[i] * d[j];
            }
        }
    }
    // Smallest eigenvector by inverse iteration on (M + εI).
    let mut v = Vec3::new(0.577, 0.577, 0.577);
    let eps = 1e-9 * (m[0][0] + m[1][1] + m[2][2]).max(1e-12);
    let a = cad_math::DMat3::from_cols(
        Vec3::new(m[0][0] + eps, m[1][0], m[2][0]),
        Vec3::new(m[0][1], m[1][1] + eps, m[2][1]),
        Vec3::new(m[0][2], m[1][2], m[2][2] + eps),
    );
    let inv = a.inverse();
    if !inv.is_finite() {
        return None;
    }
    for _ in 0..50 {
        v = (inv * v).try_normalize()?;
    }
    Some(Frame::from_normal(c, v))
}

/// FORM > Flatten: the vertices projected onto `plane` (else their best
/// fitting plane).
pub fn flatten(c: &mut Cage, verts: &[u32], plane: Option<Frame>) -> SubdResult<()> {
    let pts: Vec<Point3> = verts.iter().map(|v| c.positions[*v as usize]).collect();
    let f = match plane {
        Some(f) => f,
        None => best_plane(&pts).ok_or_else(|| err("select three or more vertices"))?,
    };
    for v in verts {
        let p = c.positions[*v as usize];
        c.positions[*v as usize] = p - f.z * (p - f.origin).dot(f.z);
    }
    Ok(())
}

/// FORM > Pull and Match: each vertex moved to `closest(position)` (the
/// vertices are looked up in parallel; each depends on its own position
/// only).
pub fn pull(
    c: &mut Cage,
    verts: &[u32],
    closest: impl Fn(Point3) -> Option<Point3> + Sync,
) -> usize {
    let found: Vec<Option<Point3>> = verts
        .par_iter()
        .map(|v| closest(c.positions[*v as usize]))
        .collect();
    let mut n = 0;
    for (v, q) in verts.iter().zip(found) {
        if let Some(q) = q {
            c.positions[*v as usize] = q;
            n += 1;
        }
    }
    n
}

/// The limit stencil of every vertex: its limit position as a combination
/// of the cage's vertices.
pub fn limit_stencils(c: &Cage) -> SubdResult<Vec<Vec<(u32, f64)>>> {
    let topo = c.topology_open()?;
    Ok((0..c.positions.len() as u32)
        .into_par_iter()
        .map(|v| limit_stencil(c, &topo, v))
        .collect())
}

/// FORM > Interpolate (move the surface to the control points): the cage
/// moved so the surface passes through the vertices' current positions
/// (`verts`, all when empty).
pub fn interpolate(c: &mut Cage, verts: &[u32]) -> SubdResult<()> {
    let all: Vec<u32> = if verts.is_empty() {
        (0..c.positions.len() as u32).collect()
    } else {
        verts.to_vec()
    };
    let target: Vec<Point3> = all.iter().map(|v| c.positions[*v as usize]).collect();
    interpolate_to(c, &all, &target)
}

/// The cage moved so its surface passes through `targets` at `verts`
/// (moving those vertices only).
pub fn interpolate_to(c: &mut Cage, verts: &[u32], targets: &[Point3]) -> SubdResult<()> {
    if verts.len() != targets.len() {
        return Err(err("one target per vertex"));
    }
    let stencils = limit_stencils(c)?;
    // Each round corrects every vertex by its miss (Jacobi); it converges
    // because the limit stencils are positive averages (slowest at low
    // valence). The rounds are fixed-order sums: any thread count gives
    // the same cage.
    for _ in 0..500 {
        let p = &c.positions;
        let miss: Vec<Vec3> = verts
            .par_iter()
            .zip(targets)
            .map(|(v, t)| {
                let lim = stencils[*v as usize]
                    .iter()
                    .fold(Point3::ZERO, |a, (u, w)| a + p[*u as usize] * *w);
                *t - lim
            })
            .collect();
        let mut worst = 0.0f64;
        for (v, d) in verts.iter().zip(&miss) {
            worst = worst.max(d.length());
            c.positions[*v as usize] += *d;
        }
        if worst < 1e-7 {
            break;
        }
    }
    Ok(())
}

/// FORM > Interpolate (move the control points to the surface): the
/// vertices (all when empty) moved onto their limit positions.
pub fn points_to_surface(c: &mut Cage, verts: &[u32]) -> SubdResult<()> {
    let lim = limit_points(c)?;
    if verts.is_empty() {
        c.positions = lim;
    } else {
        for v in verts {
            c.positions[*v as usize] = lim[*v as usize];
        }
    }
    Ok(())
}

/// Vertex normals (mean of the quads' normals).
pub fn vertex_normals(c: &Cage) -> Vec<Vec3> {
    let mut n = vec![Vec3::ZERO; c.positions.len()];
    for q in &c.quads {
        let p = q.map(|v| c.positions[v as usize]);
        let qn = (p[2] - p[0]).cross(p[3] - p[1]);
        for v in q {
            n[*v as usize] += qn;
        }
    }
    n.into_iter().map(|v| v.normalize_or_zero()).collect()
}

/// FORM > Thicken: an open form made closed: an offset copy `thickness`
/// against its normals, joined along the boundary.
pub fn thicken(c: &mut Cage, thickness: f64) -> SubdResult<()> {
    if !is_open(c) {
        return Err(err("the form is already closed"));
    }
    if !thickness.is_finite() || thickness.abs() < 1e-9 {
        return Err(err("the thickness must not be zero"));
    }
    let normals = vertex_normals(c);
    let n = c.positions.len() as u32;
    let offset: Vec<Point3> = c
        .positions
        .iter()
        .zip(&normals)
        .map(|(p, nn)| *p - *nn * thickness)
        .collect();
    let bnd = boundary_edges(c);
    c.positions.extend(offset);
    let inner: Vec<[u32; 4]> = c
        .quads
        .iter()
        .map(|q| [q[3] + n, q[2] + n, q[1] + n, q[0] + n])
        .collect();
    c.quads.extend(inner);
    // The rim: each boundary edge a → b of the outer sheet meets b' → a' of
    // the inner one.
    for [a, b] in bnd {
        c.quads.push([b, a, a + n, b + n]);
    }
    let cr: Vec<[u32; 2]> = c.creases.iter().map(|[a, b]| [a + n, b + n]).collect();
    c.creases.extend(cr);
    let co: Vec<u32> = c.corners.iter().map(|v| v + n).collect();
    c.corners.extend(co);
    check(c)
}

/// Edit Form with Alt: the faces extruded `distance` along their mean
/// normal (new side faces along the region's border).
pub fn extrude_faces(c: &mut Cage, faces: &[u32], distance: f64) -> SubdResult<()> {
    let sel: HashSet<u32> = faces.iter().copied().collect();
    if sel.is_empty() {
        return Err(err("select faces to extrude"));
    }
    let normals = vertex_normals(c);
    // The border of the region: directed edges of selected quads whose
    // reverse is not in a selected quad.
    let mut region_edges: HashSet<(u32, u32)> = HashSet::new();
    for f in &sel {
        let q = c.quads[*f as usize];
        for k in 0..4 {
            region_edges.insert((q[k], q[(k + 1) % 4]));
        }
    }
    let border: Vec<(u32, u32)> = region_edges
        .iter()
        .filter(|(a, b)| !region_edges.contains(&(*b, *a)))
        .copied()
        .collect();
    let verts: BTreeSet<u32> = sel
        .iter()
        .flat_map(|f| c.quads[*f as usize].iter().copied())
        .collect();
    let dir = verts
        .iter()
        .fold(Vec3::ZERO, |s, v| s + normals[*v as usize])
        .normalize_or_zero();
    let mut map: HashMap<u32, u32> = HashMap::new();
    for v in &verts {
        let p = c.positions[*v as usize] + dir * distance;
        c.positions.push(p);
        map.insert(*v, c.positions.len() as u32 - 1);
    }
    for f in &sel {
        let q = c.quads[*f as usize];
        c.quads[*f as usize] = q.map(|v| map[&v]);
    }
    let mut border = border;
    border.sort_unstable();
    for (a, b) in border {
        c.quads.push([a, b, map[&b], map[&a]]);
    }
    check(c)
}

/// Edit Form with Alt on open edges: new faces off the boundary edges,
/// moved by `offset`.
pub fn extrude_edges(c: &mut Cage, edges: &[[u32; 2]], offset: Vec3) -> SubdResult<()> {
    let bnd: HashSet<(u32, u32)> = boundary_edges(c).iter().map(|e| (e[0], e[1])).collect();
    let mut chosen: Vec<(u32, u32)> = Vec::new();
    for [a, b] in edges {
        if bnd.contains(&(*a, *b)) {
            chosen.push((*a, *b));
        } else if bnd.contains(&(*b, *a)) {
            chosen.push((*b, *a));
        } else {
            return Err(err(format!("{a}-{b} is not an open edge")));
        }
    }
    let mut map: HashMap<u32, u32> = HashMap::new();
    for (a, b) in &chosen {
        for v in [*a, *b] {
            map.entry(v).or_insert_with(|| {
                c.positions.push(c.positions[v as usize] + offset);
                c.positions.len() as u32 - 1
            });
        }
    }
    for (a, b) in chosen {
        c.quads.push([b, a, map[&a], map[&b]]);
    }
    check(c)
}

/// FORM > Face: a quad through four points, its corners joined to
/// vertices already there (within `tol`).
pub fn add_face(c: &mut Cage, pts: [Point3; 4], tol: f64) -> SubdResult<()> {
    let mut q = [0u32; 4];
    for (k, p) in pts.iter().enumerate() {
        q[k] = match c.positions.iter().position(|x| x.distance(*p) < tol) {
            Some(i) => i as u32,
            None => {
                c.positions.push(*p);
                c.positions.len() as u32 - 1
            }
        };
    }
    // Facing the same way as a neighbour it shares an edge with.
    let edges = directed_edges(c);
    if (0..4).any(|k| edges.contains(&(q[k], q[(k + 1) % 4]))) {
        q.reverse();
    }
    c.quads.push(q);
    check(c)
}

/// The vertex pairs mirrored by `plane` (within `tol`), each pair once;
/// vertices on the plane pair with themselves.
pub fn mirror_pairs(c: &Cage, plane: &Frame, tol: f64) -> Vec<[u32; 2]> {
    let m = Transform::mirror(&plane.plane());
    let lookup = VertexLookup::new(&c.positions, tol);
    let mut out = Vec::new();
    for (i, p) in c.positions.iter().enumerate() {
        if let Some(j) = lookup.find(m.point(*p))
            && j as usize >= i
        {
            out.push([i as u32, j]);
        }
    }
    out
}

/// FORM > Mirror - Duplicate: a mirrored copy joined where the form meets
/// the plane.
pub fn mirror_duplicate(c: &mut Cage, plane: &Frame, tol: f64) -> SubdResult<()> {
    let side = |p: &Point3| (*p - plane.origin).dot(plane.z);
    let (lo, hi) = c
        .positions
        .iter()
        .map(side)
        .fold((0.0f64, 0.0f64), |(lo, hi), d| (lo.min(d), hi.max(d)));
    if lo < -tol && hi > tol {
        return Err(err(
            "the form must lie on one side of the mirror plane (it crosses it)",
        ));
    }
    let m = Transform::mirror(&plane.plane());
    let n = c.positions.len() as u32;
    let mirrored: Vec<Point3> = c.positions.iter().map(|p| m.point(*p)).collect();
    c.positions.extend(mirrored);
    let copies: Vec<[u32; 4]> = c
        .quads
        .iter()
        .map(|q| [q[3] + n, q[2] + n, q[1] + n, q[0] + n])
        .collect();
    c.quads.extend(copies);
    let cr: Vec<[u32; 2]> = c.creases.iter().map(|[a, b]| [a + n, b + n]).collect();
    c.creases.extend(cr);
    let co: Vec<u32> = c.corners.iter().map(|v| v + n).collect();
    c.corners.extend(co);
    // Join the vertices on the plane with their copies.
    let pairs: Vec<[u32; 2]> = (0..n)
        .filter(|v| (c.positions[*v as usize] - plane.origin).dot(plane.z).abs() < tol)
        .map(|v| [v, v + n])
        .collect();
    weld(c, &pairs)?;
    check(c)
}

/// FORM > Circular - Duplicate: `count` copies about the axis, joined
/// where they meet.
pub fn circular_duplicate(
    c: &mut Cage,
    axis: (Point3, Vec3),
    count: usize,
    tol: f64,
) -> SubdResult<()> {
    let count = count.max(2);
    let base = c.clone();
    for i in 1..count {
        let t = Transform::rotation_about(
            axis.0,
            axis.1,
            std::f64::consts::TAU * i as f64 / count as f64,
        );
        let off = c.positions.len() as u32;
        c.positions
            .extend(base.positions.iter().map(|p| t.point(*p)));
        c.quads
            .extend(base.quads.iter().map(|q| q.map(|v| v + off)));
        c.creases
            .extend(base.creases.iter().map(|[a, b]| [a + off, b + off]));
        c.corners.extend(base.corners.iter().map(|v| v + off));
    }
    weld_within(c, tol)?;
    check(c).map_err(|e| {
        err(format!(
            "the copies overlap instead of meeting along open edges ({e}): place the form \
             in one sector about the axis"
        ))
    })
}

/// FORM > Make Uniform: vertices relaxed toward the middle of their
/// neighbours along the surface (`iterations` rounds), boundary vertices
/// along the boundary only.
pub fn make_uniform(c: &mut Cage, iterations: usize) {
    let mut nbrs: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); c.positions.len()];
    for q in &c.quads {
        for k in 0..4 {
            let (a, b) = (q[k], q[(k + 1) % 4]);
            nbrs[a as usize].insert(b);
            nbrs[b as usize].insert(a);
        }
    }
    let bnd: HashSet<u32> = boundary_edges(c).into_iter().flatten().collect();
    let fixed: HashSet<u32> = c
        .creases
        .iter()
        .flatten()
        .copied()
        .chain(c.corners.iter().copied())
        .collect();
    for _ in 0..iterations {
        let normals = vertex_normals(c);
        let old = c.positions.clone();
        for v in 0..old.len() {
            if fixed.contains(&(v as u32)) || bnd.contains(&(v as u32)) || nbrs[v].is_empty() {
                continue;
            }
            let avg =
                nbrs[v].iter().fold(Vec3::ZERO, |s, u| s + old[*u as usize]) / nbrs[v].len() as f64;
            let d = avg - old[v];
            let n = normals[v];
            c.positions[v] = old[v] + (d - n * d.dot(n)) * 0.5;
        }
    }
}

/// FORM > Repair Body: collapsed quads and unused vertices removed, quads
/// turned to agree with their neighbours. Each connected piece keeps the
/// way most of its quads faced (a closed piece faces outward), so a single
/// face turned the wrong way is the one turned back. Returns how many
/// quads were removed or turned.
pub fn repair(c: &mut Cage) -> usize {
    let before = c.quads.len();
    c.quads.retain(|q| {
        let s: HashSet<u32> = q.iter().copied().collect();
        s.len() == 4
    });
    let orig = c.quads.clone();
    // Orientation: a breadth-first walk turning quads that use an edge in
    // the same direction as a neighbour already settled.
    let n = c.quads.len();
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, q) in c.quads.iter().enumerate() {
        for k in 0..4 {
            let (a, b) = (q[k], q[(k + 1) % 4]);
            by_edge.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    let mut done = vec![false; n];
    for s in 0..n {
        if done[s] {
            continue;
        }
        done[s] = true;
        let mut piece = vec![s];
        let mut stack = vec![s];
        while let Some(i) = stack.pop() {
            let q = c.quads[i];
            for k in 0..4 {
                let (a, b) = (q[k], q[(k + 1) % 4]);
                for &j in &by_edge[&(a.min(b), a.max(b))] {
                    if done[j] {
                        continue;
                    }
                    let o = c.quads[j];
                    let same = (0..4).any(|m| o[m] == a && o[(m + 1) % 4] == b);
                    if same {
                        c.quads[j].reverse();
                    }
                    done[j] = true;
                    piece.push(j);
                    stack.push(j);
                }
            }
        }
        // The walk agrees with the piece's first quad; turn the whole piece
        // when that was the odd one out: outward for a closed piece, else
        // the way most of its quads faced.
        let closed = piece.iter().all(|i| {
            let q = c.quads[*i];
            (0..4).all(|k| {
                let (a, b) = (q[k], q[(k + 1) % 4]);
                by_edge[&(a.min(b), a.max(b))].len() == 2
            })
        });
        let turn = if closed {
            let p = &c.positions;
            let vol: f64 = piece
                .iter()
                .map(|i| {
                    let [a, b, cc, d] = c.quads[*i].map(|v| p[v as usize]);
                    a.dot(b.cross(cc)) + a.dot(cc.cross(d))
                })
                .sum();
            vol < 0.0
        } else {
            let changed = piece.iter().filter(|i| c.quads[**i] != orig[**i]).count();
            2 * changed > piece.len()
        };
        if turn {
            for i in &piece {
                c.quads[*i].reverse();
            }
        }
    }
    let turned = c.quads.iter().zip(&orig).filter(|(a, b)| a != b).count();
    compact(c);
    before - c.quads.len() + turned
}

#[cfg(test)]
mod tests;
