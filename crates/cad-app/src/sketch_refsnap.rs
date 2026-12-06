//! Snap candidates outside the active sketch: the geometry of the other
//! sketches and the vertices and edges of the visible bodies, projected
//! onto the sketch plane (Grid and Snaps → "Snap to other sketches and model
//! edges").
//!
//! [`collect`] gathers the geometry once per change of its inputs (cached in
//! [`RefCache`]); [`candidates`] is called by
//! [`crate::sketch_snap::find_snap`] for every cursor position. Every piece
//! of geometry remembers where it comes from ([`RefSource`]) and a snap to it
//! carries that ([`crate::sketch_snap::Snap::reference`]): with "Auto project
//! edges on reference" on, the pick projects the source into the sketch and
//! ties the new point to the projection (`crate::sketch_mode::project`);
//! with it off the point is a plain point at that position.

use crate::app::CadApp;
use crate::scene::Scene;
use crate::sketch_snap::{Snap, SnapKind, SnapOptions, midpoint_of, point_roles};
use cad_brep::{Body, TopoName};
use cad_doc::{BodyId, Document, FeatureId, FeatureKind, SolvedSketch};
use cad_geom::{Curve3, TessTol};
use cad_math::{DVec3, Frame, Vec2};
use cad_sketch::EntityId;
use std::sync::Arc;

/// What a reference point is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefRole {
    /// A body vertex, or an end point or free point of another sketch.
    Vertex,
    /// The centre of a circle or arc.
    Center,
    /// The midpoint of a straight edge, a line or an arc.
    Midpoint,
}

/// Where a piece of reference geometry comes from: what a projection of it
/// projects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefSource {
    /// A vertex of a body.
    Vertex {
        /// The body.
        body: BodyId,
        /// Its persistent name.
        name: TopoName,
    },
    /// An edge of a body (its centre and midpoint too).
    Edge {
        /// The body.
        body: BodyId,
        /// Its persistent name.
        name: TopoName,
    },
    /// An entity of another sketch: a point, or a curve (its midpoint too).
    Sketch {
        /// The sketch feature.
        sketch: FeatureId,
        /// The entity.
        entity: EntityId,
    },
}

/// What a snap to reference geometry landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefHit {
    /// The geometry.
    pub source: RefSource,
    /// The point of it (`None`: somewhere on the curve).
    pub role: Option<RefRole>,
}

/// A point of reference geometry in the coordinates of the active sketch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RefPoint {
    /// Position on the sketch plane.
    pub pos: Vec2,
    /// What the point is.
    pub role: RefRole,
    /// Where it comes from.
    pub source: RefSource,
    /// Distance from the sketch plane before it was projected (of two
    /// sources at the same spot, the one in the plane is preferred).
    pub depth: f64,
}

/// A curve of reference geometry: a polyline on the sketch plane.
#[derive(Clone, Debug, PartialEq)]
pub struct RefCurve {
    /// The polyline.
    pub points: Vec<Vec2>,
    /// Lower corner of its bounding box.
    pub min: Vec2,
    /// Upper corner of its bounding box.
    pub max: Vec2,
    /// Where it comes from.
    pub source: RefSource,
    /// Largest distance from the sketch plane before it was projected.
    pub depth: f64,
}

/// Geometry outside the active sketch, projected onto its plane.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefGeometry {
    /// Vertices, centres and midpoints.
    pub points: Vec<RefPoint>,
    /// Curves.
    pub curves: Vec<RefCurve>,
}

/// Two candidates this much closer to the cursor than each other are a
/// tie, decided by the distance from the sketch plane.
const TIE: f64 = 1e-9;

impl RefGeometry {
    fn point(&mut self, pos: Vec2, role: RefRole, source: RefSource, depth: f64) {
        if pos.is_finite() {
            self.points.push(RefPoint {
                pos,
                role,
                source,
                depth,
            });
        }
    }

    /// Adds a polyline; curves that project to a point (edges along the
    /// plane normal) are left out, their ends are vertices anyway.
    fn curve(&mut self, points: Vec<Vec2>, source: RefSource, depth: f64) {
        if points.len() < 2 || points.iter().any(|p| !p.is_finite()) {
            return;
        }
        let min = points
            .iter()
            .fold(Vec2::splat(f64::INFINITY), |a, p| a.min(*p));
        let max = points
            .iter()
            .fold(Vec2::splat(f64::NEG_INFINITY), |a, p| a.max(*p));
        if (max - min).length() <= 1e-9 {
            return;
        }
        self.curves.push(RefCurve {
            points,
            min,
            max,
            source,
            depth,
        });
    }

