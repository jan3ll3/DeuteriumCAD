//! Measuring (INSPECT > Measure): the minimum distance and the angle
//! between two pieces of geometry, and what one piece measures on its own.
//!
//! A piece of geometry is a [`Shape`]: points, segments and triangles in
//! model space (a vertex is a point, an edge or a sketch curve its
//! polyline, a face or a body its triangles). [`min_distance`] finds the
//! closest pair of their primitives, pruning pairs whose boxes are already
//! farther apart than the best pair found; it is exact for the primitives,
//! so curved geometry is measured to the accuracy of its tessellation.
//! [`Direction`]s give angles between lines and planes. [`face_info`],
//! [`edge_info`] and [`vertex_info`] describe a single entity.

use crate::tess::{BodyMesh, FaceMesh, TessCache, UvContainment};
use crate::topo::{Body, EdgeId, FaceId, VertexId};
use cad_geom::{Curve3, Surface};
use cad_math::tri::{closest_point_on_triangle, tri_area};
use cad_math::{Point3, Vec3};

/// Points, segments and triangles in model space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    /// Isolated points.
    pub points: Vec<Point3>,
    /// Segments.
    pub segments: Vec<[Point3; 2]>,
    /// Triangles.
    pub triangles: Vec<[Point3; 3]>,
}

impl Shape {
    /// A single point.
    pub fn point(p: Point3) -> Self {
        Self {
            points: vec![p],
            ..Self::default()
        }
    }

    /// A polyline (one point for a single sample).
    pub fn polyline(pts: &[Point3]) -> Self {
        let mut s = Self::default();
        match pts {
            [] => {}
            [p] => s.points.push(*p),
            _ => s.segments.extend(pts.windows(2).map(|w| [w[0], w[1]])),
        }
        s
    }

    /// The triangles of a face mesh.
    pub fn mesh(m: &FaceMesh) -> Self {
        let mut s = Self::default();
        s.add_mesh(m);
        s
    }

    /// Adds the triangles of a face mesh.
    pub fn add_mesh(&mut self, m: &FaceMesh) {
        for t in m.indices.as_chunks::<3>().0 {
            let p = |i: u32| m.positions[i as usize];
            self.triangles.push([p(t[0]), p(t[1]), p(t[2])]);
        }
    }

    /// Adds every primitive of `other`.
    pub fn extend(&mut self, other: Shape) {
        self.points.extend(other.points);
        self.segments.extend(other.segments);
        self.triangles.extend(other.triangles);
    }

    /// Is there nothing to measure?
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.segments.is_empty() && self.triangles.is_empty()
    }

    fn prims(&self) -> Vec<Prim> {
        let mut v: Vec<Prim> = self.points.iter().map(|p| Prim::P(*p)).collect();
        v.extend(self.segments.iter().map(|s| Prim::S(s[0], s[1])));
        v.extend(self.triangles.iter().map(|t| Prim::T(t[0], t[1], t[2])));
        v
    }
}

/// The closest points of two shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closest {
    /// Their distance.
    pub distance: f64,
    /// The point on the first shape.
    pub a: Point3,
    /// The point on the second shape.
    pub b: Point3,
}

#[derive(Clone, Copy, Debug)]
enum Prim {
    P(Point3),
    S(Point3, Point3),
    T(Point3, Point3, Point3),
}

impl Prim {
    fn bounds(&self) -> (Point3, Point3) {
        match *self {
            Prim::P(p) => (p, p),
            Prim::S(a, b) => (a.min(b), a.max(b)),
            Prim::T(a, b, c) => (a.min(b).min(c), a.max(b).max(c)),
        }
    }
}

/// Distance between two boxes (zero when they touch).
fn box_gap(a: (Point3, Point3), b: (Point3, Point3)) -> f64 {
    let d = (b.0 - a.1).max(a.0 - b.1).max(Vec3::ZERO);
    d.length()
}

fn point_segment(p: Point3, a: Point3, b: Point3) -> Point3 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= f64::MIN_POSITIVE {
        return a;
    }
    a + ab * ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
}

fn segment_segment(p0: Point3, p1: Point3, q0: Point3, q1: Point3) -> (Point3, Point3) {
    let (s, t, _) = cad_geom::intersect3::segment_segment_closest(p0, p1, q0, q1);
    (p0 + (p1 - p0) * s, q0 + (q1 - q0) * t)
}

/// Where the segment crosses the triangle, if it does (Möller–Trumbore).
fn segment_triangle_hit(p0: Point3, p1: Point3, a: Point3, b: Point3, c: Point3) -> Option<Point3> {
    let dir = p1 - p0;
    let (e1, e2) = (b - a, c - a);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() <= 1e-14 * e1.length() * e2.length() * dir.length() {
        return None;
    }
    let f = 1.0 / det;
    let s = p0 - a;
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = f * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * e2.dot(q);
    (0.0..=1.0).contains(&t).then(|| p0 + dir * t)
}

