//! Topological and geometric validity checks.
//!
//! [`validate`] checks the topology and how the geometry fits it (loops,
//! vertices on their curves, pcurves on their edges, manifold edges): it
//! needs no tessellation and is what kernel operations call on their own
//! results. [`geometry_issues`] checks a closed solid against a
//! tessellation of it: the solid must enclose a positive volume whose
//! centroid lies in its box, and just outside every face must be outside the
//! solid. [`validate_solid`] runs both.

use crate::props::mass_props;
use crate::tess::BodyMesh;
use crate::topo::{Body, EdgeId, FaceId, LoopId};
use cad_geom::TessTol;
use cad_math::{Point3, Tolerance, Vec2, Vec3};
use rayon::prelude::*;
use std::sync::OnceLock;

/// A problem found by [`validate`].
#[derive(Clone, Debug, PartialEq)]
pub enum ValidationIssue {
    /// A loop has no coedges.
    EmptyLoop(LoopId),
    /// Consecutive coedges of a loop do not share a vertex.
    OpenLoop {
        /// The loop.
        loop_id: LoopId,
        /// Index of the coedge whose end does not meet the next start.
        position: usize,
    },
    /// A face has no outer loop first.
    NoOuterLoop(FaceId),
    /// Vertex position does not match the curve end.
    VertexOffCurve {
        /// The edge.
        edge: EdgeId,
        /// Distance between vertex and curve end.
        distance: f64,
    },
    /// Pcurve does not map onto the edge curve within tolerance.
    PcurveMismatch {
        /// The edge.
        edge: EdgeId,
        /// The face whose pcurve is wrong.
        face: FaceId,
        /// Worst deviation found.
        distance: f64,
    },
    /// An edge of a closed shell is not used by exactly two coedges of
    /// opposite sense.
    NonManifoldEdge {
        /// The edge.
        edge: EdgeId,
        /// Number of coedges using it.
        uses: usize,
    },
    /// Both coedges of an edge traverse it in the same direction.
    InconsistentOrientation(EdgeId),
    /// Edge has zero length but is not marked degenerate.
    ZeroLengthEdge(EdgeId),
    /// A closed solid encloses a negative (or no) volume: its faces point
    /// into the material, the solid is inside out.
    InsideOut {
        /// The signed volume found (mm³).
        volume: f64,
    },
    /// The centroid of a closed solid's volume lies outside the solid's
    /// box, which no real solid allows: faces are missing or point the
    /// wrong way.
    CentroidOutsideBox {
        /// How far outside the box the centroid lies (mm).
        distance: f64,
    },
    /// Just outside a face (along its outward normal) is inside the solid:
    /// the face points into the material, or the solid overlaps itself
    /// there.
    FacePointsInward(FaceId),
}

impl ValidationIssue {
    /// Does the issue come from [`geometry_issues`] (the solid is wrong as
    /// a volume) rather than from the topology checks of [`validate`]?
    pub fn is_geometric(&self) -> bool {
        matches!(
            self,
            Self::InsideOut { .. } | Self::CentroidOutsideBox { .. } | Self::FacePointsInward(_)
        )
    }

