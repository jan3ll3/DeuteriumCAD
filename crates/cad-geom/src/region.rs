//! Planar region extraction from a set of curve pieces.
//!
//! The pieces form a planar graph (optionally split at their mutual
//! intersections first). Faces of the graph are traced by always turning
//! onto the next edge in clockwise order around each vertex, which yields
//! every bounded region as a counter-clockwise loop and every component's
//! outer boundary as a clockwise loop. Clockwise loops nested inside a
//! region become its holes. Used for sketch profiles and for splitting
//! B-rep faces in parameter space during booleans.

use crate::curve2::Curve2;
use crate::intersect2::{
    CircleCircle2, LineLine2, circle_circle, curve_curve, line_line, param_in, self_intersections,
};
use crate::tess::TessTol;
use cad_math::predicates::{point_in_polygon, polygon_area};
use cad_math::{Aabb2, Interval, Point2, Tolerance, Vec2};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;

/// A bounded piece of a planar curve with a caller-defined tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece2 {
    /// Curve.
    pub curve: Curve2,
    /// Parameter range.
    pub interval: Interval,
    /// Caller tag (e.g. source entity or edge index).
    pub tag: usize,
}

impl Piece2 {
    /// Feeds the piece's exact geometry (curve and interval, not the tag)
    /// to `h`: equal fingerprints mean the same curve piece, for caching.
    pub fn fingerprint<H: std::hash::Hasher>(&self, h: &mut H) {
        curve_fingerprint(&self.curve, self.interval, h);
    }

    /// [`Piece2::fingerprint`] as one number.
    pub fn fingerprint_u64(&self) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        self.fingerprint(&mut h);
        std::hash::Hasher::finish(&h)
    }
}

/// Feeds a curve's exact geometry over `interval` to `h` (see
/// [`Piece2::fingerprint`]).
pub fn curve_fingerprint<H: std::hash::Hasher>(curve: &Curve2, interval: Interval, h: &mut H) {
    {
        use std::hash::Hash;
        let mut f = |x: f64| x.to_bits().hash(h);
        f(interval.t0);
        f(interval.t1);
        match curve {
            Curve2::Line(l) => {
                0u8.hash(h);
                for x in [l.origin.x, l.origin.y, l.dir.x, l.dir.y] {
                    x.to_bits().hash(h);
                }
            }
            Curve2::Circle(c) => {
                1u8.hash(h);
                for x in [c.center.x, c.center.y, c.radius] {
                    x.to_bits().hash(h);
                }
                c.cw.hash(h);
            }
            Curve2::Ellipse(e) => {
                2u8.hash(h);
                for x in [e.center.x, e.center.y, e.xdir.x, e.xdir.y, e.a, e.b] {
                    x.to_bits().hash(h);
                }
            }
            Curve2::BSpline(n) => {
                3u8.hash(h);
                n.degree.hash(h);
                for k in &n.knots {
                    k.to_bits().hash(h);
                }
                for c in &n.ctrl {
                    for x in [c.x, c.y, c.z, c.w] {
                        x.to_bits().hash(h);
                    }
                }
            }
            Curve2::Polyline(p) => {
                4u8.hash(h);
                for q in &p.points {
                    q.x.to_bits().hash(h);
                    q.y.to_bits().hash(h);
                }
            }
        }
    }
}

/// Reference to a piece in traversal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegRef {
    /// Index into the piece list returned alongside the regions.
    pub piece: usize,
    /// Traverse from `t1` to `t0`?
    pub reversed: bool,
}

/// A closed region with holes.
#[derive(Clone, Debug, PartialEq)]
pub struct Region2 {
    /// Outer loop (counter-clockwise).
    pub outer: Vec<SegRef>,
    /// Holes (clockwise).
    pub holes: Vec<Vec<SegRef>>,
    /// Area (outer minus holes).
    pub area: f64,
    /// A point strictly inside the region.
    pub interior_point: Point2,
    /// Polygon approximation of the outer loop.
    pub outer_polygon: Vec<Point2>,
    /// Polygon approximations of the holes.
    pub hole_polygons: Vec<Vec<Point2>>,
}

impl Region2 {
    /// Does the region contain the point (polygon approximation)?
    pub fn contains(&self, p: Point2) -> bool {
        point_in_polygon(p, &self.outer_polygon)
            && !self.hole_polygons.iter().any(|h| point_in_polygon(p, h))
    }
}

/// Result of region extraction: the (possibly split) pieces and regions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Regions {
    /// Pieces after splitting at mutual intersections; `SegRef::piece`
    /// indexes this list.
    pub pieces: Vec<Piece2>,
    /// Regions sorted by decreasing area.
    pub regions: Vec<Region2>,
}

impl Regions {
    /// Start point of a segment in traversal order.
    pub fn seg_start(&self, s: SegRef) -> Point2 {
        let p = &self.pieces[s.piece];
        p.curve.eval(if s.reversed {
            p.interval.t1
        } else {
            p.interval.t0
        })
    }
    /// End point of a segment in traversal order.
    pub fn seg_end(&self, s: SegRef) -> Point2 {
        let p = &self.pieces[s.piece];
        p.curve.eval(if s.reversed {
            p.interval.t0
        } else {
            p.interval.t1
        })
    }
    /// Polyline of a segment in traversal order.
    pub fn seg_polyline(&self, s: SegRef, tess: &TessTol) -> Vec<Point2> {
        let p = &self.pieces[s.piece];
        let mut params = p.curve.tessellate(p.interval, tess);
        if s.reversed {
            params.reverse();
        }
        params.into_iter().map(|t| p.curve.eval(t)).collect()
    }
}

/// Options for [`extract_regions`].
#[derive(Clone, Copy, Debug)]
pub struct RegionOptions {
    /// Split pieces at their mutual intersections first.
    pub split_intersections: bool,
    /// Distance under which piece endpoints are considered the same vertex.
    pub merge_tol: f64,
    /// Tessellation used for polygon approximations.
    pub tess: TessTol,
}