fn segment_triangle(p0: Point3, p1: Point3, a: Point3, b: Point3, c: Point3) -> (Point3, Point3) {
    if let Some(x) = segment_triangle_hit(p0, p1, a, b, c) {
        return (x, x);
    }
    let mut best = {
        let q = closest_point_on_triangle(p0, a, b, c);
        (p0, q)
    };
    let mut take = |pa: Point3, pb: Point3| {
        if pa.distance_squared(pb) < best.0.distance_squared(best.1) {
            best = (pa, pb);
        }
    };
    take(p1, closest_point_on_triangle(p1, a, b, c));
    for (e0, e1) in [(a, b), (b, c), (c, a)] {
        let (x, y) = segment_segment(p0, p1, e0, e1);
        take(x, y);
    }
    best
}

fn triangle_triangle(t: [Point3; 3], u: [Point3; 3]) -> (Point3, Point3) {
    let mut best: Option<(Point3, Point3)> = None;
    let mut take = |pa: Point3, pb: Point3| {
        if best.is_none_or(|(x, y)| pa.distance_squared(pb) < x.distance_squared(y)) {
            best = Some((pa, pb));
        }
    };
    for i in 0..3 {
        let (p, q) = segment_triangle(t[i], t[(i + 1) % 3], u[0], u[1], u[2]);
        take(p, q);
        let (q, p) = segment_triangle(u[i], u[(i + 1) % 3], t[0], t[1], t[2]);
        take(p, q);
    }
    best.unwrap_or((t[0], u[0]))
}

/// The closest points of two primitives.
fn closest(a: Prim, b: Prim) -> (Point3, Point3) {
    use Prim::*;
    match (a, b) {
        (P(p), P(q)) => (p, q),
        (P(p), S(q0, q1)) => (p, point_segment(p, q0, q1)),
        (S(p0, p1), P(q)) => (point_segment(q, p0, p1), q),
        (P(p), T(x, y, z)) => (p, closest_point_on_triangle(p, x, y, z)),
        (T(x, y, z), P(q)) => (closest_point_on_triangle(q, x, y, z), q),
        (S(p0, p1), S(q0, q1)) => segment_segment(p0, p1, q0, q1),
        (S(p0, p1), T(x, y, z)) => segment_triangle(p0, p1, x, y, z),
        (T(x, y, z), S(q0, q1)) => {
            let (q, p) = segment_triangle(q0, q1, x, y, z);
            (p, q)
        }
        (T(a0, a1, a2), T(b0, b1, b2)) => triangle_triangle([a0, a1, a2], [b0, b1, b2]),
    }
}

/// The best pair so far: distance, the indices in `a` and `b` (the order
/// ties are broken in: the first pair wins, as in a plain double loop) and
/// the points.
#[derive(Clone, Copy)]
struct Best {
    d: f64,
    i: usize,
    j: usize,
    p: Point3,
    q: Point3,
}

impl Best {
    const NONE: Best = Best {
        d: f64::INFINITY,
        i: usize::MAX,
        j: usize::MAX,
        p: Point3::ZERO,
        q: Point3::ZERO,
    };

    /// Does a pair at distance `d` with indices `(i, j)` beat this one?
    fn beaten_by(&self, d: f64, i: usize, j: usize) -> bool {
        d < self.d || (d == self.d && (i, j) < (self.i, self.j))
    }

    fn merge(self, other: Best) -> Best {
        if self.beaten_by(other.d, other.i, other.j) {
            other
        } else {
            self
        }
    }
}

/// Up to this many primitive pairs are compared directly, without a tree.
const BRUTE_FORCE_PAIRS: usize = 4096;

/// A bounding volume hierarchy over primitives (median splits on the
/// longest axis of the centroids), for nearest-primitive queries.
struct Bvh {
    nodes: Vec<BvhNode>,
    /// Primitive indices, leaves refer to ranges of it.
    order: Vec<u32>,
}

struct BvhNode {
    lo: Point3,
    hi: Point3,
    /// Internal: the left child; leaf: the first index into `order`.
    first: u32,
    /// Internal: the right child; leaf: `u32::MAX`.
    right: u32,
    /// Leaf: number of primitives; internal: 0.
    count: u32,
}

const LEAF: usize = 4;

impl Bvh {
    fn new(bounds: &[(Point3, Point3)]) -> Bvh {
        let mut order: Vec<u32> = (0..bounds.len() as u32).collect();
        let mut nodes = Vec::with_capacity(2 * bounds.len() / LEAF + 2);
        Self::build(bounds, &mut order, 0, bounds.len(), &mut nodes);
        Bvh { nodes, order }
    }