    /// The issue in words, naming faces and edges of `body` (the body it
    /// was found on) by their persistent names (`feature:tag`).
    pub fn message(&self, body: &Body) -> String {
        let face = |f: FaceId| match body.faces.get(f) {
            Some(x) => format!("face {}:{}", x.name.feature, x.name.tag),
            None => format!("face #{}", f.index()),
        };
        let edge = |e: EdgeId| match body.edges.get(e) {
            Some(x) => format!("edge {}:{}", x.name.feature, x.name.tag),
            None => format!("edge #{}", e.index()),
        };
        let loop_face = |l: LoopId| body.loops.get(l).map(|lp| face(lp.face));
        match self {
            Self::EmptyLoop(l) => match loop_face(*l) {
                Some(f) => format!("a loop of {f} has no edges"),
                None => "a loop has no edges".into(),
            },
            Self::OpenLoop { loop_id, position } => match loop_face(*loop_id) {
                Some(f) => format!("a loop of {f} is open after its edge {}", position + 1),
                None => format!("a loop is open after its edge {}", position + 1),
            },
            Self::NoOuterLoop(f) => format!("{} has no outer loop", face(*f)),
            Self::VertexOffCurve { edge: e, distance } => format!(
                "a vertex of {} is {} mm off the curve's end",
                edge(*e),
                mm(*distance)
            ),
            Self::PcurveMismatch {
                edge: e,
                face: f,
                distance,
            } => format!(
                "the parameter curve of {} on {} is {} mm off the edge",
                edge(*e),
                face(*f),
                mm(*distance)
            ),
            Self::NonManifoldEdge { edge: e, uses } => {
                format!(
                    "{} is used by {uses} faces (a closed solid needs 2)",
                    edge(*e)
                )
            }
            Self::InconsistentOrientation(e) => format!(
                "the two faces at {} run along it the same way: one of them is turned over",
                edge(*e)
            ),
            Self::ZeroLengthEdge(e) => format!("{} has zero length", edge(*e)),
            Self::InsideOut { volume } => {
                format!("the solid is inside out: it encloses {} mm³", mm(*volume))
            }
            Self::CentroidOutsideBox { distance } => format!(
                "the centroid of the volume lies {} mm outside the body's box: faces are missing \
                 or point the wrong way",
                mm(*distance)
            ),
            Self::FacePointsInward(f) => format!(
                "{} points into the material (or the solid overlaps itself there)",
                face(*f)
            ),
        }
    }
}

/// A length for a message: four significant figures, small values in full.
fn mm(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return format!("{x}");
    }
    let digits = (3 - x.abs().log10().floor() as i32).clamp(0, 9) as usize;
    format!("{x:.digits$}")
}

/// Validates a body, returning every issue found. Faces and edges are
/// checked in parallel; the issues come in the same order for any thread
/// count.
pub fn validate(body: &Body) -> Vec<ValidationIssue> {
    let faces: Vec<FaceId> = body.faces.iter().map(|(id, _)| id).collect();
    let edges: Vec<EdgeId> = body.edges.iter().map(|(id, _)| id).collect();
    let mut issues: Vec<ValidationIssue> = faces
        .par_iter()
        .with_min_len(64)
        .flat_map_iter(|&f| face_issues(body, f))
        .collect();
    issues.extend(
        edges
            .par_iter()
            .with_min_len(64)
            .flat_map_iter(|&e| edge_issues(body, e))
            .collect::<Vec<_>>(),
    );
    issues
}

fn face_issues(body: &Body, fid: FaceId) -> Vec<ValidationIssue> {
    let tol = body.tol;
    let face = &body.faces[fid];
    let mut issues = Vec::new();
    match face.loops.first() {
        Some(&l) if body.loops[l].outer => {}
        _ => issues.push(ValidationIssue::NoOuterLoop(fid)),
    }
    for &l in &face.loops {
        let lp = &body.loops[l];
        if lp.coedges.is_empty() {
            issues.push(ValidationIssue::EmptyLoop(l));
            continue;
        }
        let n = lp.coedges.len();
        for i in 0..n {
            let c = lp.coedges[i];
            let next = lp.coedges[(i + 1) % n];
            if body.coedge_end(c) != body.coedge_start(next) {
                // Allow coincident but distinct vertices only if positions match.
                let a = body.vertices[body.coedge_end(c)].point;
                let b = body.vertices[body.coedge_start(next)].point;
                if !tol.pt_eq(a, b) {
                    issues.push(ValidationIssue::OpenLoop {
                        loop_id: l,
                        position: i,
                    });
                }
            }
            // Pcurve consistency.
            let ce = &body.coedges[c];
            let e = &body.edges[ce.edge];
            if !e.degenerate {
                let mut worst = 0.0f64;
                for k in 0..=4 {
                    let t = e.interval.lerp(k as f64 / 4.0);
                    let uv = ce.pcurve.eval(t);
                    let d = face.surface.eval(uv.x, uv.y).distance(e.curve.eval(t));
                    worst = worst.max(d);
                }
                if worst > pcurve_tolerance(&tol).max(e.tolerance) {
                    issues.push(ValidationIssue::PcurveMismatch {
                        edge: ce.edge,
                        face: fid,
                        distance: worst,
                    });
                }
            }
        }
    }
    issues
}

