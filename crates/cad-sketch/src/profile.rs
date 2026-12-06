//! Closed-profile (region) extraction from a sketch, built on the generic
//! planar region extraction of `cad_geom::region`.

use crate::entity::{EntityId, Sketch};
use cad_geom::curve2::Ellipse2;
use cad_geom::region::{Piece2, RegionOptions, Regions, SegRef};
use cad_geom::{Curve2, Nurbs, TessTol};
use cad_math::{DVec4, Interval, Point2, Tolerance};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

/// A piece of a sketch curve bounding a profile, oriented along the loop.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileSegment {
    /// Source entity.
    pub entity: EntityId,
    /// Curve geometry.
    pub curve: Curve2,
    /// Parameter range on the curve.
    pub interval: Interval,
    /// Traverse from `interval.t1` to `t0`?
    pub reversed: bool,
}

impl ProfileSegment {
    /// Start point in traversal order.
    pub fn start(&self) -> Point2 {
        self.curve.eval(if self.reversed {
            self.interval.t1
        } else {
            self.interval.t0
        })
    }
    /// End point in traversal order.
    pub fn end(&self) -> Point2 {
        self.curve.eval(if self.reversed {
            self.interval.t0
        } else {
            self.interval.t1
        })
    }
    /// Sample points in traversal order.
    pub fn polyline(&self, tol: &TessTol) -> Vec<Point2> {
        let mut params = self.curve.tessellate(self.interval, tol);
        if self.reversed {
            params.reverse();
        }
        params.into_iter().map(|t| self.curve.eval(t)).collect()
    }
    /// Is the segment traversed counter-clockwise about the circle centre
    /// (for circular pieces)?
    pub fn is_ccw_arc(&self) -> Option<bool> {
        match &self.curve {
            Curve2::Circle(c) => Some(!c.cw != self.reversed),
            _ => None,
        }
    }
}

/// A closed region: an outer loop (counter-clockwise) and holes
/// (clockwise).
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// Outer boundary.
    pub outer: Vec<ProfileSegment>,
    /// Holes.
    pub holes: Vec<Vec<ProfileSegment>>,
    /// Area (outer minus holes), integrated over the exact curves (see
    /// [`loop_area`]), not over the polygons that approximate them.
    pub area: f64,
    /// A point strictly inside the region.
    pub interior_point: Point2,
    outer_polygon: Vec<Point2>,
    hole_polygons: Vec<Vec<Point2>>,
}

impl Profile {
    /// A profile from loops that are already closed and oriented (the outer
    /// loop counter-clockwise, holes clockwise), such as the loops of a
    /// planar face: its polygons are sampled at `tess`, its area integrated
    /// over the curves, its interior point found from the polygons.
    pub fn from_loops(
        outer: Vec<ProfileSegment>,
        holes: Vec<Vec<ProfileSegment>>,
        tess: &TessTol,
    ) -> Profile {
        let polygon = |segs: &[ProfileSegment]| -> Vec<Point2> {
            let mut out: Vec<Point2> = Vec::new();
            for s in segs {
                let pts = s.polyline(tess);
                // Each piece starts where the one before ended.
                let skip = usize::from(!out.is_empty());
                out.extend(pts.into_iter().skip(skip));
            }
            if out.len() > 1 && out.first().zip(out.last()).is_some_and(|(a, b)| a == b) {
                out.pop();
            }
            out
        };
        let outer_polygon = polygon(&outer);
        let hole_polygons: Vec<Vec<Point2>> = holes.iter().map(|h| polygon(h)).collect();
        let area = loop_area(&outer).abs() - holes.iter().map(|h| loop_area(h).abs()).sum::<f64>();
        let interior_point = cad_geom::region::interior_point(&outer_polygon, &hole_polygons);
        Profile {
            outer,
            holes,
            area,
            interior_point,
            outer_polygon,
            hole_polygons,
        }
    }

    /// Polygon approximation of the outer loop.
    pub fn outer_polygon(&self) -> &[Point2] {
        &self.outer_polygon
    }

    /// Does the region contain the point?
    pub fn contains(&self, p: Point2) -> bool {
        cad_math::predicates::point_in_polygon(p, &self.outer_polygon)
            && !self
                .hole_polygons
                .iter()
                .any(|h| cad_math::predicates::point_in_polygon(p, h))
    }

    /// All loops: the outer loop first, then holes.
    pub fn loops(&self) -> impl Iterator<Item = &Vec<ProfileSegment>> {
        std::iter::once(&self.outer).chain(self.holes.iter())
    }
}