impl Default for RegionOptions {
    fn default() -> Self {
        Self {
            split_intersections: true,
            merge_tol: 1e-6,
            tess: TessTol {
                chord: 0.01,
                angle: 10f64.to_radians(),
                max_len: 0.0,
            },
        }
    }
}

#[derive(Clone, Debug)]
struct HalfEdge {
    piece: usize,
    reversed: bool,
    from: usize,
    to: usize,
    angle: f64,
    curvature: f64,
}

/// Directions closer than this many radians are the same direction: the
/// curves are tangent there and are told apart by curvature. (Two curves that
/// leave a vertex 1e-6 rad apart are 1e-6 mm apart a millimetre away, below
/// the modelling tolerance.)
const DIRECTION_TIE: f64 = 1e-6;

/// Angular distance between two directions, in `[0, π]`.
fn angle_gap(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(TAU);
    d.min(TAU - d)
}

/// Orders the half-edges leaving a vertex counter-clockwise by direction.
/// Half-edges that leave in the same direction (tangent curves, including
/// directions that differ only by rounding or that straddle the ±π cut) are
/// ordered by curvature, the one that bends most to the left coming last.
fn order_around_vertex(list: &mut [usize], half: &[HalfEdge]) {
    let n = list.len();
    if n < 2 {
        return;
    }
    list.sort_by(|&a, &b| half[a].angle.total_cmp(&half[b].angle));
    let tied = |list: &[usize], i: usize| {
        angle_gap(half[list[i]].angle, half[list[(i + 1) % n]].angle) <= DIRECTION_TIE
    };
    let by_curvature = |&a: &usize, &b: &usize| half[a].curvature.total_cmp(&half[b].curvature);
    // Start at the beginning of a run of tied directions so that no run
    // wraps around the end of the list.
    let Some(start) = (0..n).find(|&i| !tied(list, (i + n - 1) % n)) else {
        list.sort_by(by_curvature);
        return;
    };
    list.rotate_left(start);
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j + 1 < n && tied(list, j) {
            j += 1;
        }
        if j > i {
            list[i..=j].sort_by(by_curvature);
        }
        i = j + 1;
    }
}

/// Extracts the bounded regions of the planar graph formed by the pieces.
pub fn extract_regions(input: &[Piece2], tol: &Tolerance, opts: &RegionOptions) -> Regions {
    let (pieces, loops) = arrangement(input, tol, opts);
    assign_regions(pieces, loops, opts)
}

/// A closed loop of an arrangement (a face boundary traced with the face on
/// its left): its pieces in order, a polygon of it and its signed area
/// (positive: an outer boundary, negative: a hole's).
#[derive(Clone, Debug, PartialEq)]
pub struct ArrLoop {
    /// The pieces in order.
    pub segs: Vec<SegRef>,
    /// Polygon approximation.
    pub poly: Vec<Point2>,
    /// Signed area of the polygon.
    pub area: f64,
}

impl ArrLoop {
    /// The same loop with its piece indices moved by `offset` (for joining
    /// the arrangements of separate groups of pieces).
    pub fn offset(mut self, offset: usize) -> ArrLoop {
        for s in &mut self.segs {
            s.piece += offset;
        }
        self
    }
}

/// The loops of the arrangement of `input`: the pieces (split at their
/// intersections when asked, coincident ones merged) and every closed loop
/// they form. Groups of pieces that do not touch can be arranged separately
/// and their results joined (see [`ArrLoop::offset`]) before
/// [`assign_regions`].
pub fn arrangement(
    input: &[Piece2],
    tol: &Tolerance,
    opts: &RegionOptions,
) -> (Vec<Piece2>, Vec<ArrLoop>) {
    let pieces = if opts.split_intersections {
        split_pieces(input, tol)
    } else {
        input.to_vec()
    };
    let pieces = merge_coincident(pieces, opts.merge_tol);
    let mut verts: Vec<Point2> = Vec::new();
    // The first vertex (in creation order) within the merge tolerance, found
    // through a grid of cells twice the tolerance.
    let vcell = (opts.merge_tol * 2.0).max(1e-12);
    let mut vgrid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut vertex_of = |p: Point2, verts: &mut Vec<Point2>| -> usize {
        let (kx, ky) = cell_of(p, vcell);
        let mut best: Option<usize> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = vgrid.get(&(kx + dx, ky + dy)) {
                    for &i in list {
                        if verts[i].distance(p) <= opts.merge_tol && best.is_none_or(|b| i < b) {
                            best = Some(i);
                        }
                    }
                }
            }
        }
        if let Some(i) = best {
            return i;
        }
        verts.push(p);
        vgrid.entry((kx, ky)).or_default().push(verts.len() - 1);
        verts.len() - 1
    };
    let mut half: Vec<HalfEdge> = Vec::new();
    for (pi, piece) in pieces.iter().enumerate() {
        let a = piece.curve.eval(piece.interval.t0);
        let b = piece.curve.eval(piece.interval.t1);
        let va = vertex_of(a, &mut verts);
        let vb = vertex_of(b, &mut verts);
        let ta = piece.curve.tangent(piece.interval.t0);
        let tb = -piece.curve.tangent(piece.interval.t1);
        let ka = curvature(&piece.curve, piece.interval.t0);
        let kb = -curvature(&piece.curve, piece.interval.t1);
        half.push(HalfEdge {
            piece: pi,
            reversed: false,
            from: va,
            to: vb,
            angle: ta.to_angle(),
            curvature: ka,
        });
        half.push(HalfEdge {
            piece: pi,
            reversed: true,
            from: vb,
            to: va,
            angle: tb.to_angle(),
            curvature: kb,
        });
    }
    if half.is_empty() {
        return (pieces, vec![]);
    }
    let mut outgoing: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, h) in half.iter().enumerate() {
        outgoing.entry(h.from).or_default().push(i);
    }
    for list in outgoing.values_mut() {
        order_around_vertex(list, &half);
    }
    let next_of = |h: usize| -> usize {
        let twin = h ^ 1;
        let list = &outgoing[&half[twin].from];
        let pos = list.iter().position(|&x| x == twin).unwrap();
        let next = list[(pos + list.len() - 1) % list.len()];
        debug_assert_eq!(half[h].to, half[next].from);
        next
    };
    let mut used = vec![false; half.len()];
    let mut loops: Vec<Vec<usize>> = Vec::new();
    for start in 0..half.len() {
        if used[start] {
            continue;
        }
        let mut cycle = Vec::new();
        let mut h = start;
        loop {
            if used[h] {
                break;
            }
            used[h] = true;
            cycle.push(h);
            h = next_of(h);
            if h == start {
                break;
            }
        }
        // Remove spurs (edge followed by its twin).
        loop {
            let n = cycle.len();
            let mut removed = false;
            for i in 0..n {
                let j = (i + 1) % n;
                if n >= 2 && cycle[i] ^ 1 == cycle[j] {
                    if i < j {
                        cycle.remove(j);
                        cycle.remove(i);
                    } else {
                        cycle.remove(i);
                        cycle.remove(j);
                    }
                    removed = true;
                    break;
                }
            }
            if !removed {
                break;
            }
        }
        if !cycle.is_empty() {
            loops.push(cycle);
        }
    }
    let tmp = Regions {
        pieces,
        regions: vec![],
    };
    let mut infos: Vec<ArrLoop> = Vec::new();
    for cycle in &loops {
        let segs: Vec<SegRef> = cycle
            .iter()
            .map(|&h| SegRef {
                piece: half[h].piece,
                reversed: half[h].reversed,
            })
            .collect();
        let poly = loop_polygon(&tmp, &segs, &opts.tess);
        if poly.len() < 3 {
            continue;
        }
        let area = polygon_area(&poly);
        if area.abs() <= opts.merge_tol * opts.merge_tol {
            continue;
        }
        infos.push(ArrLoop { segs, poly, area });
    }
    (tmp.pieces, infos)
}