    /// Is there nothing to snap to?
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.curves.is_empty()
    }

    /// The point nearest to `cursor` within `r` that `keep` accepts, and its
    /// distance; of points at the same distance the one nearest to the
    /// sketch plane, then the first.
    pub fn nearest_point(
        &self,
        cursor: Vec2,
        r: f64,
        keep: impl Fn(&RefPoint) -> bool,
    ) -> Option<(usize, f64)> {
        let mut best: Option<(f64, f64, usize)> = None;
        for (i, p) in self.points.iter().enumerate() {
            let d = p.pos.distance(cursor);
            if d > r || !keep(p) {
                continue;
            }
            let better = best.is_none_or(|(bd, bdepth, _)| {
                d < bd - TIE || (d <= bd + TIE && p.depth < bdepth - TIE)
            });
            if better {
                best = Some((d, p.depth, i));
            }
        }
        best.map(|(d, _, i)| (i, d))
    }

    /// The curve nearest to `cursor` within `r` that `keep` accepts, its
    /// distance and the nearest point on it; ties as for points.
    pub fn nearest_curve(
        &self,
        cursor: Vec2,
        r: f64,
        keep: impl Fn(&RefCurve) -> bool,
    ) -> Option<(usize, f64, Vec2)> {
        let mut best: Option<(f64, f64, usize, Vec2)> = None;
        for (i, c) in self.curves.iter().enumerate() {
            if cursor.x < c.min.x - r
                || cursor.y < c.min.y - r
                || cursor.x > c.max.x + r
                || cursor.y > c.max.y + r
                || !keep(c)
            {
                continue;
            }
            for w in c.points.windows(2) {
                let q = closest_on_segment(w[0], w[1], cursor);
                let d = q.distance(cursor);
                if d > r {
                    continue;
                }
                let better = best.is_none_or(|(bd, bdepth, _, _)| {
                    d < bd - TIE || (d <= bd + TIE && c.depth < bdepth - TIE)
                });
                if better {
                    best = Some((d, c.depth, i, q));
                }
            }
        }
        best.map(|(d, _, i, q)| (i, d, q))
    }

    /// The midpoint of the curve `source` (a straight edge, a line or an
    /// arc), if it has one.
    pub fn midpoint_of(&self, source: RefSource) -> Option<Vec2> {
        self.points
            .iter()
            .find(|p| p.role == RefRole::Midpoint && p.source == source)
            .map(|p| p.pos)
    }
}

/// Tie-break key of reference candidates: after every entity of the sketch.
const KEY: u32 = u32::MAX - 1;
/// Rank of reference points: below the sketch's own points, level with its
/// midpoints.
pub const POINT_CLASS: u8 = 1;
/// Rank of points on reference curves: below everything of the sketch.
pub const CURVE_CLASS: u8 = 4;

/// A snap candidate on reference geometry, ranked like the candidates of
/// [`crate::sketch_snap::find_snap`] (lower `class` first, then `dist`, then
/// `key`).
#[derive(Clone, Debug, PartialEq)]
pub struct RefCandidate {
    /// Priority class.
    pub class: u8,
    /// Distance from the cursor.
    pub dist: f64,
    /// Deterministic tie-break.
    pub key: (u32, u32),
    /// The snap.
    pub snap: Snap,
}

/// The best reference point and the best point on a reference curve within
/// `o.radius` of `cursor`, honouring the per-type switches of `o`.
pub fn candidates(refs: &RefGeometry, cursor: Vec2, o: &SnapOptions) -> Vec<RefCandidate> {
    let r = o.radius.max(0.0);
    let mut out = Vec::new();
    let allowed = |p: &RefPoint| match p.role {
        RefRole::Vertex => o.points,
        RefRole::Center => o.centers,
        RefRole::Midpoint => o.curves && o.midpoints,
    };
    if let Some((i, dist)) = refs.nearest_point(cursor, r, allowed) {
        let p = &refs.points[i];
        let mut snap = Snap::free(p.pos);
        snap.kind = Some(SnapKind::RefPoint);
        snap.reference = Some(RefHit {
            source: p.source,
            role: Some(p.role),
        });
        out.push(RefCandidate {
            class: POINT_CLASS,
            dist,
            key: (KEY, i as u32),
            snap,
        });
    }
    if o.curves
        && o.on_curve
        && let Some((i, dist, q)) = refs.nearest_curve(cursor, r, |_| true)
    {
        let mut snap = Snap::free(q);
        snap.kind = Some(SnapKind::RefCurve);
        snap.reference = Some(RefHit {
            source: refs.curves[i].source,
            role: None,
        });
        out.push(RefCandidate {
            class: CURVE_CLASS,
            dist,
            key: (KEY, i as u32),
            snap,
        });
    }
    out
}