/// The signed area a loop of segments encloses (positive counter-clockwise),
/// by Green's theorem: half the integral of `x dy - y dx` along the curves
/// themselves. Straight pieces and circle arcs are integrated in closed
/// form; NURBS pieces (splines, conics, ellipses) by Gauss-Legendre
/// quadrature (five points) on every knot span, split in four, which is
/// exact for the polynomial spans of degree 5 and less and within about
/// 1e-12 of the size squared for the rational ones; other curves on 64
/// pieces.
pub fn loop_area(segs: &[ProfileSegment]) -> f64 {
    let cross = |a: Point2, b: Point2| a.x * b.y - a.y * b.x;
    let mut sum = 0.0;
    for seg in segs {
        let (t0, t1) = (seg.interval.t0, seg.interval.t1);
        let piece = match &seg.curve {
            Curve2::Line(_) => 0.5 * cross(seg.curve.eval(t0), seg.curve.eval(t1)),
            Curve2::Circle(c) => {
                // x = C + r u(t), u = (cos t, s sin t): the integrand is
                // r C × u' + s r², so the integral is C × (E1 - E0) + s r² Δt.
                let (e0, e1) = (seg.curve.eval(t0), seg.curve.eval(t1));
                0.5 * (cross(c.center, e1 - e0) + c.sign() * c.radius * c.radius * (t1 - t0))
            }
            curve => {
                let mut cuts: Vec<f64> = vec![t0, t1];
                let splits = match curve {
                    Curve2::BSpline(n) => {
                        cuts.extend(n.knots.iter().copied().filter(|k| *k > t0 && *k < t1));
                        4
                    }
                    _ => 64,
                };
                cuts.sort_by(f64::total_cmp);
                cuts.dedup();
                let f = |t: f64| cross(curve.eval(t), curve.deriv(t));
                let mut total = 0.0;
                for w in cuts.windows(2) {
                    for k in 0..splits {
                        let a = w[0] + (w[1] - w[0]) * k as f64 / splits as f64;
                        let b = w[0] + (w[1] - w[0]) * (k + 1) as f64 / splits as f64;
                        total += cad_geom::curve2::gauss_legendre(f, a, b);
                    }
                }
                0.5 * total
            }
        };
        sum += if seg.reversed { -piece } else { piece };
    }
    sum
}

fn convert(r: &Regions, segs: &[SegRef]) -> Vec<ProfileSegment> {
    segs.iter()
        .map(|s| {
            let p = &r.pieces[s.piece];
            ProfileSegment {
                entity: EntityId(p.tag as u32),
                curve: p.curve.clone(),
                interval: p.interval,
                reversed: s.reversed,
            }
        })
        .collect()
}

/// The ellipse arc over angles `t0..t1` (counter-clockwise in the ellipse's
/// own sense, at most one full turn) as an exact rational quadratic NURBS:
/// the unit-circle construction (one rational Bezier span of at most a
/// quarter turn per step, weight `cos(step/2)` on the middle control point)
/// mapped affinely onto the ellipse. The modelling operations build side
/// faces from NURBS profile segments, so ellipse pieces enter profiles in
/// this form. The curve starts at `E(t0)` and its parameter runs over
/// `[0, 1]`.
pub fn ellipse_arc_nurbs(e: &Ellipse2, t0: f64, t1: f64) -> Option<Nurbs> {
    let sweep = t1 - t0;
    if !(sweep > 0.0 && sweep <= TAU + 1e-9) {
        return None;
    }
    let spans = ((sweep / FRAC_PI_2) - 1e-9).ceil().max(1.0) as usize;
    let step = sweep / spans as f64;
    let w = (step * 0.5).cos();
    // Unit-circle point `(cos, sin) * r` mapped onto the ellipse.
    let onto = |angle: f64, r: f64| {
        let (x, y) = (angle.cos() * r, angle.sin() * r);
        e.center + e.xdir * (e.a * x) + e.xdir.perp() * (e.sign() * e.b * y)
    };
    let mut ctrl: Vec<DVec4> = Vec::with_capacity(2 * spans + 1);
    let point = |p: Point2, weight: f64| DVec4::new(p.x * weight, p.y * weight, 0.0, weight);
    ctrl.push(point(onto(t0, 1.0), 1.0));
    for k in 0..spans {
        let a0 = t0 + step * k as f64;
        // The middle control point is where the end tangents meet.
        ctrl.push(point(onto(a0 + step * 0.5, 1.0 / w), w));
        ctrl.push(point(onto(a0 + step, 1.0), 1.0));
    }
    let mut knots = vec![0.0; 3];
    for k in 1..spans {
        let u = k as f64 / spans as f64;
        knots.extend([u, u]);
    }
    knots.extend([1.0; 3]);
    Nurbs::new(2, knots, ctrl).ok()
}

/// The full ellipse as an exact rational quadratic NURBS curve (see
/// [`ellipse_arc_nurbs`]); it starts on the major axis.
pub fn ellipse_nurbs(e: &Ellipse2) -> Option<Nurbs> {
    ellipse_arc_nurbs(e, 0.0, TAU)
}

/// Extracts all closed regions of the sketch (construction geometry is
/// ignored), sorted by decreasing area.
///
/// Curves are split at their mutual intersections while ellipses are still
/// exact analytic curves (periodic and smooth, so tangent contacts are found
/// like any other, also at the seam); only then do the ellipse pieces become
/// rational NURBS arcs for the modelling code.
pub fn extract_profiles(sketch: &Sketch, tol: &Tolerance) -> Vec<Profile> {
    extract_profiles_with(sketch, tol, &mut ProfileMemo::default())
}