#[cfg(test)]
thread_local! {
    /// Box tests `assign_regions` made on this thread (the tests count how
    /// the work grows with the number of loops).
    static BOX_TESTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The regions of an arrangement: every outer loop with the hole loops
/// directly inside it (see [`arrangement`]).
pub fn assign_regions(pieces: Vec<Piece2>, infos: Vec<ArrLoop>, opts: &RegionOptions) -> Regions {
    if infos.is_empty() {
        return Regions {
            pieces,
            regions: vec![],
        };
    }
    let tmp = Regions {
        pieces,
        regions: vec![],
    };

    // Boxes of the loops and the pieces each uses, so that only loops
    // whose boxes nest are compared (thousands of loops in imports).
    let boxes: Vec<Aabb2> = infos
        .iter()
        .map(|i| Aabb2::from_points(i.poly.iter().copied()))
        .collect();
    let piece_sets: Vec<std::collections::HashSet<usize>> = infos
        .iter()
        .map(|i| i.segs.iter().map(|s| s.piece).collect())
        .collect();
    let inside = |a: &Aabb2, b: &Aabb2| {
        #[cfg(test)]
        BOX_TESTS.with(|c| c.set(c.get() + 1));
        let e = opts.merge_tol;
        a.min.x >= b.min.x - e
            && a.min.y >= b.min.y - e
            && a.max.x <= b.max.x + e
            && a.max.y <= b.max.y + e
    };
    let mut regions = Vec::new();
    let ccw: Vec<usize> = (0..infos.len()).filter(|&i| infos[i].area > 0.0).collect();
    let cw: Vec<usize> = (0..infos.len()).filter(|&i| infos[i].area < 0.0).collect();
    // A loop inside a region's box starts between the box's left and right
    // edges: with the loops sorted by the left edge of their boxes, those
    // are one run, found by bisection, instead of every loop for every
    // region (a sketch of thousands of shapes has thousands of loops). The
    // run is put back in index order, so the outcome is the same as
    // testing every loop with `inside`, except for a loop whose box is
    // empty or not finite (no polygon points, or a NaN or infinite
    // coordinate: no real outline): such a loop is nobody's hole or inner
    // loop, while `inside` alone would have put an empty box inside every
    // region. (It still makes a region of its own if it runs
    // counter-clockwise, as before.)
    let usable = |b: &Aabb2| {
        b.min.x.is_finite()
            && b.min.y.is_finite()
            && b.max.x.is_finite()
            && b.max.y.is_finite()
            && b.min.x <= b.max.x
            && b.min.y <= b.max.y
    };
    let by_left = |list: &[usize]| -> Vec<(f64, usize)> {
        let mut v: Vec<(f64, usize)> = list
            .iter()
            .filter(|&&i| usable(&boxes[i]))
            .map(|&i| (boxes[i].min.x, i))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        v
    };
    let (ccw_x, cw_x) = (by_left(&ccw), by_left(&cw));
    let within = |sorted: &[(f64, usize)], b: &Aabb2| -> Vec<usize> {
        let e = opts.merge_tol;
        let lo = sorted.partition_point(|(x, _)| *x < b.min.x - e);
        let hi = sorted.partition_point(|(x, _)| *x <= b.max.x + e).max(lo);
        let mut v: Vec<usize> = sorted[lo..hi].iter().map(|(_, i)| *i).collect();
        v.sort_unstable();
        v
    };
    for &ri in &ccw {
        let region = &infos[ri];
        // The smaller outer loops inside this one (independent of the
        // hole, so found once per region).
        let inner: Vec<usize> = within(&ccw_x, &boxes[ri])
            .into_iter()
            .filter(|&oi| {
                oi != ri
                    && inside(&boxes[oi], &boxes[ri])
                    && infos[oi].area < region.area
                    && point_in_polygon(infos[oi].poly[0], &region.poly)
            })
            .collect();
        let mut holes = Vec::new();
        for hi in within(&cw_x, &boxes[ri]) {
            // A hole lies inside its region, so its box does too.
            if !inside(&boxes[hi], &boxes[ri]) {
                continue;
            }
            // A loop that shares a piece with the region is not its hole
            // (its own outline run the other way above all): cheap, so
            // first.
            if !piece_sets[hi].is_disjoint(&piece_sets[ri]) {
                continue;
            }
            let hole = &infos[hi];
            // A point of the hole's outline that is clear of the region's
            // outline: a loop that touches the region at vertices (the outer
            // boundary of overlapping shapes touches each overlap) must not
            // be judged by a vertex it shares with the region.
            let Some(sample) = boundary_sample(&hole.poly, &region.poly, opts.merge_tol) else {
                continue;
            };
            if !point_in_polygon(sample, &region.poly) {
                continue;
            }
            let nested = inner.iter().any(|&oi| {
                boxes[oi].contains(sample, opts.merge_tol)
                    && point_in_polygon(sample, &infos[oi].poly)
                    && piece_sets[oi].is_disjoint(&piece_sets[hi])
            });
            if nested {
                continue;
            }
            holes.push(hi);
        }
        // The holes' polygons were made with their loops.
        let hole_polygons: Vec<Vec<Point2>> =
            holes.iter().map(|&h| infos[h].poly.clone()).collect();
        let holes: Vec<Vec<SegRef>> = holes.iter().map(|&h| infos[h].segs.clone()).collect();
        let hole_area: f64 = hole_polygons.iter().map(|p| polygon_area(p).abs()).sum();
        let interior_point = interior_point(&region.poly, &hole_polygons);
        regions.push(Region2 {
            outer: region.segs.clone(),
            holes,
            area: region.area - hole_area,
            interior_point,
            outer_polygon: region.poly.clone(),
            hole_polygons,
        });
    }
    regions.sort_by(|a, b| b.area.total_cmp(&a.area));
    Regions {
        pieces: tmp.pieces,
        regions,
    }
}

/// Splits pieces at their mutual intersections.
pub fn split_pieces(input: &[Piece2], tol: &Tolerance) -> Vec<Piece2> {
    split_pieces_cached(input, tol, &mut SplitCache::default())
}

/// The cut parameters a pair of pieces gives each of them.
type PairCuts = Arc<(Vec<f64>, Vec<f64>)>;

/// The intersections of pairs of pieces from earlier calls of
/// [`split_pieces_cached`], by the fingerprints of the two pieces: when one
/// curve of a sketch changes, only the pairs it is part of are intersected
/// again. Keeps the pairs of the last call only.
#[derive(Clone, Debug, Default)]
pub struct SplitCache {
    pairs: HashMap<(u64, u64), PairCuts>,
    tol: Option<(u64, u64)>,
}

impl SplitCache {
    /// Number of cached pairs.
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// Is the cache empty?
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
}

/// [`split_pieces`], reusing the pair intersections of `cache` (exactly the
/// same result: a pair's cuts depend only on its two pieces).
pub fn split_pieces_cached(
    input: &[Piece2],
    tol: &Tolerance,
    cache: &mut SplitCache,
) -> Vec<Piece2> {
    let tol_key = (tol.linear.to_bits(), tol.angular.to_bits());
    if cache.tol != Some(tol_key) {
        cache.pairs.clear();
        cache.tol = Some(tol_key);
    }
    use rayon::prelude::*;
    let prints: Vec<u64> = input.par_iter().map(|p| p.fingerprint_u64()).collect();
    let mut cuts: Vec<Vec<f64>> = vec![Vec::new(); input.len()];
    // Sweep and prune: the boxes sorted by their left side; a pair is
    // tested only while the second box starts before the first one ends.
    let boxes: Vec<Aabb2> = input.iter().map(|g| g.curve.bbox(g.interval)).collect();
    let mut order: Vec<usize> = (0..input.len()).collect();
    order.sort_by(|a, b| boxes[*a].min.x.total_cmp(&boxes[*b].min.x).then(a.cmp(b)));
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (k, &a) in order.iter().enumerate() {
        for &b in &order[k + 1..] {
            if boxes[b].min.x > boxes[a].max.x + tol.linear {
                break;
            }
            if boxes[a].intersects(&boxes[b], tol.linear) {
                pairs.push((a.min(b), a.max(b)));
            }
        }
    }
    // A spline may cross itself (a figure-8 drawn as one closed spline):
    // the pair of a piece with itself.
    for (i, g) in input.iter().enumerate() {
        if matches!(g.curve, Curve2::BSpline(_)) {
            pairs.push((i, i));
        }
    }
    pairs.sort_unstable();
    // The pairs are independent: intersect the new ones in parallel, then
    // record the cuts in pair order (the result does not depend on the
    // threads or on the cache).
    let found: Vec<((u64, u64), PairCuts)> = pairs
        .par_iter()
        .map(|&(i, j)| {
            let key = (prints[i], prints[j]);
            if let Some(hit) = cache.pairs.get(&key) {
                return (key, hit.clone());
            }
            let (ga, gb) = (&input[i], &input[j]);
            let (mut ci, mut cj) = (Vec::new(), Vec::new());
            if i == j {
                for hit in self_intersections(&ga.curve, ga.interval, tol) {
                    ci.push(hit.ta);
                    ci.push(hit.tb);
                }
                return (key, Arc::new((ci, cj)));
            }
            for hit in curve_curve(&ga.curve, ga.interval, &gb.curve, gb.interval, tol) {
                ci.push(hit.ta);
                cj.push(hit.tb);
            }
            // Pieces along the same curve have no isolated intersections:
            // they overlap along an interval (or not at all). Cutting each at
            // the other's ends makes the overlap a piece of its own on both,
            // which `extract_regions` then merges into one edge.
            if same_curve(ga, gb, tol) {
                ci.extend(end_params_on(gb, ga, tol));
                cj.extend(end_params_on(ga, gb, tol));
            }
            (key, Arc::new((ci, cj)))
        })
        .collect();
    let mut kept: HashMap<(u64, u64), Arc<(Vec<f64>, Vec<f64>)>> =
        HashMap::with_capacity(found.len());
    for (&(i, j), (key, hit)) in pairs.iter().zip(found) {
        cuts[i].extend(hit.0.iter().copied());
        if i != j {
            cuts[j].extend(hit.1.iter().copied());
        }
        kept.insert(key, hit);
    }
    cache.pairs = kept;
    let mut out = Vec::new();
    for (i, g) in input.iter().enumerate() {
        let mut ts = cuts[i].clone();
        ts.push(g.interval.t0);
        ts.push(g.interval.t1);
        ts.sort_by(|a, b| a.total_cmp(b));
        ts.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * g.interval.length().max(1.0));
        let full_period = g
            .curve
            .period()
            .is_some_and(|p| (g.interval.length() - p).abs() < 1e-9);
        if full_period && ts.len() == 2 {
            out.push(g.clone());
            continue;
        }
        for w in ts.windows(2) {
            let iv = Interval::raw(w[0], w[1]);
            let chord = g.curve.eval(iv.t0).distance(g.curve.eval(iv.t1));
            if chord > tol.linear || g.curve.length(iv) > tol.linear {
                // A piece that closes on itself with a corner (a lobe of
                // a figure-8 between the crossing's two parameters, a
                // closed control point spline) goes in as two halves, so
                // that the corner is a vertex between two edges and not
                // the seam of one face.
                let corner_ring = chord <= tol.linear && {
                    let (d0, d1) = (g.curve.tangent(iv.t0), g.curve.tangent(iv.t1));
                    d0.dot(d1) < tol.angular.cos()
                };
                if corner_ring {
                    let m = iv.mid();
                    for half in [Interval::raw(iv.t0, m), Interval::raw(m, iv.t1)] {
                        out.push(Piece2 {
                            curve: g.curve.clone(),
                            interval: half,
                            tag: g.tag,
                        });
                    }
                    continue;
                }
                out.push(Piece2 {
                    curve: g.curve.clone(),
                    interval: iv,
                    tag: g.tag,
                });
            }
        }
    }
    out
}