    fn build(
        bounds: &[(Point3, Point3)],
        order: &mut [u32],
        start: usize,
        end: usize,
        nodes: &mut Vec<BvhNode>,
    ) -> u32 {
        let (mut lo, mut hi) = (
            Point3::splat(f64::INFINITY),
            Point3::splat(f64::NEG_INFINITY),
        );
        let (mut clo, mut chi) = (lo, hi);
        for &k in &order[start..end] {
            let (l, h) = bounds[k as usize];
            lo = lo.min(l);
            hi = hi.max(h);
            let c = (l + h) * 0.5;
            clo = clo.min(c);
            chi = chi.max(c);
        }
        let id = nodes.len() as u32;
        let count = end - start;
        nodes.push(BvhNode {
            lo,
            hi,
            first: start as u32,
            right: u32::MAX,
            count: count as u32,
        });
        if count <= LEAF {
            return id;
        }
        let ext = chi - clo;
        let axis = if ext.x >= ext.y && ext.x >= ext.z {
            0
        } else if ext.y >= ext.z {
            1
        } else {
            2
        };
        let key = |k: &u32| {
            let (l, h) = bounds[*k as usize];
            ((l + h) * 0.5)[axis]
        };
        let mid = start + count / 2;
        // Ties in the key fall back to the index: the same tree for any
        // thread count and platform.
        order[start..end]
            .select_nth_unstable_by(count / 2, |a, b| key(a).total_cmp(&key(b)).then(a.cmp(b)));
        let left = Self::build(bounds, order, start, mid, nodes);
        let right = Self::build(bounds, order, mid, end, nodes);
        let n = &mut nodes[id as usize];
        n.first = left;
        n.right = right;
        n.count = 0;
        id
    }

    /// Looks for the primitive of the tree nearest to the query, updating
    /// `best` when one beats it.
    fn nearest(&self, set: &PrimSet, q: &Query, best: &mut Best) {
        let mut stack: Vec<u32> = Vec::with_capacity(64);
        stack.push(0);
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n as usize];
            if box_gap(q.bounds, (node.lo, node.hi)) > best.d {
                continue;
            }
            if node.right == u32::MAX {
                let range = node.first as usize..(node.first + node.count) as usize;
                for &k in &self.order[range] {
                    let k = k as usize;
                    if box_gap(q.bounds, set.bounds[k]) > best.d {
                        continue;
                    }
                    // `a`'s primitive first, as the plain loop calls it.
                    let (p, qq, i, j) = if q.swapped {
                        let (p, qq) = closest(set.prims[k], q.prim);
                        (p, qq, k, q.index)
                    } else {
                        let (p, qq) = closest(q.prim, set.prims[k]);
                        (p, qq, q.index, k)
                    };
                    let d = p.distance(qq);
                    if best.beaten_by(d, i, j) {
                        *best = Best { d, i, j, p, q: qq };
                        // Nothing is nearer than touching: shapes that
                        // overlap are not searched exhaustively.
                        if d == 0.0 {
                            return;
                        }
                    }
                }
            } else {
                let (l, r) = (node.first, node.right);
                let gap = |c: u32| {
                    let c = &self.nodes[c as usize];
                    box_gap(q.bounds, (c.lo, c.hi))
                };
                // The nearer child is visited first.
                if gap(l) <= gap(r) {
                    stack.push(r);
                    stack.push(l);
                } else {
                    stack.push(l);
                    stack.push(r);
                }
            }
        }
    }
}

/// The primitives a tree was built over, with their bounds.
struct PrimSet<'a> {
    prims: &'a [Prim],
    bounds: &'a [(Point3, Point3)],
}

/// One primitive searching the tree.
struct Query {
    prim: Prim,
    bounds: (Point3, Point3),
    /// Its index in its own shape.
    index: usize,
    /// The query comes from `b` (the tree holds `a`'s primitives).
    swapped: bool,
}