/// Shift over a reference curve: its midpoint, when it has one (a straight
/// edge, a line or an arc), as a snap, with the curve's distance from
/// `cursor`. `None` when no reference curve is within `r`.
pub fn midpoint_candidate(refs: &RefGeometry, cursor: Vec2, r: f64) -> Option<(f64, Option<Snap>)> {
    let (i, dist, _) = refs.nearest_curve(cursor, r, |_| true)?;
    let source = refs.curves[i].source;
    let snap = refs.midpoint_of(source).map(|m| {
        let mut s = Snap::free(m);
        s.kind = Some(SnapKind::RefPoint);
        s.reference = Some(RefHit {
            source,
            role: Some(RefRole::Midpoint),
        });
        s
    });
    Some((dist, snap))
}

fn closest_on_segment(a: Vec2, b: Vec2, p: Vec2) -> Vec2 {
    let d = b - a;
    let len2 = d.length_squared();
    if len2 <= 1e-24 {
        return a;
    }
    let t = ((p - a).dot(d) / len2).clamp(0.0, 1.0);
    a + d * t
}

/// Projects the geometry of every other non-suppressed sketch that is shown
/// and every visible body onto the plane `frame` of the sketch `active`. Body edges
/// come from the tessellated `scene`, which must be in sync with `doc`.
///
/// Each sketch and each body is projected on its own, in parallel, and the
/// parts are joined in timeline order, then body order: the result is the
/// same whatever the number of threads (`collect_is_the_same_on_any_number_of_threads`).
pub fn collect(doc: &Document, scene: &Scene, active: FeatureId, frame: &Frame) -> RefGeometry {
    gather(doc, &scene.bodies, active, frame)
}

/// [`collect`] with the scene's tessellated bodies `meshes` (which, unlike
/// the scene, can be shared between threads).
pub(crate) fn gather(
    doc: &Document,
    meshes: &std::collections::HashMap<BodyId, crate::scene::CachedBody>,
    active: FeatureId,
    frame: &Frame,
) -> RefGeometry {
    use rayon::prelude::*;
    let to_uv = |p: DVec3| frame.world_to_uv(p);
    let depth = |p: DVec3| (p - frame.origin).dot(frame.z).abs();
    let sketches: Vec<(FeatureId, &Arc<SolvedSketch>)> = doc
        .features()
        .iter()
        .filter(|f| {
            f.id != active
                && !f.suppressed
                && !doc.is_feature_hidden(f.id)
                && matches!(f.kind, FeatureKind::Sketch(_))
        })
        .filter_map(|f| Some((f.id, doc.solved_sketch(f.id)?)))
        .collect();
    let bodies: Vec<(BodyId, &Arc<Body>)> = doc
        .bodies()
        .iter()
        .filter(|(id, _)| !doc.is_body_hidden(**id))
        .map(|(id, b)| (*id, b))
        .collect();
    let mut parts: Vec<RefGeometry> = sketches
        .par_iter()
        .map(|(id, solved)| sketch_part(*id, solved, &to_uv, &depth))
        .collect();
    parts.par_extend(bodies.par_iter().map(|(id, body)| {
        let mut part = RefGeometry::default();
        add_body(&mut part, body, meshes.get(id), *id, &to_uv, &depth);
        part
    }));
    let mut out = RefGeometry {
        points: Vec::with_capacity(parts.iter().map(|p| p.points.len()).sum()),
        curves: Vec::with_capacity(parts.iter().map(|p| p.curves.len()).sum()),
    };
    for p in parts {
        out.points.extend(p.points);
        out.curves.extend(p.curves);
    }
    out
}