fn edge_issues(body: &Body, eid: EdgeId) -> Vec<ValidationIssue> {
    let tol = body.tol;
    let e = &body.edges[eid];
    let mut issues = Vec::new();
    if !e.degenerate {
        let a = e.curve.eval(e.interval.t0);
        let b = e.curve.eval(e.interval.t1);
        let da = a.distance(body.vertices[e.start].point);
        let db = b.distance(body.vertices[e.end].point);
        let ta = tol
            .linear
            .max(body.vertices[e.start].tolerance)
            .max(e.tolerance);
        let tb = tol
            .linear
            .max(body.vertices[e.end].tolerance)
            .max(e.tolerance);
        if da > ta || db > tb {
            issues.push(ValidationIssue::VertexOffCurve {
                edge: eid,
                distance: da.max(db),
            });
        }
        // The length is at least the chord: only an edge whose ends
        // meet needs its length integrated.
        if e.interval.length() <= 0.0
            || (a.distance(b) <= tol.linear && e.curve.length(e.interval) <= tol.linear)
        {
            issues.push(ValidationIssue::ZeroLengthEdge(eid));
        }
    }
    let closed_shell = e
        .coedges
        .first()
        .map(|&c| {
            body.faces[body.coedge_face(c)]
                .shell
                .and_then(|s| body.shells.get(s))
                .map(|s| s.closed)
                .unwrap_or(false)
        })
        .unwrap_or(false);
    // Degenerate edges belong to a single face by construction.
    if closed_shell && e.coedges.len() != 2 && !(e.degenerate && e.coedges.len() == 1) {
        issues.push(ValidationIssue::NonManifoldEdge {
            edge: eid,
            uses: e.coedges.len(),
        });
    }
    if e.coedges.len() == 2 {
        let a = body.coedges[e.coedges[0]].forward;
        let b = body.coedges[e.coedges[1]].forward;
        if a == b {
            issues.push(ValidationIssue::InconsistentOrientation(eid));
        }
    }
    issues
}

/// Tolerance allowed for pcurve/curve agreement (pcurves are fitted to a
/// looser tolerance than the modelling resolution).
pub fn pcurve_tolerance(tol: &Tolerance) -> f64 {
    (tol.linear * 100.0).max(1e-4)
}

/// Euler–Poincaré characteristic check for a closed shell body:
/// `V − E + F − (L − F) = 2(S − G)`. Returns `(V - E + F - H, S)` where `H`
/// is the number of inner loops; for genus-0 bodies the first equals `2S`.
pub fn euler_characteristic(body: &Body) -> (i64, i64) {
    let v = body.vertices.len() as i64;
    let e = body.edges.len() as i64;
    let f = body.faces.len() as i64;
    let holes = body.loops.iter().filter(|(_, l)| !l.outer).count() as i64;
    let s = body.shells.len().max(1) as i64;
    (v - e + f - holes, s)
}

/// Is the body a closed B-rep solid: faces, every shell closed?
pub fn is_closed_solid(body: &Body) -> bool {
    !body.is_mesh()
        && !body.faces.is_empty()
        && !body.shells.is_empty()
        && body.shells.iter().all(|(_, s)| s.closed)
}

/// Every check of a body: [`validate`] and, for a closed solid,
/// [`geometry_issues`] on a tessellation at the default tolerance.
pub fn validate_solid(body: &Body) -> Vec<ValidationIssue> {
    let mut issues = validate(body);
    if is_closed_solid(body) {
        let mesh = crate::tess::tessellate(body, &TessTol::default());
        issues.extend(geometry_issues(body, &mesh));
    }
    issues
}