/// The closest points of two shapes; `None` when either is empty.
///
/// Small shapes are compared pair by pair; large ones through a bounding
/// volume hierarchy over the larger shape, the smaller one's primitives
/// searched in parallel. The answer is the same for any thread count: of
/// several pairs at the same distance the first in `(a, b)` order wins.
pub fn min_distance(a: &Shape, b: &Shape) -> Option<Closest> {
    let (pa, pb) = (a.prims(), b.prims());
    if pa.is_empty() || pb.is_empty() {
        return None;
    }
    let ba: Vec<_> = pa.iter().map(Prim::bounds).collect();
    let bb: Vec<_> = pb.iter().map(Prim::bounds).collect();
    let best = if pa.len().saturating_mul(pb.len()) <= BRUTE_FORCE_PAIRS {
        let mut best = Best::NONE;
        for (i, x) in pa.iter().enumerate() {
            for (j, y) in pb.iter().enumerate() {
                if box_gap(ba[i], bb[j]) > best.d {
                    continue;
                }
                let (p, q) = closest(*x, *y);
                let d = p.distance(q);
                if best.beaten_by(d, i, j) {
                    best = Best { d, i, j, p, q };
                }
            }
        }
        best
    } else {
        // The tree goes over the larger shape, the smaller one queries it.
        let swapped = pa.len() > pb.len();
        let (tree_set, query_set) = if swapped {
            (
                PrimSet {
                    prims: &pa,
                    bounds: &ba,
                },
                PrimSet {
                    prims: &pb,
                    bounds: &bb,
                },
            )
        } else {
            (
                PrimSet {
                    prims: &pb,
                    bounds: &bb,
                },
                PrimSet {
                    prims: &pa,
                    bounds: &ba,
                },
            )
        };
        let tree = Bvh::new(tree_set.bounds);
        use rayon::prelude::*;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let chunk = 32;
        // The first chunk (in query order) that found shapes touching. When
        // the queries are `a`'s primitives a chunk after it cannot win
        // (the answer of a touching pair is the earliest by `a`'s order),
        // so it is skipped; which chunks are skipped depends on timing, the
        // answer does not.
        let first_touch = AtomicUsize::new(usize::MAX);
        (0..query_set.prims.len().div_ceil(chunk))
            .into_par_iter()
            .map(|c| {
                let mut best = Best::NONE;
                if !swapped && c > first_touch.load(Ordering::Relaxed) {
                    return best;
                }
                for qi in c * chunk..((c + 1) * chunk).min(query_set.prims.len()) {
                    if best.d == 0.0 {
                        first_touch.fetch_min(c, Ordering::Relaxed);
                        break;
                    }
                    let q = Query {
                        prim: query_set.prims[qi],
                        bounds: query_set.bounds[qi],
                        index: qi,
                        swapped,
                    };
                    tree.nearest(&tree_set, &q, &mut best);
                }
                if best.d == 0.0 {
                    first_touch.fetch_min(c, Ordering::Relaxed);
                }
                best
            })
            .reduce(|| Best::NONE, Best::merge)
    };
    (best.d.is_finite() && best.i != usize::MAX).then_some(Closest {
        distance: best.d,
        a: best.p,
        b: best.q,
    })
}

/// The pair-by-pair search the tree replaces: for tests.
#[cfg(test)]
fn min_distance_brute(a: &Shape, b: &Shape) -> Option<Closest> {
    let (pa, pb) = (a.prims(), b.prims());
    let mut best = Best::NONE;
    for (i, x) in pa.iter().enumerate() {
        for (j, y) in pb.iter().enumerate() {
            let (p, q) = closest(*x, *y);
            let d = p.distance(q);
            if best.beaten_by(d, i, j) {
                best = Best { d, i, j, p, q };
            }
        }
    }
    (best.i != usize::MAX).then_some(Closest {
        distance: best.d,
        a: best.p,
        b: best.q,
    })
}

/// A straight thing that angles can be measured from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Direction {
    /// A line along this direction.
    Line(Vec3),
    /// A plane with this normal.
    Plane(Vec3),
}

/// The angle between two directions in radians, from 0 to a quarter turn
/// (lines and planes have no sense): line-line and plane-plane between
/// their directions or normals, line-plane between the line and the plane.
pub fn angle_between(a: Direction, b: Direction) -> Option<f64> {
    let unit = |d: Direction| match d {
        Direction::Line(v) | Direction::Plane(v) => v.try_normalize(),
    };
    let (u, v) = (unit(a)?, unit(b)?);
    let between = u.dot(v).abs().clamp(0.0, 1.0).acos();
    Some(match (a, b) {
        (Direction::Line(_), Direction::Plane(_)) | (Direction::Plane(_), Direction::Line(_)) => {
            std::f64::consts::FRAC_PI_2 - between
        }
        _ => between,
    })
}

/// What one entity measures on its own (the fields that apply are set).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// What it is ("vertex", "line", "arc", "circle", "planar face", ...).
    pub kind: String,
    /// Position of a point or vertex.
    pub position: Option<Point3>,
    /// Length of a curve or edge.
    pub length: Option<f64>,
    /// Radius of a circular curve, edge or face.
    pub radius: Option<f64>,
    /// Centre of a circular curve, edge or face.
    pub center: Option<Point3>,
    /// Area of a face (or of a body's surface).
    pub area: Option<f64>,
    /// Length of a face's boundary.
    pub loop_length: Option<f64>,
    /// Volume of a body.
    pub volume: Option<f64>,
    /// For angles: a line's direction or a plane's normal.
    pub direction: Option<Direction>,
}

// ---------------------------------------------------------------------
// Exact refinement of a distance found on meshes
// ---------------------------------------------------------------------

/// How much of a body a refinement may move a point onto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Any face or edge of the body.
    Body,
    /// One face.
    Face(FaceId),
    /// One edge.
    Edge(EdgeId),
}