/// The points and curves of the other sketch `id`, solved as `solved`.
fn sketch_part(
    id: FeatureId,
    solved: &SolvedSketch,
    to_uv: &(dyn Fn(DVec3) -> Vec2 + Sync),
    depth: &(dyn Fn(DVec3) -> f64 + Sync),
) -> RefGeometry {
    let mut out = RefGeometry::default();
    let sk = &solved.sketch;
    let of = solved.frame;
    let uv = |p: Vec2| to_uv(of.uv_to_world(p));
    let deep = |p: Vec2| depth(of.uv_to_world(p));
    let source = |entity: EntityId| RefSource::Sketch { sketch: id, entity };
    let roles = point_roles(sk);
    for (pid, p) in sk.points() {
        let role = match roles.get(&pid) {
            Some(SnapKind::Center) => RefRole::Center,
            _ => RefRole::Vertex,
        };
        out.point(uv(p), role, source(pid), deep(p));
    }
    let bb = sk.bbox();
    let size = if bb.is_empty() {
        1.0
    } else {
        bb.size().length().max(1e-3)
    };
    let tol = TessTol {
        chord: size * 2e-4,
        angle: 3f64.to_radians(),
        max_len: 0.0,
    };
    // The curves' polylines, in parallel and in curve order (a big sketch
    // is most of the work).
    use rayon::prelude::*;
    let ids: Vec<EntityId> = sk.curves().collect();
    let curves: Vec<(EntityId, Vec<Vec2>, f64, Option<Vec2>)> = ids
        .par_iter()
        .map(|&cid| {
            let poly = sk.polyline(cid, &tol);
            let d = poly.iter().map(|p| deep(*p)).fold(0.0, f64::max);
            let poly: Vec<Vec2> = poly.into_iter().map(uv).collect();
            (cid, poly, d, midpoint_of(sk, cid))
        })
        .collect();
    for (cid, poly, d, mid) in curves {
        out.curve(poly, source(cid), d);
        if let Some(m) = mid {
            out.point(uv(m), RefRole::Midpoint, source(cid), deep(m));
        }
    }
    out
}

fn add_body(
    out: &mut RefGeometry,
    body: &Arc<Body>,
    cached: Option<&crate::scene::CachedBody>,
    id: BodyId,
    to_uv: &(dyn Fn(DVec3) -> Vec2 + Sync),
    depth: &(dyn Fn(DVec3) -> f64 + Sync),
) {
    for (_, v) in body.vertices.iter() {
        let source = RefSource::Vertex {
            body: id,
            name: v.name,
        };
        out.point(to_uv(v.point), RefRole::Vertex, source, depth(v.point));
    }
    let Some(cached) = cached.filter(|c| c.ptr == Arc::as_ptr(body) as usize) else {
        return;
    };
    for (eid, polyline) in &cached.edges {
        let Some(edge) = body.edges.get(*eid) else {
            continue;
        };
        if edge.degenerate {
            continue;
        }
        let source = RefSource::Edge {
            body: id,
            name: edge.name,
        };
        let d = polyline.iter().map(|p| depth(*p)).fold(0.0, f64::max);
        out.curve(polyline.iter().map(|p| to_uv(*p)).collect(), source, d);
        let centre = |c: DVec3| (to_uv(c), depth(c));
        match &edge.curve {
            Curve3::Line(_) => {
                if let (Some(a), Some(b)) = (polyline.first(), polyline.last()) {
                    let (m, dm) = centre((*a + *b) * 0.5);
                    out.point(m, RefRole::Midpoint, source, dm);
                }
            }
            Curve3::Circle(c) => {
                let (m, dm) = centre(c.frame.origin);
                out.point(m, RefRole::Center, source, dm);
            }
            Curve3::Ellipse(e) => {
                let (m, dm) = centre(e.frame.origin);
                out.point(m, RefRole::Center, source, dm);
            }
            _ => {}
        }
    }
}

/// What the cached geometry was built from: compared by identity, so any
/// regenerated sketch or body (a new `Arc`) rebuilds it.
#[derive(Clone)]
struct CacheKey {
    active: FeatureId,
    frame: Frame,
    sketches: Vec<(FeatureId, Arc<SolvedSketch>)>,
    bodies: Vec<(BodyId, Arc<Body>)>,
}

impl CacheKey {
    fn of(doc: &Document, active: FeatureId, frame: Frame) -> Self {
        let sketches = doc
            .features()
            .iter()
            .filter(|f| f.id != active && !f.suppressed && matches!(f.kind, FeatureKind::Sketch(_)))
            .filter(|f| !doc.is_feature_hidden(f.id))
            .filter_map(|f| doc.solved_sketch(f.id).map(|s| (f.id, s.clone())))
            .collect();
        let bodies = doc
            .bodies()
            .iter()
            .filter(|(id, _)| !doc.is_body_hidden(**id))
            .map(|(id, b)| (*id, b.clone()))
            .collect();
        Self {
            active,
            frame,
            sketches,
            bodies,
        }
    }