/// Do the two pieces lie on the same curve (collinear lines, arcs of one
/// circle, pieces of one ellipse or spline)?
fn same_curve(a: &Piece2, b: &Piece2, tol: &Tolerance) -> bool {
    match (&a.curve, &b.curve) {
        (Curve2::Line(la), Curve2::Line(lb)) => line_line(la, lb, tol) == LineLine2::Coincident,
        (Curve2::Circle(ca), Curve2::Circle(cb)) => {
            circle_circle(ca, cb, tol) == CircleCircle2::Coincident
        }
        (Curve2::Line(_) | Curve2::Circle(_), _) | (_, Curve2::Line(_) | Curve2::Circle(_)) => {
            false
        }
        // Curves without a closed-form test: one piece runs along the other
        // when its samples all lie on it (checked both ways so that the
        // shorter piece may stick out of the longer one's domain).
        _ => {
            let on = |p: &Piece2, q: &Piece2| {
                p.interval.samples(5).all(|t| {
                    let x = p.curve.eval(t);
                    q.curve.closest_point(x).1.distance(x) <= tol.linear
                })
            };
            on(a, b) || on(b, a)
        }
    }
}

/// Parameters on `onto` of the ends of `piece` that lie on `onto` within its
/// interval.
fn end_params_on(piece: &Piece2, onto: &Piece2, tol: &Tolerance) -> Vec<f64> {
    [piece.interval.t0, piece.interval.t1]
        .into_iter()
        .filter_map(|t| {
            let p = piece.curve.eval(t);
            let (s, q) = onto.curve.closest_point(p);
            (q.distance(p) <= tol.linear)
                .then(|| param_in(&onto.curve, onto.interval, s))
                .flatten()
        })
        .collect()
}