/// A body's exact geometry (its faces with their trims, its edge curves)
/// that a pair of closest points found on a coarse tessellation can be
/// moved onto: the mesh finds *where*, the surfaces say *how far*.
#[derive(Clone, Copy)]
pub struct Exact<'a> {
    /// The body.
    pub body: &'a Body,
    /// Its tessellation cache (the faces' parameter-space loops).
    pub cache: &'a TessCache,
    /// What may be snapped to.
    pub scope: Scope,
}

/// A face or an edge of a body.
#[derive(Clone, Copy, Debug)]
enum Target {
    Face(FaceId),
    Edge(EdgeId),
}

/// Parameter-space slack when deciding that a projected point is on a face.
const TRIM_EPS: f64 = 1e-4;

impl Exact<'_> {
    /// The point of face `f` nearest `from`, when it lies on the face.
    fn face_point(&self, f: FaceId, from: Point3) -> Option<Point3> {
        let face = self.body.faces.get(f)?;
        let (u, v) = face.surface.closest_point(from);
        let loops = self.cache.faces.get(&f)?;
        if loops.contains(cad_math::Vec2::new(u, v), TRIM_EPS) == UvContainment::Outside {
            return None;
        }
        Some(face.surface.eval(u, v))
    }

    fn edge_point(&self, e: EdgeId, from: Point3) -> Option<Point3> {
        let edge = self.body.edges.get(e)?;
        if edge.degenerate {
            return None;
        }
        Some(edge.curve.closest_point_in(from, edge.interval).1)
    }

    fn project(&self, t: Target, from: Point3) -> Option<Point3> {
        match t {
            Target::Face(f) => self.face_point(f, from),
            Target::Edge(e) => self.edge_point(e, from),
        }
    }

    /// The face or edge of the scope that the mesh point `p` lies on, to
    /// within `max_dev`.
    fn locate(&self, p: Point3, max_dev: f64) -> Option<Target> {
        let mut best: Option<(f64, Target)> = None;
        let mut take = |dev: f64, t: Target| {
            if dev <= max_dev && best.is_none_or(|(d, _)| dev < d) {
                best = Some((dev, t));
            }
        };
        let faces = |take: &mut dyn FnMut(f64, Target), only: Option<FaceId>| {
            for (f, _) in self.body.faces.iter() {
                if only.is_some_and(|o| o != f) {
                    continue;
                }
                if let Some(q) = self.face_point(f, p) {
                    take(q.distance(p), Target::Face(f));
                }
            }
        };
        let edges = |take: &mut dyn FnMut(f64, Target), only: Option<EdgeId>| {
            for (e, _) in self.body.edges.iter() {
                if only.is_some_and(|o| o != e) {
                    continue;
                }
                if let Some(q) = self.edge_point(e, p) {
                    take(q.distance(p), Target::Edge(e));
                }
            }
        };
        match self.scope {
            Scope::Body => {
                faces(&mut take, None);
                edges(&mut take, None);
            }
            Scope::Face(f) => faces(&mut take, Some(f)),
            Scope::Edge(e) => edges(&mut take, Some(e)),
        }
        best.map(|(_, t)| t)
    }
}

/// Moves the closest points `c` of two coarse meshes onto the exact faces
/// and edges they lie on (alternating projections, which only ever shorten
/// the distance), so the distance is that of the true surfaces rather than
/// of their tessellations. A side that is `None` (a vertex, a point, a
/// sketch curve) stays where it is. Touching or overlapping shapes
/// (distance 0) and points that cannot be placed on the exact geometry are
/// returned as they were. `max_dev` is the largest distance a mesh point
/// may lie from its surface (the tessellation chord, with some room).
pub fn refine(a: Option<&Exact>, b: Option<&Exact>, c: Closest, max_dev: f64) -> Closest {
    if c.distance <= 1e-9 || (a.is_none() && b.is_none()) {
        return c;
    }
    let ta = a.and_then(|e| e.locate(c.a, max_dev));
    let tb = b.and_then(|e| e.locate(c.b, max_dev));
    if (a.is_some() && ta.is_none()) || (b.is_some() && tb.is_none()) {
        return c;
    }
    let (mut p, mut q) = (c.a, c.b);
    for _ in 0..40 {
        let p2 = match (a, ta) {
            (Some(e), Some(t)) => e.project(t, q).unwrap_or(p),
            _ => p,
        };
        let q2 = match (b, tb) {
            (Some(e), Some(t)) => e.project(t, p2).unwrap_or(q),
            _ => q,
        };
        let moved = p2.distance(p).max(q2.distance(q));
        (p, q) = (p2, q2);
        if moved < 1e-12 {
            break;
        }
    }
    let distance = p.distance(q);
    // A refinement that wandered off (a second local minimum, a trim the
    // projection misjudged) is not trusted.
    if (distance - c.distance).abs() > 5.0 * max_dev {
        return c;
    }
    Closest {
        distance,
        a: p,
        b: q,
    }
}