/// What [`extract_profiles_with`] keeps between extractions of one sketch:
/// the intersections of its curve pairs, so an edit only intersects the
/// curves it changed again. The result never depends on the memo.
#[derive(Clone, Debug, Default)]
pub struct ProfileMemo {
    split: cad_geom::region::SplitCache,
    /// The arrangement (pieces and loops) of each connected group of
    /// pieces, by the fingerprints and tags of its pieces: an edit
    /// arranges again only the group it touched.
    groups: std::collections::HashMap<u64, Arc<Arranged>>,
}

/// The pieces of a connected group and their loops.
type Arranged = (Vec<Piece2>, Vec<cad_geom::region::ArrLoop>);

/// [`extract_profiles`] reusing (and updating) `memo`.
pub fn extract_profiles_with(
    sketch: &Sketch,
    tol: &Tolerance,
    memo: &mut ProfileMemo,
) -> Vec<Profile> {
    let mut pieces = Vec::new();
    for id in sketch.curves() {
        if sketch.is_construction(id) {
            continue;
        }
        if let Some(g) = sketch.curve(id) {
            if g.interval.length() <= tol.linear {
                continue;
            }
            pieces.push(Piece2 {
                curve: g.curve,
                interval: g.interval,
                tag: id.0 as usize,
            });
        }
    }
    // The glyph outlines of texts, tagged with the text and the segment.
    for tid in sketch.text_ids() {
        let mut index = 0;
        for lp in sketch.text_loops(tid) {
            for g in lp {
                pieces.push(Piece2 {
                    curve: g.curve,
                    interval: g.interval,
                    tag: crate::text::text_tag(tid, index) as usize,
                });
                index += 1;
            }
        }
    }
    let pieces: Vec<Piece2> = cad_geom::region::split_pieces_cached(&pieces, tol, &mut memo.split)
        .into_iter()
        .filter_map(|p| match p.curve {
            Curve2::Ellipse(e) => {
                let arc = ellipse_arc_nurbs(&e, p.interval.t0, p.interval.t1)?;
                Some(Piece2 {
                    interval: arc.domain(),
                    curve: Curve2::BSpline(arc),
                    tag: p.tag,
                })
            }
            _ => Some(p),
        })
        .collect();
    let opts = RegionOptions {
        split_intersections: false,
        merge_tol: tol.linear.max(1e-7) * 10.0,
        ..Default::default()
    };
    let regions = arranged_regions(pieces, tol, &opts, memo);
    profiles_of(&regions)
}

/// The profiles of arranged regions.
fn profiles_of(regions: &Regions) -> Vec<Profile> {
    regions
        .regions
        .iter()
        .map(|r| {
            let outer = convert(regions, &r.outer);
            let holes: Vec<Vec<ProfileSegment>> =
                r.holes.iter().map(|h| convert(regions, h)).collect();
            // The exact area: the polygons the arrangement works with are
            // chords of the curves (a circle's area comes out about 1e-3
            // short).
            let area =
                loop_area(&outer).abs() - holes.iter().map(|h| loop_area(h).abs()).sum::<f64>();
            Profile {
                outer,
                holes,
                area: if area.is_finite() && area > 0.0 {
                    area
                } else {
                    r.area
                },
                interior_point: r.interior_point,
                outer_polygon: r.outer_polygon.clone(),
                hole_polygons: r.hole_polygons.clone(),
            }
        })
        .collect()
}

/// The key under which a profile segment is the same piece of a sketch
/// curve as another: the entity and the ends of its interval (profiles
/// of one extraction share their pieces exactly).
fn piece_key(s: &ProfileSegment) -> (u32, u64, u64) {
    (s.entity.0, s.interval.t0.to_bits(), s.interval.t1.to_bits())
}