/// Do the two pieces trace the same curve segment (in either direction)?
fn coincident(a: &Piece2, b: &Piece2, eps: f64) -> bool {
    let (a0, a1) = (a.curve.eval(a.interval.t0), a.curve.eval(a.interval.t1));
    let (b0, b1) = (b.curve.eval(b.interval.t0), b.curve.eval(b.interval.t1));
    let same_ends = (a0.distance(b0) <= eps && a1.distance(b1) <= eps)
        || (a0.distance(b1) <= eps && a1.distance(b0) <= eps);
    if !same_ends {
        return false;
    }
    // Interior samples of `b` on `a`, within `a`'s interval (the arcs on
    // either side of the same two points of a circle share the ends).
    [0.25, 0.5, 0.75].into_iter().all(|f| {
        let p = b.curve.eval(b.interval.lerp(f));
        let (t, q) = a.curve.closest_point(p);
        q.distance(p) <= eps && param_in(&a.curve, a.interval, t).is_some()
    })
}

/// Drops every piece that traces the same curve segment as an earlier one, so
/// that a curve drawn over another (or a duplicated side of two touching
/// shapes) gives one edge of the arrangement instead of two half-edge pairs
/// in the same direction, which would break the face tracing.
fn merge_coincident(pieces: Vec<Piece2>, eps: f64) -> Vec<Piece2> {
    let mut out: Vec<Piece2> = Vec::with_capacity(pieces.len());
    // Kept pieces by the cell of their start; a coincident piece starts or
    // ends within `eps` of that start.
    let cell = (eps * 2.0).max(1e-12);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for p in pieces {
        let ends = [p.curve.eval(p.interval.t0), p.curve.eval(p.interval.t1)];
        let mut dup = false;
        'search: for e in ends {
            let (kx, ky) = cell_of(e, cell);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(list) = grid.get(&(kx + dx, ky + dy))
                        && list.iter().any(|&q| coincident(&out[q], &p, eps))
                    {
                        dup = true;
                        break 'search;
                    }
                }
            }
        }
        if !dup {
            grid.entry(cell_of(ends[0], cell))
                .or_default()
                .push(out.len());
            out.push(p);
        }
    }
    out
}

/// The grid cell of `p` for cells of size `cell`.
fn cell_of(p: Point2, cell: f64) -> (i64, i64) {
    ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64)
}