/// A vertex.
pub fn vertex_info(body: &Body, v: VertexId) -> Info {
    Info {
        kind: "vertex".into(),
        position: Some(body.vertices[v].point),
        ..Info::default()
    }
}

/// An edge: its length, and the radius and centre of a circular one.
pub fn edge_info(body: &Body, e: EdgeId) -> Info {
    let edge = &body.edges[e];
    let mut info = Info {
        kind: "edge".into(),
        length: Some(edge.curve.length(edge.interval)),
        ..Info::default()
    };
    match &edge.curve {
        Curve3::Line(l) => {
            info.kind = "linear edge".into();
            info.direction = Some(Direction::Line(l.dir));
        }
        Curve3::Circle(c) => {
            info.kind = "circular edge".into();
            info.radius = Some(c.radius);
            info.center = Some(c.frame.origin);
        }
        _ => {}
    }
    info
}

/// The polyline of an edge from the body's mesh.
pub fn edge_shape(mesh: &BodyMesh, e: EdgeId) -> Shape {
    mesh.edges
        .iter()
        .find(|p| p.edge == e)
        .map(|p| Shape::polyline(&p.points))
        .unwrap_or_default()
}

/// The triangles of a face from the body's mesh.
pub fn face_shape(mesh: &BodyMesh, f: FaceId) -> Shape {
    let mut s = Shape::default();
    for m in mesh.faces.iter().filter(|m| m.face == Some(f)) {
        s.add_mesh(m);
    }
    s
}

/// Every triangle of a body.
pub fn body_shape(mesh: &BodyMesh) -> Shape {
    let mut s = Shape::default();
    for m in &mesh.faces {
        s.add_mesh(m);
    }
    s
}