/// Groups `profiles` by the pieces they share (a piece of a sketch curve
/// bounding two of them) and arranges each group's remaining pieces into
/// the regions of the union of its profiles, so that adjacent profiles
/// extruded together make one body (a region and one it
/// shares an edge with, a ring and the disc in it). Profiles that share
/// nothing stay as they are; the merged profiles come in the order of
/// their groups' first profiles, largest first within a group.
pub fn merge_profiles(profiles: &[&Profile], tol: &Tolerance) -> Vec<Profile> {
    let n = profiles.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut owner: std::collections::HashMap<(u32, u64, u64), usize> = Default::default();
    for (i, p) in profiles.iter().enumerate() {
        for s in p.loops().flatten() {
            match owner.get(&piece_key(s)) {
                Some(&j) => {
                    let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                    if a != b {
                        parent[a.max(b)] = a.min(b);
                    }
                }
                None => {
                    owner.insert(piece_key(s), i);
                }
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut slot: std::collections::HashMap<usize, usize> = Default::default();
    for i in 0..n {
        let r = root(&mut parent, i);
        let g = *slot.entry(r).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[g].push(i);
    }
    let mut out = Vec::with_capacity(n);
    for g in groups {
        if g.len() == 1 {
            out.push(profiles[g[0]].clone());
            continue;
        }
        // The pieces on the boundary of the union: those of one profile
        // only (a piece of two is where they meet).
        let mut count: std::collections::HashMap<(u32, u64, u64), usize> = Default::default();
        for &i in &g {
            for s in profiles[i].loops().flatten() {
                *count.entry(piece_key(s)).or_default() += 1;
            }
        }
        let mut pieces = Vec::new();
        let mut seen: std::collections::HashSet<(u32, u64, u64)> = Default::default();
        for &i in &g {
            for s in profiles[i].loops().flatten() {
                let k = piece_key(s);
                if count[&k] == 1 && seen.insert(k) {
                    pieces.push(Piece2 {
                        curve: s.curve.clone(),
                        interval: s.interval,
                        tag: s.entity.0 as usize,
                    });
                }
            }
        }
        let opts = RegionOptions {
            split_intersections: false,
            merge_tol: tol.linear.max(1e-7) * 10.0,
            ..Default::default()
        };
        let regions = cad_geom::region::extract_regions(&pieces, tol, &opts);
        // The arrangement's regions include the inside of every hole of
        // the union: the union's own regions are those within a profile.
        let merged: Vec<Profile> = profiles_of(&regions)
            .into_iter()
            .filter(|m| g.iter().any(|&i| profiles[i].contains(m.interior_point)))
            .collect();
        if merged.is_empty() {
            out.extend(g.iter().map(|&i| profiles[i].clone()));
        } else {
            out.extend(merged);
        }
    }
    out
}

/// The regions of `pieces` (already split at their intersections): each
/// connected group of pieces (joined end to end within the merge
/// tolerance) is arranged on its own, reusing `memo` for groups that did
/// not change, then the loops of all groups are nested together.
fn arranged_regions(
    pieces: Vec<Piece2>,
    tol: &Tolerance,
    opts: &RegionOptions,
    memo: &mut ProfileMemo,
) -> Regions {
    use rayon::prelude::*;
    use std::hash::{Hash, Hasher};
    let n = pieces.len();
    // Groups: union-find over pieces whose ends meet.
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let merge = opts.merge_tol.max(1e-12);
    let cell = merge * 2.0;
    let key = |p: Point2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<(Point2, usize)>> = Default::default();
    for (i, pc) in pieces.iter().enumerate() {
        for t in [pc.interval.t0, pc.interval.t1] {
            let e = pc.curve.eval(t);
            let (kx, ky) = key(e);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(list) = grid.get(&(kx + dx, ky + dy)) {
                        for &(q, j) in list {
                            if q.distance(e) <= merge {
                                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                                if a != b {
                                    parent[a.max(b)] = a.min(b);
                                }
                            }
                        }
                    }
                }
            }
            grid.entry((kx, ky)).or_default().push((e, i));
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut group_of: std::collections::HashMap<usize, usize> = Default::default();
    for i in 0..n {
        let r = root(&mut parent, i);
        let g = *group_of.entry(r).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[g].push(i);
    }
    // Each group's key: its pieces (geometry and tag) and the options.
    let keys: Vec<u64> = groups
        .par_iter()
        .map(|g| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            opts.merge_tol.to_bits().hash(&mut h);
            opts.tess.chord.to_bits().hash(&mut h);
            opts.tess.angle.to_bits().hash(&mut h);
            for &i in g {
                pieces[i].fingerprint(&mut h);
                pieces[i].tag.hash(&mut h);
            }
            h.finish()
        })
        .collect();
    let arranged: Vec<Arc<Arranged>> = groups
        .par_iter()
        .zip(keys.par_iter())
        .map(|(g, k)| match memo.groups.get(k) {
            Some(a) => a.clone(),
            None => {
                let input: Vec<Piece2> = g.iter().map(|&i| pieces[i].clone()).collect();
                Arc::new(cad_geom::region::arrangement(&input, tol, opts))
            }
        })
        .collect();
    let mut all_pieces = Vec::new();
    let mut all_loops = Vec::new();
    let mut kept = std::collections::HashMap::with_capacity(keys.len());
    for (k, a) in keys.into_iter().zip(arranged) {
        let offset = all_pieces.len();
        all_pieces.extend(a.0.iter().cloned());
        all_loops.extend(a.1.iter().cloned().map(|l| l.offset(offset)));
        kept.insert(k, a);
    }
    memo.groups = kept;
    cad_geom::region::assign_regions(all_pieces, all_loops, opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec2;

    #[test]
    fn rectangle_with_hole() {
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
        sk.add_circle(Vec2::new(5.0, 3.0), 1.0);
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(
            profiles.len(),
            2,
            "{:?}",
            profiles.iter().map(|p| p.area).collect::<Vec<_>>()
        );
        let outer = &profiles[0];
        assert_eq!(outer.holes.len(), 1);
        assert!(
            (outer.area - (60.0 - std::f64::consts::PI)).abs() < 0.05,
            "{}",
            outer.area
        );
        assert!(outer.contains(Vec2::new(1.0, 1.0)));
        assert!(!outer.contains(Vec2::new(5.0, 3.0)));
        let disc = &profiles[1];
        assert!(disc.holes.is_empty());
        assert!((disc.area - std::f64::consts::PI).abs() < 0.05);
        assert_eq!(disc.outer[0].is_ccw_arc(), Some(true));
        assert_eq!(outer.holes[0][0].is_ccw_arc(), Some(false));
    }

    #[test]
    fn profile_areas_are_those_of_the_exact_curves() {
        use std::f64::consts::PI;
        let tol = Tolerance::default();
        let area = |sk: &Sketch| -> Vec<f64> {
            let mut a: Vec<f64> = extract_profiles(sk, &tol).iter().map(|p| p.area).collect();
            a.sort_by(f64::total_cmp);
            a
        };
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * b.max(1.0);
        // A circle, and a rectangle with a circular hole.
        let mut sk = Sketch::new();
        sk.add_circle(Vec2::new(3.0, -2.0), 10.0);
        assert!(near(area(&sk)[0], PI * 100.0), "{:?}", area(&sk));
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(40.0, 30.0));
        sk.add_circle(Vec2::new(20.0, 15.0), 5.0);
        let a = area(&sk);
        assert!(
            near(a[0], PI * 25.0) && near(a[1], 1200.0 - PI * 25.0),
            "{a:?}"
        );
        // Two overlapping circles: the lens and the two crescents.
        let mut sk = Sketch::new();
        sk.add_circle(Vec2::ZERO, 10.0);
        sk.add_circle(Vec2::new(10.0, 0.0), 10.0);
        let lens = 200.0 * 0.5f64.acos() - 5.0 * 300f64.sqrt();
        let a = area(&sk);
        assert!(near(a[0], lens) && near(a[1], PI * 100.0 - lens), "{a:?}");
        // A stadium of arcs and lines.
        let mut sk = Sketch::new();
        sk.add_slot_center_to_center(Vec2::ZERO, Vec2::new(30.0, 0.0), 10.0)
            .unwrap();
        assert!(near(area(&sk)[0], 300.0 + PI * 25.0), "{:?}", area(&sk));
        // An ellipse (rational NURBS pieces) and a turned one.
        let mut sk = Sketch::new();
        sk.add_ellipse(Vec2::new(1.0, 1.0), Vec2::new(11.0, 1.0), 4.0)
            .unwrap();
        sk.add_ellipse(Vec2::new(40.0, 0.0), Vec2::new(46.0, 8.0), 3.0)
            .unwrap();
        let a = area(&sk);
        assert!(near(a[0], PI * 30.0) && near(a[1], PI * 40.0), "{a:?}");
        // A parabolic conic segment: two thirds of base times height.
        let mut sk = Sketch::new();
        let c = sk
            .add_conic_checked(
                Vec2::ZERO,
                Vec2::new(10.0, 0.0),
                Vec2::new(5.0, 10.0),
                0.5,
                false,
            )
            .unwrap();
        let start = c.points.iter().find(|p| p.0 == "start").unwrap().1;
        let end = c.points.iter().find(|p| p.0 == "end").unwrap().1;
        sk.add_line_between(end, start);
        assert!(
            near(area(&sk)[0], 2.0 / 3.0 * 10.0 * 5.0),
            "{:?}",
            area(&sk)
        );
        // The signed area of a loop follows its direction.
        let profiles = extract_profiles(&sk, &tol);
        assert!(loop_area(&profiles[0].outer) > 0.0);
        let back: Vec<ProfileSegment> = profiles[0]
            .outer
            .iter()
            .rev()
            .map(|s| ProfileSegment {
                reversed: !s.reversed,
                ..s.clone()
            })
            .collect();
        assert!(near(-loop_area(&back), 2.0 / 3.0 * 50.0));
    }

    /// Many shapes nested in each other, side by side: every region keeps
    /// exactly its own holes (the region assignment looks only at the
    /// loops whose boxes can nest, `cad_geom::region::assign_regions`).
    #[test]
    fn a_grid_of_nested_shapes_keeps_every_hole_with_its_region() {
        use std::f64::consts::PI;
        let mut sk = Sketch::new();
        for i in 0..12 {
            for j in 0..9 {
                let o = Vec2::new(i as f64 * 12.0, j as f64 * 12.0);
                sk.add_rectangle(o, o + Vec2::new(10.0, 10.0));
                sk.add_rectangle(o + Vec2::new(2.0, 2.0), o + Vec2::new(8.0, 8.0));
                sk.add_circle(o + Vec2::new(5.0, 5.0), 1.0);
            }
        }
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(profiles.len(), 3 * 12 * 9);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9 * b.max(1.0);
        let (mut rings, mut squares, mut discs) = (0, 0, 0);
        for p in &profiles {
            if near(p.area, 64.0) {
                rings += 1;
                assert_eq!(p.holes.len(), 1);
            } else if near(p.area, 36.0 - PI) {
                squares += 1;
                assert_eq!(p.holes.len(), 1);
            } else if near(p.area, PI) {
                discs += 1;
                assert!(p.holes.is_empty());
            } else {
                panic!("unexpected area {}", p.area);
            }
            assert!(p.contains(p.interior_point));
        }
        assert_eq!((rings, squares, discs), (108, 108, 108));
    }

    #[test]
    fn overlapping_rectangles_split_into_regions() {
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(4.0, 4.0));
        sk.add_rectangle(Vec2::new(2.0, 2.0), Vec2::new(6.0, 6.0));
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(
            profiles.len(),
            3,
            "{:?}",
            profiles.iter().map(|p| p.area).collect::<Vec<_>>()
        );
        let mut areas: Vec<f64> = profiles.iter().map(|p| p.area).collect();
        areas.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(
            (areas[0] - 4.0).abs() < 1e-6
                && (areas[1] - 12.0).abs() < 1e-6
                && (areas[2] - 12.0).abs() < 1e-6
        );
        for p in &profiles {
            assert!(p.contains(p.interior_point));
        }
    }

    #[test]
    fn open_chain_and_dangling_edges_ignored() {
        let mut sk = Sketch::new();
        sk.add_polyline(
            &[Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(5.0, 5.0)],
            false,
        );
        assert!(extract_profiles(&sk, &Tolerance::default()).is_empty());
        sk.add_polyline(
            &[
                Vec2::new(10.0, 0.0),
                Vec2::new(14.0, 0.0),
                Vec2::new(12.0, 3.0),
            ],
            true,
        );
        sk.add_line(Vec2::new(12.0, 3.0), Vec2::new(12.0, 8.0));
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(profiles.len(), 1);
        assert!((profiles[0].area - 6.0).abs() < 1e-6);
        assert_eq!(profiles[0].outer.len(), 3);
    }

    #[test]
    fn slot_profile_with_arcs() {
        let mut sk = Sketch::new();
        sk.add_line(Vec2::new(0.0, -1.0), Vec2::new(4.0, -1.0));
        sk.add_line(Vec2::new(4.0, 1.0), Vec2::new(0.0, 1.0));
        sk.add_arc(
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, -1.0),
            Vec2::new(4.0, 1.0),
        );
        sk.add_arc(
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, -1.0),
        );
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(profiles.len(), 1);
        let expect = 8.0 + std::f64::consts::PI;
        assert!(
            (profiles[0].area - expect).abs() < 0.05,
            "{}",
            profiles[0].area
        );
        assert_eq!(profiles[0].outer.len(), 4);
        let o = &profiles[0].outer;
        for i in 0..o.len() {
            let j = (i + 1) % o.len();
            assert!(o[i].end().distance(o[j].start()) < 1e-6);
        }
    }

    #[test]
    fn ellipse_arcs_are_exact_rational_nurbs() {
        use std::f64::consts::PI;
        let e = Ellipse2 {
            center: Vec2::new(-1.0, 2.0),
            xdir: Vec2::from_angle(0.7),
            a: 4.0,
            b: 1.5,
            cw: false,
        };
        let residual = |p: Vec2| {
            let d = p - e.center;
            (d.dot(e.xdir) / e.a).powi(2) + (e.xdir.perp_dot(d) / e.b).powi(2) - 1.0
        };
        for (t0, t1) in [
            (0.0, 0.1),
            (0.2, 1.0),
            (1.0, 1.0 + PI / 2.0),
            (0.5, 3.5),
            (-1.0, 4.0),
            (0.0, TAU),
        ] {
            let n = ellipse_arc_nurbs(&e, t0, t1).unwrap();
            let d = n.domain();
            assert!(
                n.eval(d.t0).truncate().distance(e.at(t0)) < 1e-12,
                "{t0} {t1}"
            );
            assert!(
                n.eval(d.t1).truncate().distance(e.at(t1)) < 1e-12,
                "{t0} {t1}"
            );
            for i in 0..=60 {
                let p = n.eval(d.lerp(i as f64 / 60.0)).truncate();
                assert!(residual(p).abs() < 1e-12, "{t0} {t1}: {p:?}");
            }
        }
        // Empty or more-than-full sweeps are refused.
        assert!(ellipse_arc_nurbs(&e, 1.0, 1.0).is_none());
        assert!(ellipse_arc_nurbs(&e, 0.0, 7.0).is_none());
    }

    /// Point and unit tangent of an ellipse with its major axis at angle `phi`.
    fn ellipse_point(c: Vec2, phi: f64, a: f64, b: f64, t: f64) -> (Vec2, Vec2) {
        let (u, v) = (Vec2::from_angle(phi), Vec2::from_angle(phi + PI_2));
        (
            c + u * (a * t.cos()) + v * (b * t.sin()),
            (u * (-a * t.sin()) + v * (b * t.cos())).normalize(),
        )
    }

    const PI_2: f64 = std::f64::consts::FRAC_PI_2;

    #[test]
    fn ellipses_tangent_to_other_geometry_split_into_the_right_regions() {
        let tol = Tolerance::default();
        let area_of = |sk: &Sketch| -> Vec<f64> {
            let mut a: Vec<f64> = extract_profiles(sk, &tol).iter().map(|p| p.area).collect();
            a.sort_by(|x, y| x.total_cmp(y));
            a
        };
        let ellipse_area = std::f64::consts::PI * 5.0 * 3.0;
        // An ellipse inscribed in a triangle, tangent at points of any kind:
        // generic, on the seam, on the quadrant joints of the NURBS.
        for (phi, ts) in [
            (0.0, [0.5, 2.3, 4.4]),
            (0.6, [0.5, 2.3, 4.4]),
            (1.2, [0.9, 3.0, 5.0]),
            (0.3, [0.0, 2.1, 4.2]),
            (0.0, [0.0, 2.0943951, 4.1887902]),
        ] {
            let c = Vec2::new(2.0, 1.0);
            let touch: Vec<(Vec2, Vec2)> = ts
                .iter()
                .map(|&t| ellipse_point(c, phi, 5.0, 3.0, t))
                .collect();
            let hit = |(p0, d0): (Vec2, Vec2), (p1, d1): (Vec2, Vec2)| {
                p0 + d0 * ((p1 - p0).perp_dot(d1) / d0.perp_dot(d1))
            };
            let corners = [
                hit(touch[0], touch[1]),
                hit(touch[1], touch[2]),
                hit(touch[2], touch[0]),
            ];
            let mut sk = Sketch::new();
            sk.add_ellipse(c, c + Vec2::from_angle(phi) * 5.0, 3.0)
                .unwrap();
            sk.add_polyline(&corners, true);
            let areas = area_of(&sk);
            assert_eq!(areas.len(), 4, "phi {phi}, tangent at {ts:?}: {areas:?}");
            let triangle = 0.5
                * (corners[1] - corners[0])
                    .perp_dot(corners[2] - corners[0])
                    .abs();
            assert!(
                (areas.iter().sum::<f64>() - triangle).abs() < 0.01 * triangle,
                "phi {phi}: {areas:?} vs {triangle}"
            );
            assert!(
                (areas[3] - ellipse_area).abs() < 0.01 * ellipse_area,
                "{areas:?}"
            );
        }
        // Inscribed in a rectangle: the ellipse and four corners.
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::new(-5.0, -3.0), Vec2::new(5.0, 3.0));
        sk.add_ellipse(Vec2::ZERO, Vec2::new(5.0, 0.0), 3.0)
            .unwrap();
        let areas = area_of(&sk);
        assert_eq!(areas.len(), 5, "{areas:?}");
        assert!((areas.iter().sum::<f64>() - 60.0).abs() < 0.3, "{areas:?}");
        // Circles touching from inside and outside, at the seam and elsewhere.
        for (center, radius, regions) in [
            (Vec2::new(8.0, 0.0), 3.0, 2),
            (Vec2::new(-3.5, 0.0), 1.5, 2),
            (Vec2::ZERO, 5.0, 3),
            (Vec2::ZERO, 3.0, 3),
            (Vec2::new(2.0, 0.0), 3.0, 4),
        ] {
            let mut sk = Sketch::new();
            sk.add_ellipse(Vec2::ZERO, Vec2::new(5.0, 0.0), 3.0)
                .unwrap();
            sk.add_circle(center, radius);
            let areas = area_of(&sk);
            assert_eq!(
                areas.len(),
                regions,
                "circle {center:?} r{radius}: {areas:?}"
            );
        }
        // Two ellipses touching at their ends.
        let mut sk = Sketch::new();
        sk.add_ellipse(Vec2::ZERO, Vec2::new(5.0, 0.0), 3.0)
            .unwrap();
        sk.add_ellipse(Vec2::new(8.0, 0.0), Vec2::new(11.0, 0.0), 2.0)
            .unwrap();
        assert_eq!(area_of(&sk).len(), 2);
    }

    fn areas(sk: &Sketch) -> Vec<f64> {
        extract_profiles(sk, &Tolerance::default())
            .iter()
            .map(|p| p.area)
            .collect()
    }

    fn assert_areas(sk: &Sketch, expect: &[f64]) {
        let mut got = areas(sk);
        got.sort_by(|a, b| a.total_cmp(b));
        let mut expect = expect.to_vec();
        expect.sort_by(|a, b| a.total_cmp(b));
        assert_eq!(
            got.len(),
            expect.len(),
            "areas {got:?}, expected {expect:?}"
        );
        for (g, e) in got.iter().zip(&expect) {
            assert!((g - e).abs() < 0.05, "areas {got:?}, expected {expect:?}");
        }
    }

    #[test]
    fn duplicated_rectangle_side_keeps_the_region() {
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(20.0, 10.0));
        sk.add_line(Vec2::new(20.0, 0.0), Vec2::new(20.0, 10.0));
        assert_areas(&sk, &[200.0]);
        let profiles = extract_profiles(&sk, &Tolerance::default());
        assert_eq!(profiles[0].outer.len(), 4);
        // A reversed duplicate and a duplicate of a duplicate change nothing.
        sk.add_line(Vec2::new(20.0, 10.0), Vec2::new(20.0, 0.0));
        sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0));
        assert_areas(&sk, &[200.0]);
        // A duplicated side between two regions keeps both.
        sk.add_rectangle(Vec2::new(20.0, 0.0), Vec2::new(30.0, 10.0));
        assert_areas(&sk, &[200.0, 100.0]);
    }

    #[test]
    fn partially_overlapping_collinear_segments() {
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(20.0, 10.0));
        // Overlaps half of the bottom side and dangles beyond the corner.
        sk.add_line(Vec2::new(10.0, 0.0), Vec2::new(30.0, 0.0));
        assert_areas(&sk, &[200.0]);
        // A segment contained strictly inside a side.
        sk.add_line(Vec2::new(5.0, 10.0), Vec2::new(15.0, 10.0));
        assert_areas(&sk, &[200.0]);
        // A segment covering a side and sticking out on both ends.
        sk.add_line(Vec2::new(-5.0, 0.0), Vec2::new(-5.0, 15.0));
        sk.add_line(Vec2::new(0.0, -5.0), Vec2::new(0.0, 15.0));
        assert_areas(&sk, &[200.0]);
        // Collinear overlap splitting a region: a line along the shared side
        // of two adjacent rectangles, longer than both.
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 10.0));
        sk.add_rectangle(Vec2::new(10.0, 0.0), Vec2::new(20.0, 10.0));
        sk.add_line(Vec2::new(10.0, -5.0), Vec2::new(10.0, 15.0));
        assert_areas(&sk, &[100.0, 100.0]);
    }

    #[test]
    fn duplicated_arcs_and_circles() {
        use std::f64::consts::PI;
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
        sk.add_circle(Vec2::new(5.0, 3.0), 1.0);
        sk.add_circle(Vec2::new(5.0, 3.0), 1.0);
        assert_areas(&sk, &[60.0 - PI, PI]);
        // Slot whose right arc is drawn twice, once in each direction, plus
        // an arc covering half of it.
        let mut sk = Sketch::new();
        sk.add_line(Vec2::new(0.0, -1.0), Vec2::new(4.0, -1.0));
        sk.add_line(Vec2::new(4.0, 1.0), Vec2::new(0.0, 1.0));
        sk.add_arc(
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, -1.0),
            Vec2::new(4.0, 1.0),
        );
        sk.add_arc(
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, -1.0),
        );
        assert_areas(&sk, &[8.0 + PI]);
        sk.add_arc(
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, -1.0),
            Vec2::new(4.0, 1.0),
        );
        assert_areas(&sk, &[8.0 + PI]);
        sk.add_arc(
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, -1.0),
            Vec2::new(5.0, 0.0),
        );
        assert_areas(&sk, &[8.0 + PI]);
        // A full circle drawn over the arc: its other half runs inside the
        // slot and splits off the disc.
        sk.add_circle(Vec2::new(4.0, 0.0), 1.0);
        assert_areas(&sk, &[8.0, PI]);
    }

    /// A figure-8 drawn as one closed fit spline crosses itself at its
    /// waist: the crossing splits it into two lobes, each a profile of
    /// two segments that meet at a corner at the crossing (the loop is
    /// never one segment closing on itself with a corner, so an extrusion
    /// gets two wall faces and a real vertical edge there).
    #[test]
    fn a_self_crossing_spline_makes_two_lobes() {
        let mut sk = Sketch::new();
        sk.add_spline_fit(
            &[
                Vec2::new(-20.0, 0.0),
                Vec2::new(-12.0, 8.0),
                Vec2::new(0.0, 0.0),
                Vec2::new(12.0, -8.0),
                Vec2::new(20.0, 0.0),
                Vec2::new(12.0, 8.0),
                Vec2::new(0.0, 0.0),
                Vec2::new(-12.0, -8.0),
            ],
            true,
            3,
        )
        .unwrap();
        let tol = Tolerance::default();
        let profiles = extract_profiles(&sk, &tol);
        assert_eq!(profiles.len(), 2, "two lobes");
        for p in &profiles {
            assert!(p.holes.is_empty());
            assert_eq!(p.outer.len(), 2, "two segments meeting at the crossing");
            assert!(p.area > 100.0, "{}", p.area);
            let at_origin = p
                .outer
                .iter()
                .filter(|s| s.start().length() <= tol.linear)
                .count();
            assert_eq!(at_origin, 1, "one segment starts at the crossing");
        }
        // The closed spline's seam (at the first fit point, on one lobe)
        // is G1, not C2: the lobes agree to a percent, not exactly.
        assert!(
            (profiles[0].area - profiles[1].area).abs() < 0.02 * profiles[0].area,
            "near-symmetric lobes: {} vs {}",
            profiles[0].area,
            profiles[1].area
        );
        // The lobes share no piece: they stay two profiles when merged.
        let all: Vec<&Profile> = profiles.iter().collect();
        assert_eq!(merge_profiles(&all, &tol).len(), 2);
        // A closed control point spline closes with a corner: its loop is
        // two segments too.
        let mut sk = Sketch::new();
        sk.add_spline_control(
            &[
                Vec2::new(0.0, 0.0),
                Vec2::new(30.0, 0.0),
                Vec2::new(30.0, 20.0),
                Vec2::new(0.0, 20.0),
            ],
            true,
            3,
        )
        .unwrap();
        let profiles = extract_profiles(&sk, &tol);
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].outer.len(), 2, "a corner ring is two segments");
    }
}