/// Geometric checks of a closed solid against `mesh`, a tessellation of it
/// ([`crate::tessellate`] at any tolerance): the volume it encloses must be
/// positive ([`ValidationIssue::InsideOut`]) with its centroid inside the
/// box of the faces ([`ValidationIssue::CentroidOutsideBox`]), and a point
/// just off the middle of each face, along its outward normal, must be
/// outside the solid ([`ValidationIssue::FacePointsInward`]: counted by the
/// parity of ray crossings, which does not trust the faces' orientation).
/// Sheets, mesh bodies and empty bodies have none of these. The faces are
/// checked in parallel; the issues are the same for any thread count.
pub fn geometry_issues(body: &Body, mesh: &BodyMesh) -> Vec<ValidationIssue> {
    if !is_closed_solid(body) {
        return Vec::new();
    }
    let props = mass_props(mesh);
    if props.volume.is_nan() || props.volume <= 0.0 {
        // Every face of an inside-out solid points inward: one issue says it.
        return vec![ValidationIssue::InsideOut {
            volume: props.volume,
        }];
    }
    let mut issues = Vec::new();
    let bb = mesh.bbox;
    let c = props.centroid;
    let outside = (bb.min - c).max(c - bb.max).max(Vec3::ZERO).length();
    // A real solid's centroid lies in its convex hull; rounding aside.
    if outside > body.tol.linear + 1e-9 * bb.diagonal() {
        issues.push(ValidationIssue::CentroidOutsideBox { distance: outside });
    }
    issues.extend(
        inward_faces(mesh)
            .into_iter()
            .map(ValidationIssue::FacePointsInward),
    );
    issues
}

/// Ray directions for the inside tests: away from the axes and from each
/// other, so that rays rarely run along a face or through an edge.
const RAY_DIRS: [[f64; 3]; 4] = [
    [0.317, 0.521, 0.792],
    [-0.874, 0.113, 0.473],
    [0.205, -0.912, 0.351],
    [0.611, 0.623, -0.489],
];

/// The faces of a closed tessellation whose outward side is inside it: one
/// point per face, just off the middle of its fattest triangle along the
/// triangle's normal, tested by the parity of the crossings of rays from it
/// (two of the directions must agree; a ray through an edge is not
/// counted).
fn inward_faces(mesh: &BodyMesh) -> Vec<FaceId> {
    let tris: Vec<[Point3; 3]> = mesh
        .faces
        .iter()
        .flat_map(|fm| {
            fm.indices.as_chunks::<3>().0.iter().map(|t| {
                [
                    fm.positions[t[0] as usize],
                    fm.positions[t[1] as usize],
                    fm.positions[t[2] as usize],
                ]
            })
        })
        .collect();
    if tris.is_empty() {
        return Vec::new();
    }
    let diag = mesh.bbox.diagonal().max(1e-9);
    let samples: Vec<(FaceId, Point3)> = mesh
        .faces
        .iter()
        .filter_map(|fm| {
            let fid = fm.face?;
            // The fattest triangle: the largest smallest altitude.
            let mut best: Option<(f64, Point3, Vec3)> = None;
            for t in fm.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| fm.positions[i as usize]);
                let n = (b - a).cross(c - a);
                let twice_area = n.length();
                let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
                if twice_area.is_nan() || twice_area <= 0.0 || longest <= 0.0 {
                    continue;
                }
                let h = twice_area / longest;
                if best.is_none_or(|(bh, _, _)| h > bh) {
                    best = Some((h, (a + b + c) / 3.0, n / twice_area));
                }
            }
            let (h, centre, n) = best?;
            let off = (h * 1e-3).min(diag * 1e-4).max(diag * 1e-9);
            Some((fid, centre + n * off))
        })
        .collect();
    let grids: [OnceLock<RayGrid>; 4] = Default::default();
    let grid = |k: usize| {
        grids[k].get_or_init(|| {
            let [x, y, z] = RAY_DIRS[k];
            RayGrid::new(&tris, Vec3::new(x, y, z).normalize())
        })
    };
    samples
        .par_iter()
        .with_min_len(16)
        .filter_map(|&(fid, p)| {
            let (mut inside, mut outside) = (0, 0);
            for k in 0..RAY_DIRS.len() {
                match grid(k).inside(&tris, p) {
                    Some(true) => inside += 1,
                    Some(false) => outside += 1,
                    None => {}
                }
                if inside == 2 || outside == 2 {
                    break;
                }
            }
            (inside >= 2).then_some(fid)
        })
        .collect()
}

/// Triangles projected along a direction into a uniform grid (the cells'
/// lists in one array), for counting the crossings of rays along it.
struct RayGrid {
    dir: Vec3,
    u: Vec3,
    v: Vec3,
    lo: Vec2,
    cell: f64,
    n: usize,
    /// Start of each cell's list in `items` (`n * n + 1` entries).
    start: Vec<u32>,
    items: Vec<u32>,
}