/// A face: its area (from the mesh), the length of its boundary, and the
/// radius of a cylindrical or spherical face, the normal of a planar one
/// and the centre of a planar face bounded by one circle.
pub fn face_info(body: &Body, mesh: &BodyMesh, f: FaceId) -> Info {
    let face = &body.faces[f];
    let area: f64 = mesh
        .faces
        .iter()
        .filter(|m| m.face == Some(f))
        .flat_map(|m| {
            m.indices.as_chunks::<3>().0.iter().map(move |t| {
                let p = |i: u32| m.positions[i as usize];
                tri_area(p(t[0]), p(t[1]), p(t[2]))
            })
        })
        .sum();
    let mut loop_length = 0.0;
    let mut circles = Vec::new();
    for l in &face.loops {
        for c in &body.loops[*l].coedges {
            let edge = &body.edges[body.coedges[*c].edge];
            if edge.degenerate {
                continue;
            }
            loop_length += edge.curve.length(edge.interval);
            if let Curve3::Circle(circ) = &edge.curve {
                circles.push(*circ);
            }
        }
    }
    let mut info = Info {
        kind: "face".into(),
        area: Some(area),
        loop_length: Some(loop_length),
        ..Info::default()
    };
    match &face.surface {
        Surface::Plane(p) => {
            info.kind = "planar face".into();
            info.direction = Some(Direction::Plane(p.frame.z));
            if let [c] = circles.as_slice() {
                info.center = Some(c.frame.origin);
                info.radius = Some(c.radius);
            }
        }
        Surface::Cylinder(c) => {
            info.kind = "cylindrical face".into();
            info.radius = Some(c.radius);
            info.direction = Some(Direction::Line(c.frame.z));
        }
        Surface::Sphere(s) => {
            info.kind = "spherical face".into();
            info.radius = Some(s.radius);
            info.center = Some(s.frame.origin);
        }
        _ => {}
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::DVec3;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        DVec3::new(x, y, z)
    }

    #[test]
    fn closest_points_of_the_primitive_pairs() {
        let pt = Shape::point(p(0.0, 0.0, 5.0));
        let seg = Shape::polyline(&[p(-1.0, 2.0, 0.0), p(1.0, 2.0, 0.0)]);
        let tri = Shape {
            triangles: vec![[p(-5.0, -5.0, 0.0), p(5.0, -5.0, 0.0), p(0.0, 5.0, 0.0)]],
            ..Shape::default()
        };
        let c = min_distance(&pt, &tri).unwrap();
        assert!((c.distance - 5.0).abs() < 1e-12 && c.b.distance(p(0.0, 0.0, 0.0)) < 1e-12);
        let c = min_distance(&pt, &seg).unwrap();
        assert!((c.distance - (4.0f64 + 25.0).sqrt()).abs() < 1e-12);
        // A segment through the triangle touches it.
        let through = Shape::polyline(&[p(0.0, 0.0, -1.0), p(0.0, 0.0, 1.0)]);
        assert!(min_distance(&through, &tri).unwrap().distance < 1e-12);
        // Two skew segments.
        let a = Shape::polyline(&[p(0.0, 0.0, 0.0), p(10.0, 0.0, 0.0)]);
        let b = Shape::polyline(&[p(5.0, -5.0, 3.0), p(5.0, 5.0, 3.0)]);
        let c = min_distance(&a, &b).unwrap();
        assert!((c.distance - 3.0).abs() < 1e-12);
        assert!(c.a.distance(p(5.0, 0.0, 0.0)) < 1e-12);
        // Parallel triangles 2 apart.
        let up = Shape {
            triangles: vec![[p(-5.0, -5.0, 2.0), p(5.0, -5.0, 2.0), p(0.0, 5.0, 2.0)]],
            ..Shape::default()
        };
        assert!((min_distance(&tri, &up).unwrap().distance - 2.0).abs() < 1e-12);
        assert!(min_distance(&Shape::default(), &up).is_none());
    }

    #[test]
    fn pruning_finds_the_same_pair_as_brute_force() {
        // Two polylines of many segments.
        let a: Vec<Point3> = (0..200)
            .map(|i| {
                let t = i as f64 * 0.05;
                p(t.cos() * 10.0, t.sin() * 10.0, 0.0)
            })
            .collect();
        let b: Vec<Point3> = (0..150)
            .map(|i| p(-20.0 + i as f64 * 0.3, 15.0 - (i as f64 * 0.1).sin(), 1.0))
            .collect();
        let (sa, sb) = (Shape::polyline(&a), Shape::polyline(&b));
        let fast = min_distance(&sa, &sb).unwrap();
        let mut brute = f64::INFINITY;
        for x in &sa.segments {
            for y in &sb.segments {
                let (s, t) = segment_segment(x[0], x[1], y[0], y[1]);
                brute = brute.min(s.distance(t));
            }
        }
        assert!(
            (fast.distance - brute).abs() < 1e-12,
            "{} {brute}",
            fast.distance
        );
    }

    /// A cloud of small triangles around `centre`, from a fixed generator.
    fn cloud(n: usize, centre: Point3, seed: u64) -> Shape {
        let mut x = seed;
        let mut next = || {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((x >> 33) as f64) / (1u64 << 31) as f64
        };
        let mut s = Shape::default();
        for _ in 0..n {
            let c = centre
                + p(
                    next() * 40.0 - 20.0,
                    next() * 40.0 - 20.0,
                    next() * 40.0 - 20.0,
                );
            let tri = [0, 1, 2].map(|_| c + p(next(), next(), next()));
            s.triangles.push(tri);
        }
        for _ in 0..n / 4 {
            let c = centre
                + p(
                    next() * 40.0 - 20.0,
                    next() * 40.0 - 20.0,
                    next() * 40.0 - 20.0,
                );
            s.segments.push([c, c + p(next(), next(), next())]);
        }
        for _ in 0..n / 8 {
            s.points.push(
                centre
                    + p(
                        next() * 40.0 - 20.0,
                        next() * 40.0 - 20.0,
                        next() * 40.0 - 20.0,
                    ),
            );
        }
        s
    }

    #[test]
    fn the_tree_finds_the_brute_force_pair_for_every_shape_size() {
        for (na, nb, offset) in [
            (700, 900, 30.0),
            (900, 40, 25.0),
            (30, 1200, 60.0),
            (500, 500, 0.0),
            (1, 3000, 35.0),
        ] {
            let a = cloud(na, Point3::ZERO, 7);
            let b = cloud(nb, p(offset, 3.0, -2.0), 11);
            let fast = min_distance(&a, &b).unwrap();
            let slow = min_distance_brute(&a, &b).unwrap();
            // The same pair, not just the same distance.
            assert_eq!(fast.distance, slow.distance, "{na}x{nb}");
            // Shapes that touch may answer with any touching pair (the search
            // stops at the first); otherwise it is the same pair.
            if slow.distance > 0.0 {
                assert_eq!((fast.a, fast.b), (slow.a, slow.b), "{na}x{nb}");
            }
        }
    }

    #[test]
    fn the_answer_does_not_depend_on_the_thread_count() {
        let a = cloud(1500, Point3::ZERO, 3);
        let b = cloud(1800, p(10.0, 0.0, 0.0), 5);
        let run = |threads: usize| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| min_distance(&a, &b).unwrap())
        };
        let one = run(1);
        for t in [2, 3, 8] {
            assert_eq!(run(t), one, "{t} threads");
        }
    }

    #[test]
    fn ties_go_to_the_first_pair_in_order() {
        // Two parallel unit squares as 100 triangles each, 5 apart: every
        // overlapping pair is equally far; the first one listed wins.
        let grid = |z: f64| {
            let mut s = Shape::default();
            for i in 0..10 {
                for j in 0..10 {
                    let (x, y) = (i as f64, j as f64);
                    s.triangles
                        .push([p(x, y, z), p(x + 1.0, y, z), p(x, y + 1.0, z)]);
                }
            }
            s
        };
        let (a, b) = (grid(0.0), grid(5.0));
        let fast = min_distance(&a, &b).unwrap();
        let slow = min_distance_brute(&a, &b).unwrap();
        assert!((fast.distance - 5.0).abs() < 1e-12);
        assert_eq!((fast.a, fast.b), (slow.a, slow.b));
    }

    /// The distance between two bodies from their coarse meshes, refined
    /// onto the exact surfaces.
    fn refined(a: &Body, b: &Body) -> (f64, f64) {
        use crate::tess::tessellate_with_cache;
        let tol = cad_geom::TessTol {
            chord: 0.02,
            angle: 6f64.to_radians(),
            max_len: 0.0,
        };
        let (ma, ca) = tessellate_with_cache(a, &tol);
        let (mb, cb) = tessellate_with_cache(b, &tol);
        let c = min_distance(&body_shape(&ma), &body_shape(&mb)).unwrap();
        let ea = Exact {
            body: a,
            cache: &ca,
            scope: Scope::Body,
        };
        let eb = Exact {
            body: b,
            cache: &cb,
            scope: Scope::Body,
        };
        let r = refine(Some(&ea), Some(&eb), c, 0.05);
        (c.distance, r.distance)
    }

    #[test]
    fn the_exact_surfaces_give_the_distance_the_coarse_mesh_only_estimates() {
        use crate::primitives::{box_body, cylinder_body};
        use crate::section::tests::sphere_body;
        use cad_math::{Frame, Tolerance};
        let block = box_body(
            p(0.0, 0.0, 0.0),
            p(20.0, 20.0, 20.0),
            0,
            Tolerance::default(),
        )
        .unwrap();
        // A sphere 10 mm from the block's x = 20 face.
        let (mesh, exact) = refined(&block, &sphere_body(p(40.0, 10.0, 10.0), 10.0));
        assert!((exact - 10.0).abs() < 1e-9, "{exact} (mesh {mesh})");
        assert!(
            mesh >= exact - 1e-9,
            "a mesh sphere is never larger: {mesh} vs {exact}"
        );
        // A sphere whose nearest point (towards the block's corner) is not a
        // mesh vertex: the mesh is measurably off, the refinement is not.
        let (mesh, exact) = refined(&block, &sphere_body(p(30.0, 25.0, 25.0), 5.0));
        let want = 150f64.sqrt() - 5.0;
        assert!((exact - want).abs() < 1e-9, "{exact} vs {want}");
        assert!(mesh > want + 1e-5, "the mesh sphere is smaller: {mesh}");
        // A cylinder standing 15 mm away; two spheres 20 apart.
        let cyl = cylinder_body(
            Frame::IDENTITY.translated(p(40.0, 10.0, 0.0)),
            5.0,
            20.0,
            0,
            Tolerance::default(),
        )
        .unwrap();
        let (_, exact) = refined(&block, &cyl);
        assert!((exact - 15.0).abs() < 1e-9, "{exact}");
        let (_, exact) = refined(
            &sphere_body(p(0.0, 0.0, 0.0), 5.0),
            &sphere_body(p(30.0, 0.0, 0.0), 5.0),
        );
        assert!((exact - 20.0).abs() < 1e-9, "{exact}");
        // Touching and overlapping shapes are left alone (distance 0).
        let (mesh, exact) = refined(&block, &sphere_body(p(25.0, 10.0, 10.0), 10.0));
        assert_eq!((mesh, exact), (0.0, 0.0));
    }

    #[test]
    fn angles_between_lines_and_planes() {
        let deg = |a: Option<f64>| a.unwrap().to_degrees();
        let x = Direction::Line(Vec3::X);
        let diag = Direction::Line(Vec3::new(1.0, 1.0, 0.0));
        let floor = Direction::Plane(Vec3::Z);
        let wall = Direction::Plane(Vec3::new(-1.0, 0.0, 0.0));
        assert!((deg(angle_between(x, diag)) - 45.0).abs() < 1e-9);
        assert!((deg(angle_between(x, Direction::Line(-Vec3::X)))).abs() < 1e-6);
        assert!((deg(angle_between(floor, wall)) - 90.0).abs() < 1e-9);
        assert!(
            deg(angle_between(x, floor)).abs() < 1e-9,
            "a line in the plane"
        );
        assert!((deg(angle_between(x, wall)) - 90.0).abs() < 1e-9);
        assert!(angle_between(Direction::Line(Vec3::ZERO), x).is_none());
    }
}