/// Polygon approximation of a loop of segments.
pub fn loop_polygon(r: &Regions, segs: &[SegRef], tess: &TessTol) -> Vec<Point2> {
    let mut poly: Vec<Point2> = Vec::new();
    for &s in segs {
        let pts = r.seg_polyline(s, tess);
        for (i, p) in pts.into_iter().enumerate() {
            if i == 0 && !poly.is_empty() {
                continue;
            }
            poly.push(p);
        }
    }
    if poly.len() > 1 && poly[0].distance(*poly.last().unwrap()) < 1e-9 {
        poly.pop();
    }
    poly
}

fn curvature(c: &Curve2, t: f64) -> f64 {
    let signed = |d1: Vec2, d2: Vec2| {
        let l = d1.length();
        if l < 1e-300 {
            0.0
        } else {
            d1.perp_dot(d2) / (l * l * l)
        }
    };
    match c {
        Curve2::Circle(ci) => ci.sign() / ci.radius.max(1e-300),
        Curve2::Line(_) => 0.0,
        Curve2::Ellipse(e) => {
            let d2 = e.xdir * (-e.a * t.cos()) + e.xdir.perp() * (-e.sign() * e.b * t.sin());
            signed(c.deriv(t), d2)
        }
        // Exact, also at the ends of the domain (a central difference would
        // be clamped there and halve the curvature).
        Curve2::BSpline(n) => {
            let d = n.derivs(t, 2);
            signed(Vec2::new(d[1].x, d[1].y), Vec2::new(d[2].x, d[2].y))
        }
        _ => {
            let h = 1e-5;
            let d1 = c.deriv(t);
            let d2 = (c.deriv(t + h) - c.deriv(t - h)) / (2.0 * h);
            let l = d1.length();
            if l < 1e-300 {
                0.0
            } else {
                d1.perp_dot(d2) / (l * l * l)
            }
        }
    }
}

/// Finds a point inside the polygon (outside holes).
pub fn interior_point(poly: &[Point2], holes: &[Vec<Point2>]) -> Point2 {
    let inside =
        |p: Point2| point_in_polygon(p, poly) && !holes.iter().any(|h| point_in_polygon(p, h));
    let n = poly.len();
    let centroid = poly.iter().fold(Vec2::ZERO, |a, p| a + *p) / n.max(1) as f64;
    if inside(centroid) && min_edge_distance(centroid, poly) > 1e-9 {
        return centroid;
    }
    let bb = Aabb2::from_points(poly.iter().copied());
    // Scanlines: the middle of the widest stretch inside (outline and holes
    // crossed by a few horizontal lines), O(n log n) however wiggly the
    // outline is.
    if let Some(p) = scanline_point(poly, holes, &bb)
        && inside(p)
    {
        return p;
    }
    for i in 1..30 {
        for j in 1..30 {
            let p = bb.min + bb.size() * Vec2::new(i as f64 / 30.0, j as f64 / 30.0);
            if inside(p) {
                return p;
            }
        }
    }
    centroid
}