    fn same(&self, other: &Self) -> bool {
        self.active == other.active
            && self.frame == other.frame
            && self.sketches.len() == other.sketches.len()
            && self.bodies.len() == other.bodies.len()
            && self
                .sketches
                .iter()
                .zip(&other.sketches)
                .all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
            && self
                .bodies
                .iter()
                .zip(&other.bodies)
                .all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
    }
}

/// Reference geometry of the active sketch, rebuilt when the sketches,
/// bodies or the plane change.
#[derive(Clone, Default)]
pub struct RefCache {
    key: Option<CacheKey>,
    /// The geometry; empty while the option is off or no sketch is active.
    pub geometry: RefGeometry,
}

/// Brings `app.ref_snap` up to date for the active sketch (called once per
/// frame before the sketch input is handled).
pub fn refresh(app: &mut CadApp) {
    let snaps = app.sketch.options.snaps;
    let target = app
        .session
        .active_sketch
        .filter(|_| snaps.object_snap && snaps.other_geometry)
        .and_then(|id| Some((id, app.session.document.plane_of(id)?)));
    let Some((active, frame)) = target else {
        if app.ref_snap.key.is_some() || !app.ref_snap.geometry.is_empty() {
            app.ref_snap = RefCache::default();
        }
        return;
    };
    let key = CacheKey::of(&app.session.document, active, frame);
    if app.ref_snap.key.as_ref().is_some_and(|k| k.same(&key)) {
        return;
    }
    app.sync_scene();
    let geometry = collect(&app.session.document, &app.scene, active, &frame);
    app.ref_snap = RefCache {
        key: Some(key),
        geometry,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless;
    use crate::sketch_mode::SketchTool;
    use crate::sketch_snap::find_snap;
    use cad_sketch::Sketch;
    use serde_json::json;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn opts<'a>(refs: &'a RefGeometry) -> SnapOptions<'a> {
        SnapOptions {
            radius: 0.5,
            origin: false,
            align: false,
            refs: Some(refs),
            ..Default::default()
        }
    }

    /// A box 0..20 × 0..10 × 0..5 and a sketch on its top face plane, plus
    /// another sketch with a circle on XY.
    fn scene_app() -> (CadApp, FeatureId) {
        let mut app = CadApp::headless();
        app.run(
            "model.box",
            json!({"corner": [0.0, 0.0, 0.0], "size": [20.0, 10.0, 5.0]}),
        )
        .unwrap();
        app.run("sketch.create", json!({"plane": "XY"})).unwrap();
        app.run(
            "sketch.circle",
            json!({"center": [40.0, 0.0], "radius": 5.0}),
        )
        .unwrap();
        app.run("sketch.finish", json!({})).unwrap();
        app.run("sketch.create", json!({"plane": "XY"})).unwrap();
        let active = app.session.active_sketch.unwrap();
        app.sync_scene();
        (app, active)
    }

    /// An entity of a sketch that is not active.
    fn src(entity: u32) -> RefSource {
        RefSource::Sketch {
            sketch: FeatureId(77),
            entity: EntityId(entity),
        }
    }

    #[test]
    fn points_and_curves_of_reference_geometry_are_candidates() {
        let mut g = RefGeometry::default();
        g.point(v(10.0, 0.0), RefRole::Vertex, src(1), 0.0);
        g.point(v(5.0, 5.0), RefRole::Center, src(2), 0.0);
        g.curve(vec![v(0.0, 0.0), v(10.0, 0.0)], src(3), 0.0);
        let sk = Sketch::new();
        let s = find_snap(&sk, v(9.8, 0.2), &opts(&g));
        assert_eq!(s.kind, Some(SnapKind::RefPoint));
        assert_eq!(s.pos, v(10.0, 0.0));
        assert!(s.point.is_none() && s.implied(&sk).is_empty());
        assert!(
            !s.on_point(),
            "a reference point is not a point of the sketch"
        );
        // The snap says what it landed on, for the projection.
        assert_eq!(
            s.reference,
            Some(RefHit {
                source: src(1),
                role: Some(RefRole::Vertex)
            })
        );
        let s = find_snap(&sk, v(4.0, 0.3), &opts(&g));
        assert_eq!(s.kind, Some(SnapKind::RefCurve));
        assert!((s.pos - v(4.0, 0.0)).length() < 1e-12);
        assert_eq!(
            s.reference,
            Some(RefHit {
                source: src(3),
                role: None
            })
        );
        // Per-type switches apply to reference geometry too.
        let mut o = opts(&g);
        o.points = false;
        assert_eq!(
            find_snap(&sk, v(9.8, 0.2), &o).kind,
            Some(SnapKind::RefCurve)
        );
        o.on_curve = false;
        assert_eq!(find_snap(&sk, v(9.8, 0.2), &o).kind, None);
        let mut o = opts(&g);
        o.centers = false;
        assert_eq!(find_snap(&sk, v(5.1, 5.1), &o).kind, None);
    }

    #[test]
    fn the_sketch_itself_wins_over_reference_geometry() {
        let mut g = RefGeometry::default();
        g.point(v(10.0, 0.0), RefRole::Vertex, src(1), 0.0);
        let mut sk = Sketch::new();
        let p = sk.add_point(v(10.1, 0.0));
        let s = find_snap(&sk, v(10.05, 0.0), &opts(&g));
        assert_eq!(s.point, Some(p));
        // Its own on-curve candidates rank below a reference vertex.
        let mut sk = Sketch::new();
        sk.add_line(v(0.0, 0.2), v(40.0, 0.2));
        let s = find_snap(&sk, v(9.9, 0.1), &opts(&g));
        assert_eq!(s.kind, Some(SnapKind::RefPoint));
    }

    #[test]
    fn collects_other_sketches_and_body_geometry_projected_on_the_plane() {
        let (app, active) = scene_app();
        let frame = app.session.document.plane_of(active).unwrap();
        let g = collect(&app.session.document, &app.scene, active, &frame);
        let has_point = |p: Vec2, role: RefRole| {
            g.points
                .iter()
                .any(|q| q.role == role && q.pos.distance(p) < 1e-6)
        };
        // Box corners (top and bottom project onto the same spots), the
        // midpoint of an edge, the circle centre of the other sketch.
        for c in [v(0.0, 0.0), v(20.0, 0.0), v(20.0, 10.0), v(0.0, 10.0)] {
            assert!(has_point(c, RefRole::Vertex), "{c:?}");
        }
        assert!(has_point(v(10.0, 0.0), RefRole::Midpoint));
        assert!(has_point(v(40.0, 0.0), RefRole::Center));
        // Edges along the plane normal collapse to points and are dropped;
        // the twelve box edges leave eight curves, plus the circle.
        assert_eq!(g.curves.len(), 9, "{:?}", g.curves.len());
        // The snapper finds them.
        let sk = Sketch::new();
        let s = find_snap(&sk, v(19.8, 9.9), &opts(&g));
        assert_eq!((s.kind, s.pos), (Some(SnapKind::RefPoint), v(20.0, 10.0)));
        // Of the top and bottom corner, which project onto the same spot,
        // the one in the sketch plane is the source.
        let Some(RefHit {
            source: RefSource::Vertex { body, name },
            role: Some(RefRole::Vertex),
        }) = s.reference
        else {
            panic!("{:?}", s.reference)
        };
        let b = app.session.document.body(body).unwrap();
        let corner = b.vertices[b.vertex_by_name(name).unwrap()].point;
        assert!((corner - DVec3::new(20.0, 10.0, 0.0)).length() < 1e-9);
        let s = find_snap(&sk, v(45.2, 0.1), &opts(&g));
        assert_eq!(s.kind, Some(SnapKind::RefCurve));
        assert!((s.pos.distance(v(40.0, 0.0)) - 5.0).abs() < 1e-2);
        assert!(matches!(
            s.reference,
            Some(RefHit {
                source: RefSource::Sketch { .. },
                role: None
            })
        ));
        // An edge midpoint and a circle centre name their edge.
        let m = g
            .points
            .iter()
            .find(|p| p.role == RefRole::Midpoint && p.pos.distance(v(10.0, 0.0)) < 1e-9)
            .unwrap();
        assert!(matches!(m.source, RefSource::Edge { .. }));
        assert_eq!(g.midpoint_of(m.source), Some(m.pos));
    }

    /// The parts gathered in parallel are joined in a fixed order: one
    /// thread and many give the same geometry, point for point.
    #[test]
    fn collect_is_the_same_on_any_number_of_threads() {
        let (mut app, active) = scene_app();
        // More bodies and sketches than threads.
        for i in 0..12 {
            app.run(
                "model.box",
                json!({"corner": [i * 15, 30, 0], "size": [5, 4, 3 + i]}),
            )
            .unwrap();
        }
        app.sync_scene();
        let frame = app.session.document.plane_of(active).unwrap();
        let (doc, meshes) = (&app.session.document, &app.scene.bodies);
        let on = |threads: usize| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| gather(doc, meshes, active, &frame))
        };
        assert_eq!(
            collect(&app.session.document, &app.scene, active, &frame),
            on(1)
        );
        let one = on(1);
        assert!(
            one.points.len() > 100 && one.curves.len() > 100,
            "{}",
            one.points.len()
        );
        for threads in [2, 3, 8] {
            assert_eq!(on(threads), one, "{threads} threads");
        }
    }

    #[test]
    fn ties_between_sources_at_one_spot_prefer_the_sketch_plane() {
        let mut g = RefGeometry::default();
        // Listed first but 5 mm off the plane.
        g.point(v(10.0, 0.0), RefRole::Vertex, src(1), 5.0);
        g.point(v(10.0, 0.0), RefRole::Vertex, src(2), 0.0);
        g.curve(vec![v(0.0, 0.0), v(20.0, 0.0)], src(3), 5.0);
        g.curve(vec![v(0.0, 0.0), v(20.0, 0.0)], src(4), 0.0);
        let sk = Sketch::new();
        let s = find_snap(&sk, v(10.1, 0.1), &opts(&g));
        assert_eq!(s.reference.map(|r| r.source), Some(src(2)));
        let s = find_snap(&sk, v(4.0, 0.2), &opts(&g));
        assert_eq!(s.reference.map(|r| r.source), Some(src(4)));
        // A nearer candidate still wins whatever its depth.
        g.point(v(10.3, 0.0), RefRole::Vertex, src(5), 9.0);
        let s = find_snap(&sk, v(10.3, 0.05), &opts(&g));
        assert_eq!(s.reference.map(|r| r.source), Some(src(5)));
    }

    #[test]
    fn hidden_bodies_and_suppressed_sketches_are_left_out() {
        let (mut app, active) = scene_app();
        let body = *app.session.document.bodies().keys().next().unwrap();
        app.run(
            "body.visibility",
            json!({"body": cad_api::body_id_to_string(body), "visible": false}),
        )
        .unwrap();
        let other = app
            .session
            .document
            .features()
            .iter()
            .find(|f| matches!(f.kind, FeatureKind::Sketch(_)) && f.id != active)
            .unwrap()
            .id;
        app.run(
            "feature.suppress",
            json!({"id": other.0, "suppressed": true}),
        )
        .unwrap();
        app.sync_scene();
        let frame = app.session.document.plane_of(active).unwrap();
        let g = collect(&app.session.document, &app.scene, active, &frame);
        assert!(g.is_empty(), "{g:?}");
    }

    /// Screen position of sketch point `uv` of the active sketch.
    fn screen(app: &CadApp, h: &headless::Headless, uv: Vec2) -> egui::Pos2 {
        let frame = app
            .session
            .document
            .plane_of(app.session.active_sketch.unwrap())
            .unwrap();
        let (px, _) = app.camera.project(frame.uv_to_world(uv)).unwrap();
        let ppp = h.ctx.pixels_per_point();
        let r = app.viewport_rect;
        egui::pos2(r.min.x + px.x as f32 / ppp, r.min.y + px.y as f32 / ppp)
    }

    fn click(h: &mut headless::Headless, app: &mut CadApp, p: egui::Pos2) {
        // Far apart in time: never a double click.
        for _ in 0..40 {
            h.app_frame_with(app, vec![headless::pointer_move(p.x, p.y)]);
        }
        h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, true)]);
        h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, false)]);
        h.settle(app, 1);
    }

    #[test]
    fn without_auto_project_a_pick_on_model_geometry_places_a_free_point_there() {
        let (mut h, mut app) = headless::new_app(1.0);
        app.run(
            "model.box",
            json!({"corner": [0.0, 0.0, 0.0], "size": [20.0, 10.0, 5.0]}),
        )
        .unwrap();
        headless::enter_sketch(&mut h, &mut app);
        app.sketch.options.snap_to_grid = false;
        // (With it on, the pick projects the corner first: see the
        // projection tests of `sketch_mode`.)
        app.sketch.options.snaps.auto_project = false;
        app.sketch.activate(SketchTool::Point);
        let near = screen(&app, &h, v(20.0, 10.0)) + egui::vec2(3.0, 2.0);
        for _ in 0..2 {
            h.app_frame_with(&mut app, vec![headless::pointer_move(near.x, near.y)]);
        }
        let c = app.sketch.cursor.clone().expect("cursor over the sketch");
        assert_eq!((c.kind, c.pos), (Some(SnapKind::RefPoint), v(20.0, 10.0)));
        assert!(app.status.contains("Reference point"), "{}", app.status);
        click(&mut h, &mut app, near);
        let sk = app.sketch_ref().unwrap();
        let pts: Vec<Vec2> = sk
            .points()
            .filter(|(id, _)| !sk.is_reference(*id))
            .map(|(_, p)| p)
            .collect();
        assert_eq!(pts, vec![v(20.0, 10.0)]);
        assert!(sk.constraints.is_empty(), "{:?}", sk.constraints);
        let sf = app
            .session
            .document
            .sketch(app.session.active_sketch.unwrap());
        assert!(sf.unwrap().projections.is_empty(), "nothing was projected");
        // A line chain through a reference corner goes on from there.
        app.sketch.activate(SketchTool::Line(Default::default()));
        let start = screen(&app, &h, v(45.0, 30.0));
        click(&mut h, &mut app, start);
        let corner = screen(&app, &h, v(0.0, 10.0)) + egui::vec2(-2.0, 3.0);
        click(&mut h, &mut app, corner);
        assert!(app.sketch.chain_point.is_some(), "the chain continues");
        let sk = app.sketch_ref().unwrap();
        assert!(
            sk.points().any(|(_, p)| p.distance(v(0.0, 10.0)) < 1e-9),
            "the line ends on the corner"
        );
        // Switched off, the same spot is free again.
        app.sketch.cancel_entity();
        app.sketch.options.snaps.other_geometry = false;
        for _ in 0..2 {
            h.app_frame_with(&mut app, vec![headless::pointer_move(near.x, near.y)]);
        }
        let c = app.sketch.cursor.clone().unwrap();
        assert_ne!(c.kind, Some(SnapKind::RefPoint));
    }

    /// Dumps a picture of a snap to a model corner, with another sketch shown
    /// dimmed, when `DEUTERIUMCAD_PREVIEW_DIR` is set.
    #[test]
    fn preview_reference_snap() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        for ppp in [1.0f32, 1.5] {
            let (mut h, mut app) = headless::new_app(ppp);
            app.run(
                "model.box",
                json!({"corner": [0.0, 0.0, 0.0], "size": [20.0, 10.0, 5.0]}),
            )
            .unwrap();
            app.run("sketch.create", json!({"plane": "XY"})).unwrap();
            app.run(
                "sketch.circle",
                json!({"center": [-15.0, 5.0], "radius": 6.0}),
            )
            .unwrap();
            app.run("sketch.finish", json!({})).unwrap();
            headless::enter_sketch(&mut h, &mut app);
            app.sketch.options.snap_to_grid = false;
            app.sketch.activate(SketchTool::Line(Default::default()));
            let near = screen(&app, &h, v(20.0, 10.0)) + egui::vec2(3.0, 2.0);
            for _ in 0..3 {
                h.app_frame_with(&mut app, vec![headless::pointer_move(near.x, near.y)]);
            }
            let img = h.app_frame(&mut app);
            let c = screen(&app, &h, v(5.0, 5.0));
            let (w, hh) = (420.0, 260.0);
            let px = |v: f32| (v * ppp).max(0.0) as usize;
            img.crop(px(c.x - w / 2.0), px(c.y - hh / 2.0), px(w), px(hh))
                .save_png(&dir.join(format!("reference-snap@{ppp}.png")), 1);
        }
    }

    #[test]
    fn the_cache_follows_the_option_and_the_model() {
        let (mut app, _) = scene_app();
        refresh(&mut app);
        assert!(!app.ref_snap.geometry.is_empty());
        let before = app.ref_snap.geometry.clone();
        // Nothing changed: the same geometry.
        refresh(&mut app);
        assert_eq!(app.ref_snap.geometry, before);
        // Switched off: emptied.
        app.sketch.options.snaps.other_geometry = false;
        refresh(&mut app);
        assert!(app.ref_snap.geometry.is_empty());
        app.sketch.options.snaps.other_geometry = true;
        app.sketch.options.snaps.object_snap = false;
        refresh(&mut app);
        assert!(app.ref_snap.geometry.is_empty());
        app.sketch.options.snaps.object_snap = true;
        refresh(&mut app);
        assert_eq!(app.ref_snap.geometry, before);
        // A changed model rebuilds it.
        app.run(
            "model.box",
            json!({"corner": [100.0, 0.0, 0.0], "size": [5.0, 5.0, 5.0]}),
        )
        .unwrap();
        refresh(&mut app);
        assert!(app.ref_snap.geometry.points.len() > before.points.len());
    }
}