impl RayGrid {
    fn new(tris: &[[Point3; 3]], dir: Vec3) -> RayGrid {
        let u = dir.any_orthonormal_vector();
        let v = dir.cross(u);
        let proj = |p: Point3| Vec2::new(p.dot(u), p.dot(v));
        let (mut lo, mut hi) = (Vec2::splat(f64::MAX), Vec2::splat(f64::MIN));
        for t in tris {
            for p in t {
                lo = lo.min(proj(*p));
                hi = hi.max(proj(*p));
            }
        }
        let n = ((tris.len() as f64).sqrt().ceil() as usize).clamp(1, 256);
        let cell = (hi - lo).max_element().max(1e-9) / n as f64 * 1.0001;
        let range = |t: &[Point3; 3]| {
            let (mut a, mut b) = (Vec2::splat(f64::MAX), Vec2::splat(f64::MIN));
            for p in t {
                a = a.min(proj(*p));
                b = b.max(proj(*p));
            }
            let idx = |q: Vec2| {
                (
                    (((q.x - lo.x) / cell) as usize).min(n - 1),
                    (((q.y - lo.y) / cell) as usize).min(n - 1),
                )
            };
            (idx(a), idx(b))
        };
        let mut start = vec![0u32; n * n + 1];
        for t in tris {
            let ((i0, j0), (i1, j1)) = range(t);
            for j in j0..=j1 {
                for i in i0..=i1 {
                    start[j * n + i + 1] += 1;
                }
            }
        }
        for k in 1..start.len() {
            start[k] += start[k - 1];
        }
        let mut fill = start.clone();
        let mut items = vec![0u32; start[n * n] as usize];
        for (k, t) in tris.iter().enumerate() {
            let ((i0, j0), (i1, j1)) = range(t);
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let c = j * n + i;
                    items[fill[c] as usize] = k as u32;
                    fill[c] += 1;
                }
            }
        }
        RayGrid {
            dir,
            u,
            v,
            lo,
            cell,
            n,
            start,
            items,
        }
    }

    /// Is `p` inside, by the parity of the crossings of the ray from it?
    /// `None` when the ray passes through an edge or a vertex, or starts
    /// on a triangle.
    fn inside(&self, tris: &[[Point3; 3]], p: Point3) -> Option<bool> {
        let q = Vec2::new(p.dot(self.u), p.dot(self.v)) - self.lo;
        if q.x < 0.0 || q.y < 0.0 {
            return Some(false);
        }
        let (i, j) = ((q.x / self.cell) as usize, (q.y / self.cell) as usize);
        if i >= self.n || j >= self.n {
            return Some(false);
        }
        let c = j * self.n + i;
        let mut crossings = 0usize;
        for &k in &self.items[self.start[c] as usize..self.start[c + 1] as usize] {
            match crossing(p, self.dir, &tris[k as usize]) {
                Crossing::Miss => {}
                Crossing::Hit => crossings += 1,
                Crossing::Graze => return None,
            }
        }
        Some(crossings % 2 == 1)
    }
}

/// How a ray meets a triangle.
enum Crossing {
    Miss,
    Hit,
    /// Through an edge or a vertex, or from the triangle itself: no count.
    Graze,
}

/// Möller–Trumbore for the ray `p + t·d`, `t > 0`, telling a crossing near
/// the triangle's boundary apart.
fn crossing(p: Point3, d: Vec3, t: &[Point3; 3]) -> Crossing {
    const EPS: f64 = 1e-9;
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let h = d.cross(e2);
    let a = e1.dot(h);
    // Edge on: the triangles next to it see the ray through their edges.
    if a.abs() <= 1e-12 * e1.length() * e2.length() {
        return Crossing::Miss;
    }
    let f = 1.0 / a;
    let s = p - t[0];
    let bu = f * s.dot(h);
    if !(-EPS..=1.0 + EPS).contains(&bu) {
        return Crossing::Miss;
    }
    let q = s.cross(e1);
    let bv = f * d.dot(q);
    if bv < -EPS || bu + bv > 1.0 + EPS {
        return Crossing::Miss;
    }
    let dist = f * e2.dot(q);
    let scale = e1.length().max(e2.length());
    if dist < -EPS * scale {
        return Crossing::Miss;
    }
    if dist <= EPS * scale || bu < EPS || bv < EPS || bu + bv > 1.0 - EPS {
        return Crossing::Graze;
    }
    Crossing::Hit
}