/// The middle of the widest inside stretch of a few horizontal lines across
/// the region (between consecutive crossings of its outline and holes,
/// even-odd).
fn scanline_point(poly: &[Point2], holes: &[Vec<Point2>], bb: &Aabb2) -> Option<Point2> {
    let mut best: Option<(f64, Point2)> = None;
    let h = bb.max.y - bb.min.y;
    if h.is_nan() || h <= 0.0 {
        return None;
    }
    for k in [0.5, 0.25, 0.75, 0.375, 0.625, 0.125, 0.875] {
        // Off the exact fraction, so the line rarely passes a vertex.
        let y = bb.min.y + h * (k + 1.234_567e-4);
        let mut xs: Vec<f64> = Vec::new();
        for ring in std::iter::once(poly).chain(holes.iter().map(|h| h.as_slice())) {
            let n = ring.len();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                if (a.y <= y) != (b.y <= y) {
                    xs.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        for w in xs.as_chunks::<2>().0 {
            let width = w[1] - w[0];
            if best.is_none_or(|(bw, _)| width > bw) {
                best = Some((width, Point2::new((w[0] + w[1]) * 0.5, y)));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// A point on the outline of `poly` (the midpoint of one of its edges) that
/// lies farther than `eps` from the outline of `other`.
fn boundary_sample(poly: &[Point2], other: &[Point2], eps: f64) -> Option<Point2> {
    let n = poly.len();
    (0..n)
        .map(|i| (poly[i] + poly[(i + 1) % n]) * 0.5)
        .find(|m| min_edge_distance(*m, other) > eps)
}

fn min_edge_distance(p: Point2, poly: &[Point2]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let d = b - a;
        let l2 = d.length_squared();
        let s = if l2 == 0.0 {
            0.0
        } else {
            ((p - a).dot(d) / l2).clamp(0.0, 1.0)
        };
        best = best.min((a + d * s).distance(p));
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve2::{Circle2, Ellipse2};
    use std::f64::consts::{PI, TAU};

    /// The sweep of `assign_regions` compares a region only with the loops
    /// whose boxes start inside its box's x range: for a row of separate
    /// squares with a hole each, the box tests grow linearly with the
    /// number of squares (every loop against every region would be
    /// quadratic: 2n² tests), and every square still gets its own hole.
    #[test]
    fn region_assignment_box_tests_grow_linearly_along_a_row() {
        let run = |n: usize| -> usize {
            let sq = |x: f64, y: f64, w: f64, cw: bool| -> Vec<Point2> {
                let mut v = vec![
                    Point2::new(x, y),
                    Point2::new(x + w, y),
                    Point2::new(x + w, y + w),
                    Point2::new(x, y + w),
                ];
                if cw {
                    v.reverse();
                }
                v
            };
            let mut infos = Vec::new();
            for i in 0..n {
                let x = 3.0 * i as f64;
                for (k, (poly, area)) in [
                    (sq(x, 0.0, 2.0, false), 4.0),
                    (sq(x + 0.5, 0.5, 1.0, true), -1.0),
                ]
                .into_iter()
                .enumerate()
                {
                    infos.push(ArrLoop {
                        segs: vec![SegRef {
                            piece: 2 * i + k,
                            reversed: false,
                        }],
                        poly,
                        area,
                    });
                }
            }
            let pieces: Vec<Piece2> = (0..2 * n)
                .map(|i| segment(Vec2::ZERO, Vec2::X, i))
                .collect();
            BOX_TESTS.with(|c| c.set(0));
            let r = assign_regions(pieces, infos, &RegionOptions::default());
            assert_eq!(r.regions.len(), n);
            for (i, g) in r.regions.iter().enumerate() {
                assert_eq!(g.holes.len(), 1, "square {i}");
                assert_eq!(g.holes[0][0].piece, 2 * i + 1, "square {i}");
                assert!((g.area - 3.0).abs() < 1e-12);
            }
            BOX_TESTS.with(|c| c.get())
        };
        let (small, big) = (run(50), run(200));
        assert!(
            big <= 5 * small,
            "{small} tests for 50 squares, {big} for 200"
        );
        assert!(big < 2 * 200 * 200 / 20, "{big} tests for 200 squares");
    }

    /// Loops whose boxes are empty or not finite are nobody's hole: the
    /// sweep of `assign_regions` and its box test agree on them (an empty
    /// box would pass the box test against every region).
    #[test]
    fn loops_with_an_empty_or_non_finite_box_are_no_holes() {
        let sq = |a: f64, b: f64| -> Vec<Point2> {
            vec![
                Point2::new(a, a),
                Point2::new(b, a),
                Point2::new(b, b),
                Point2::new(a, b),
            ]
        };
        let lp = |piece: usize, poly: Vec<Point2>, area: f64| ArrLoop {
            segs: vec![SegRef {
                piece,
                reversed: false,
            }],
            poly,
            area,
        };
        let pieces: Vec<Piece2> = (0..5).map(|i| segment(Vec2::ZERO, Vec2::X, i)).collect();
        let mut hole = sq(2.0, 4.0);
        hole.reverse();
        let infos = vec![
            lp(0, sq(0.0, 10.0), 100.0),
            lp(1, hole, -4.0),
            // No points: an empty box.
            lp(2, vec![], -1.0),
            // A NaN and an infinite coordinate.
            lp(
                3,
                vec![Point2::new(f64::NAN, 1.0), Point2::new(2.0, 2.0)],
                -1.0,
            ),
            lp(
                4,
                vec![Point2::new(1.0, 1.0), Point2::new(f64::INFINITY, 2.0)],
                -1.0,
            ),
        ];
        let r = assign_regions(pieces, infos, &RegionOptions::default());
        assert_eq!(r.regions.len(), 1);
        let holes: Vec<usize> = r.regions[0].holes.iter().map(|h| h[0].piece).collect();
        assert_eq!(holes, vec![1], "only the real hole");
        assert!((r.regions[0].area - 96.0).abs() < 1e-9);
    }

    /// An ellipse and a circle that cross at two points: the outer boundary
    /// of the pair starts at a vertex shared with the overlap, which used to
    /// make it a "hole" of the overlap region (negative area).
    #[test]
    fn overlapping_ellipse_and_circle_make_three_plain_regions() {
        let pieces = vec![
            Piece2 {
                curve: Curve2::Ellipse(Ellipse2 {
                    center: Vec2::ZERO,
                    xdir: Vec2::X,
                    a: 5.0,
                    b: 3.0,
                    cw: false,
                }),
                interval: Interval::raw(0.0, TAU),
                tag: 0,
            },
            Piece2 {
                curve: Curve2::circle(Vec2::new(4.0, 0.0), 3.0),
                interval: Interval::raw(0.0, TAU),
                tag: 1,
            },
        ];
        let opts = RegionOptions {
            merge_tol: 1e-6,
            ..Default::default()
        };
        let r = extract_regions(&pieces, &Tolerance::default(), &opts);
        assert_eq!(r.regions.len(), 3);
        assert!(r.regions.iter().all(|g| g.holes.is_empty() && g.area > 0.0));
        let mut areas: Vec<f64> = r.regions.iter().map(|g| g.area).collect();
        areas.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let (circle_only, lens, ellipse_only) = (areas[0], areas[1], areas[2]);
        assert!((ellipse_only + lens - PI * 15.0).abs() < 0.25, "{areas:?}");
        assert!((circle_only + lens - PI * 9.0).abs() < 0.25, "{areas:?}");
        // A genuine hole is still found: a circle inside a larger one.
        let nested = vec![
            Piece2 {
                curve: Curve2::Circle(Circle2::new(Vec2::ZERO, 5.0)),
                interval: Interval::raw(0.0, TAU),
                tag: 0,
            },
            Piece2 {
                curve: Curve2::Circle(Circle2::new(Vec2::new(1.0, 0.0), 1.0)),
                interval: Interval::raw(0.0, TAU),
                tag: 1,
            },
        ];
        let r = extract_regions(&nested, &Tolerance::default(), &opts);
        assert_eq!(r.regions.len(), 2);
        assert_eq!(r.regions[0].holes.len(), 1);
        assert!((r.regions[0].area - (PI * 25.0 - PI)).abs() < 0.6);
    }

    fn segment(a: Vec2, b: Vec2, tag: usize) -> Piece2 {
        Piece2 {
            curve: Curve2::line_through(a, b).unwrap(),
            interval: Interval::raw(0.0, a.distance(b)),
            tag,
        }
    }

    fn square(lo: f64, hi: f64) -> Vec<Piece2> {
        let (a, b, c, d) = (
            Vec2::new(lo, lo),
            Vec2::new(hi, lo),
            Vec2::new(hi, hi),
            Vec2::new(lo, hi),
        );
        vec![
            segment(a, b, 0),
            segment(b, c, 1),
            segment(c, d, 2),
            segment(d, a, 3),
        ]
    }

    fn circle_piece(center: Vec2, radius: f64, tag: usize) -> Piece2 {
        Piece2 {
            curve: Curve2::Circle(Circle2::new(center, radius)),
            interval: Interval::raw(0.0, TAU),
            tag,
        }
    }

    fn region_areas(pieces: &[Piece2]) -> Vec<f64> {
        let opts = RegionOptions {
            merge_tol: 1e-5,
            ..Default::default()
        };
        let r = extract_regions(pieces, &Tolerance::default(), &opts);
        assert!(r.regions.iter().all(|g| g.holes.is_empty() && g.area > 0.0));
        let mut areas: Vec<f64> = r.regions.iter().map(|g| g.area).collect();
        areas.sort_by(|a, b| a.total_cmp(b));
        areas
    }

    /// Curves that touch tangentially leave a vertex in the same direction up
    /// to rounding (and the directions can straddle the ±π cut), so the order
    /// around the vertex has to come from the curvature.
    #[test]
    fn tangent_circles_and_sides_split_into_the_right_regions() {
        let disc = PI * 25.0;
        // Circle inscribed in a square: the disc and four corners.
        let mut pieces = square(-5.0, 5.0);
        pieces.push(circle_piece(Vec2::ZERO, 5.0, 4));
        let areas = region_areas(&pieces);
        assert_eq!(areas.len(), 5, "{areas:?}");
        for corner in &areas[..4] {
            assert!((corner - (100.0 - disc) / 4.0).abs() < 0.1, "{areas:?}");
        }
        assert!((areas[4] - disc).abs() < 0.3, "{areas:?}");
        // Circle tangent to one side: the disc and the rest.
        let mut pieces = square(0.0, 10.0);
        pieces.push(circle_piece(Vec2::new(5.0, 2.0), 2.0, 4));
        let areas = region_areas(&pieces);
        assert_eq!(areas.len(), 2, "{areas:?}");
        assert!((areas[0] - PI * 4.0).abs() < 0.1 && (areas[1] - (100.0 - PI * 4.0)).abs() < 0.2);
        // Circle tangent to two sides: the disc, the corner between them, the rest.
        let mut pieces = square(0.0, 10.0);
        pieces.push(circle_piece(Vec2::new(3.0, 3.0), 3.0, 4));
        let areas = region_areas(&pieces);
        assert_eq!(areas.len(), 3, "{areas:?}");
        let corner = 9.0 - PI * 9.0 / 4.0;
        assert!((areas[0] - corner).abs() < 0.05, "{areas:?}");
        assert!((areas[1] - PI * 9.0).abs() < 0.2, "{areas:?}");
        // Externally and internally tangent circles.
        let areas = region_areas(&[
            circle_piece(Vec2::ZERO, 3.0, 0),
            circle_piece(Vec2::new(6.0, 0.0), 3.0, 1),
        ]);
        assert_eq!(areas.len(), 2, "{areas:?}");
        let areas = region_areas(&[
            circle_piece(Vec2::ZERO, 5.0, 0),
            circle_piece(Vec2::new(2.0, 0.0), 3.0, 1),
        ]);
        assert_eq!(areas.len(), 2, "{areas:?}");
        assert!((areas[0] - PI * 9.0).abs() < 0.2 && (areas[1] - PI * 16.0).abs() < 0.3);
        // A circle inscribed in a triangle that is not axis aligned.
        let (c, r) = (Vec2::new(2.0, 1.0), 4.0);
        let touch = |t: f64| (c + Vec2::from_angle(t) * r, Vec2::from_angle(t + PI / 2.0));
        let hit = |(p0, d0): (Vec2, Vec2), (p1, d1): (Vec2, Vec2)| {
            p0 + d0 * ((p1 - p0).perp_dot(d1) / d0.perp_dot(d1))
        };
        let (t0, t1, t2) = (touch(0.5), touch(2.3), touch(4.4));
        let (v01, v12, v20) = (hit(t0, t1), hit(t1, t2), hit(t2, t0));
        let pieces = vec![
            segment(v01, v12, 0),
            segment(v12, v20, 1),
            segment(v20, v01, 2),
            circle_piece(c, r, 3),
        ];
        let areas = region_areas(&pieces);
        assert_eq!(areas.len(), 4, "{areas:?}");
        let triangle = 0.5 * (v12 - v01).perp_dot(v20 - v01).abs();
        assert!(
            (areas.iter().sum::<f64>() - triangle).abs() < 0.3,
            "{areas:?} {triangle}"
        );
    }

    /// Directions that differ by rounding, also across the ±π cut, are ties.
    #[test]
    fn near_equal_directions_are_ordered_by_curvature() {
        let half = |angle: f64, curvature: f64| HalfEdge {
            piece: 0,
            reversed: false,
            from: 0,
            to: 0,
            angle,
            curvature,
        };
        // Three tangent half-edges straddling the cut (π and -π + 1e-15) plus
        // one pointing the other way; the curvature order must hold.
        let edges = vec![
            half(PI, 0.0),
            half(-PI + 1e-15, 0.5),
            half(PI - 1e-15, -0.5),
            half(0.0, 0.0),
        ];
        let mut list = vec![0, 1, 2, 3];
        order_around_vertex(&mut list, &edges);
        // Cyclically: the opposite edge, then ascending curvature -0.5, 0, 0.5.
        let pos = |e: usize| list.iter().position(|&x| x == e).unwrap();
        let ring = |a: usize, b: usize| (pos(b) + 4 - pos(a)) % 4;
        assert_eq!(ring(2, 0), 1, "{list:?}");
        assert_eq!(ring(0, 1), 1, "{list:?}");
        assert_eq!(ring(1, 3), 1, "{list:?}");
        // Two edges leaving in the same direction.
        let edges = vec![half(1.0, 0.3), half(1.0 + 1e-12, -0.3)];
        let mut list = vec![0, 1];
        order_around_vertex(&mut list, &edges);
        assert_eq!(list, vec![1, 0]);
    }
}
