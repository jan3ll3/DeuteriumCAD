//! Joints (ASSEMBLE > Joint): where two components meet and how one moves
//! against the other. A joint origin is a frame on each component (a face's
//! middle and normal, a circle's centre and axis, a vertex); the moving
//! component goes so that its origin sits on the fixed one with the faces
//! meeting (z axes opposed, or the same way with `flip`), then moves by the
//! joint's values in the fixed origin's frame.

use crate::construct::Geom;
use crate::{ModelError, ModelResult};
use cad_geom::{Curve3, Surface};
use cad_math::{Frame, Transform, Vec3};

/// The type of a joint: which motions it leaves free.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JointKind {
    /// No motion.
    Rigid,
    /// Turns about z.
    Revolute,
    /// Slides along z.
    Slider,
    /// Turns about and slides along z.
    Cylindrical,
    /// Turns about z and slides along x.
    PinSlot,
    /// Slides in the xy plane and turns about z.
    Planar,
    /// Turns about z and tilts about x.
    Ball,
}

impl JointKind {
    /// Every type, in menu order.
    pub const ALL: [JointKind; 7] = [
        JointKind::Rigid,
        JointKind::Revolute,
        JointKind::Slider,
        JointKind::Cylindrical,
        JointKind::PinSlot,
        JointKind::Planar,
        JointKind::Ball,
    ];

    /// Its name in commands.
    pub fn name(self) -> &'static str {
        match self {
            JointKind::Rigid => "rigid",
            JointKind::Revolute => "revolute",
            JointKind::Slider => "slider",
            JointKind::Cylindrical => "cylindrical",
            JointKind::PinSlot => "pin_slot",
            JointKind::Planar => "planar",
            JointKind::Ball => "ball",
        }
    }

    /// The type with that name.
    pub fn from_name(s: &str) -> Option<JointKind> {
        let s = s.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        JointKind::ALL
            .into_iter()
            .find(|k| k.name() == s || (s == "pinslot" && *k == JointKind::PinSlot))
    }

    /// The value a drive or a motion link moves: an angle, a distance or
    /// nothing (rigid).
    pub fn primary(self) -> Primary {
        match self {
            JointKind::Rigid => Primary::None,
            JointKind::Revolute | JointKind::Cylindrical | JointKind::PinSlot | JointKind::Ball => {
                Primary::Angle
            }
            JointKind::Slider | JointKind::Planar => Primary::Slide,
        }
    }
}

/// Which value of a joint is its main motion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primary {
    /// None (rigid).
    None,
    /// `angle`.
    Angle,
    /// `slide`.
    Slide,
}

/// The values of a joint: radians and millimetres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JointValues {
    /// Turn about z.
    pub angle: f64,
    /// Ball: tilt about x.
    pub angle2: f64,
    /// Slider, cylindrical: along z; pin-slot, planar: along x.
    pub slide: f64,
    /// Planar: along y.
    pub slide2: f64,
    /// Gap along z between the origins.
    pub offset: f64,
}

impl JointValues {
    /// The primary value of a joint of `kind`.
    pub fn primary(&self, kind: JointKind) -> f64 {
        match kind.primary() {
            Primary::None => 0.0,
            Primary::Angle => self.angle,
            Primary::Slide => self.slide,
        }
    }

    /// Sets the primary value.
    pub fn set_primary(&mut self, kind: JointKind, v: f64) {
        match kind.primary() {
            Primary::None => {}
            Primary::Angle => self.angle = v,
            Primary::Slide => self.slide = v,
        }
    }
}

fn bad(m: &str) -> ModelError {
    ModelError::Degenerate(m.into())
}

/// The joint origin of a geometry: a frame whose z is the joint axis.
/// Planes and planar faces: the face middle and normal; circles and round
/// faces: the centre and axis (a circle's axis turned to agree with the
/// face next to it); lines: the point and direction; points: the point
/// with z up.
pub fn origin_frame(g: &Geom) -> ModelResult<Frame> {
    Ok(match g {
        Geom::Point(p) => Frame::from_normal(*p, Vec3::Z),
        Geom::Plane(f) => *f,
        Geom::Line { origin, dir, .. } => Frame::from_normal(*origin, *dir),
        Geom::Curve {
            curve, reference, ..
        } => match curve {
            Curve3::Circle(c) => {
                // The face next to the circle sets which way its axis goes.
                let z = match reference {
                    Some(r) if r.dot(c.normal()).abs() > 0.99 => *r,
                    _ => c.normal(),
                };
                Frame::from_normal(c.center(), z)
            }
            Curve3::Line(l) => Frame::from_normal(l.origin, l.dir),
            _ => {
                return Err(bad(
                    "a joint origin is a point, line, circle, plane or round face",
                ));
            }
        },
        Geom::Face { surface, at, .. } => match surface {
            Surface::Cylinder(c) => {
                let o = c.frame.origin + c.frame.z * (*at - c.frame.origin).dot(c.frame.z);
                Frame::from_normal(o, c.frame.z)
            }
            Surface::Cone(c) => {
                let o = c.frame.origin + c.frame.z * (*at - c.frame.origin).dot(c.frame.z);
                Frame::from_normal(o, c.frame.z)
            }
            Surface::Sphere(s) => Frame::from_normal(s.frame.origin, s.frame.z),
            Surface::Torus(t) => Frame::from_normal(t.frame.origin, t.frame.z),
            _ => return Err(bad("a joint origin on a curved face needs a round face")),
        },
    })
}

/// The motion of a joint of `kind` with values `v`, in its origin frame.
pub fn joint_motion(kind: JointKind, v: &JointValues) -> Transform {
    let rz = Transform::rotation(Vec3::Z, v.angle);
    let tz = |d: f64| Transform::translation(Vec3::Z * d);
    match kind {
        JointKind::Rigid | JointKind::Revolute => tz(v.offset) * rz,
        JointKind::Slider | JointKind::Cylindrical => tz(v.offset + v.slide) * rz,
        JointKind::PinSlot => tz(v.offset) * Transform::translation(Vec3::X * v.slide) * rz,
        JointKind::Planar => {
            tz(v.offset) * Transform::translation(Vec3::new(v.slide, v.slide2, 0.0)) * rz
        }
        JointKind::Ball => tz(v.offset) * rz * Transform::rotation(Vec3::X, v.angle2),
    }
}

/// The rigid motion of the moving component: its origin `moving` onto
/// `fixed` (z axes opposed so faces meet; the same way with `flip`), then
/// moved by the values. An as-built joint keeps the components where they
/// are: `moving` is ignored and the values move about `fixed`.
pub fn joint_transform(
    moving: &Frame,
    fixed: &Frame,
    kind: JointKind,
    v: &JointValues,
    flip: bool,
    as_built: bool,
) -> Transform {
    let f = Transform::from_frame(fixed);
    let motion = joint_motion(kind, v);
    if as_built {
        return f * motion * f.inverse();
    }
    // Turned half a turn about its x axis, the moving origin's z opposes
    // its own: placed on the fixed origin, the faces meet.
    let m = if flip { *moving } else { moving.flipped() };
    f * motion * Transform::from_frame(&m).inverse()
}

/// Boxes overlapping by less than this (mm) only touch: no contact.
pub const CONTACT_DEPTH: f64 = 1e-4;

/// Common volume (mm³) below which two bodies only touch.
pub const CONTACT_VOLUME: f64 = 1e-3;

/// Contact (Enable Contact Sets): do two bodies overlap, sharing more than
/// [`CONTACT_VOLUME`]? Bodies whose boxes overlap by less than
/// [`CONTACT_DEPTH`] only touch.
///
/// The test is in two stages. Their tessellations, near where the boxes
/// overlap, are searched for triangles that pass through each other (faces
/// that only touch do not) and for one body inside the other; when nothing
/// crosses the bodies are apart, which settles most cases quickly. When
/// something does, the exact intersection of the solids decides (its
/// volume); mesh bodies, and slivers the boolean cannot resolve, keep the
/// tessellation's answer, so parts are not let through each other.
pub fn bodies_overlap(a: &cad_brep::Body, b: &cad_brep::Body) -> bool {
    let (x, y) = (a.bbox(), b.bbox());
    let depth = (0..3)
        .map(|k| x.max[k].min(y.max[k]) - x.min[k].max(y.min[k]))
        .fold(f64::INFINITY, f64::min);
    if depth <= CONTACT_DEPTH {
        return false;
    }
    if !meshes_cross(a, b) {
        return false;
    }
    if a.is_mesh() || b.is_mesh() {
        return true;
    }
    match crate::boolean(a, b, crate::BoolOp::Intersect, 0) {
        Ok(common) => {
            if common.faces.is_empty() {
                return false;
            }
            let m = cad_brep::tessellate(&common, &cad_geom::TessTol::coarse());
            cad_brep::mass_props(&m).volume > CONTACT_VOLUME
        }
        Err(_) => true,
    }
}

/// The triangles of a body's tessellation that reach into `region`.
fn triangles_in(body: &cad_brep::Body, region: &cad_math::Aabb3) -> Vec<[Vec3; 3]> {
    let size = body.bbox().diagonal().max(1.0);
    let tol = cad_geom::TessTol {
        chord: (size * 2e-3).clamp(1e-3, 0.05),
        angle: 15f64.to_radians(),
        max_len: 0.0,
    };
    let mesh = cad_brep::tessellate(body, &tol);
    let mut out = Vec::new();
    for f in &mesh.faces {
        for t in f.indices.as_chunks::<3>().0 {
            let tri = [
                f.positions[t[0] as usize],
                f.positions[t[1] as usize],
                f.positions[t[2] as usize],
            ];
            let bb = cad_math::Aabb3::new(
                tri[0].min(tri[1]).min(tri[2]),
                tri[0].max(tri[1]).max(tri[2]),
            );
            if bb.intersects(region, 0.0) {
                out.push(tri);
            }
        }
    }
    out
}

/// Do the tessellations of two bodies pass through each other (or one lie
/// inside the other) where their boxes overlap?
fn meshes_cross(a: &cad_brep::Body, b: &cad_brep::Body) -> bool {
    let Some(region) = a.bbox().intersection(&b.bbox()) else {
        return false;
    };
    let region = region.expanded(CONTACT_DEPTH);
    let (ta, tb) = (triangles_in(a, &region), triangles_in(b, &region));
    let bbox =
        |t: &[Vec3; 3]| cad_math::Aabb3::new(t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
    // A grid over the region holds b's triangles.
    let n = ((tb.len() as f64).cbrt().ceil() as usize).clamp(1, 32);
    let ext = region.max - region.min;
    let cell = |p: Vec3, k: usize| -> usize {
        let f = if ext[k] > 0.0 {
            (p[k] - region.min[k]) / ext[k]
        } else {
            0.0
        };
        ((f * n as f64).floor().max(0.0) as usize).min(n - 1)
    };
    let range = |bb: &cad_math::Aabb3, k: usize| cell(bb.min, k)..=cell(bb.max, k);
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); n * n * n];
    let mut boxes = Vec::with_capacity(tb.len());
    for (i, t) in tb.iter().enumerate() {
        let bb = bbox(t);
        for x in range(&bb, 0) {
            for y in range(&bb, 1) {
                for z in range(&bb, 2) {
                    grid[(x * n + y) * n + z].push(i as u32);
                }
            }
        }
        boxes.push(bb);
    }
    let mut seen: Vec<u32> = vec![u32::MAX; tb.len()];
    for (i, t) in ta.iter().enumerate() {
        let bb = bbox(t);
        for x in range(&bb, 0) {
            for y in range(&bb, 1) {
                for z in range(&bb, 2) {
                    for &k in &grid[(x * n + y) * n + z] {
                        if seen[k as usize] == i as u32 {
                            continue;
                        }
                        seen[k as usize] = i as u32;
                        if boxes[k as usize].intersects(&bb, CONTACT_DEPTH)
                            && triangles_pass(t, &tb[k as usize], CONTACT_DEPTH)
                        {
                            return true;
                        }
                    }
                }
            }
        }
    }
    // No surfaces cross: one inside the other?
    inside(a, b) || inside(b, a)
}

/// Is `a` inside `b` (a vertex of `a` in its material, `a`'s box within
/// `b`'s)?
fn inside(a: &cad_brep::Body, b: &cad_brep::Body) -> bool {
    let (x, y) = (a.bbox(), b.bbox());
    if !(y.contains(x.min, 0.0) && y.contains(x.max, 0.0)) {
        return false;
    }
    if b.is_mesh() {
        // No exact classification for a mesh: boxes nested count.
        return true;
    }
    let Some((_, v)) = a.vertices.iter().next() else {
        return false;
    };
    let (_, cache) = cad_brep::tessellate_with_cache(b, &cad_geom::TessTol::coarse());
    cad_brep::classify_point(b, &cache, v.point) == cad_brep::PointClass::Inside
}

/// Do two triangles pass through each other by more than `eps` (touching,
/// edge on face or face on face, does not count)?
fn triangles_pass(t1: &[Vec3; 3], t2: &[Vec3; 3], eps: f64) -> bool {
    let normal = |t: &[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
    let (n1, n2) = (normal(t1), normal(t2));
    if n1 == Vec3::ZERO || n2 == Vec3::ZERO {
        return false;
    }
    let d1 = t1.map(|p| n2.dot(p - t2[0]));
    let d2 = t2.map(|p| n1.dot(p - t1[0]));
    let straddles = |d: &[f64; 3]| d.iter().any(|x| *x < -eps) && d.iter().any(|x| *x > eps);
    if !straddles(&d1) || !straddles(&d2) {
        return false;
    }
    let dir = n1.cross(n2);
    if dir.length_squared() < 1e-18 {
        return false;
    }
    // Each triangle's stretch of the line where the planes meet.
    let span = |t: &[Vec3; 3], d: &[f64; 3]| -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let mut add = |p: Vec3| {
                let s = dir.dot(p);
                lo = lo.min(s);
                hi = hi.max(s);
            };
            if d[i] == 0.0 {
                add(t[i]);
            }
            if (d[i] < 0.0 && d[j] > 0.0) || (d[i] > 0.0 && d[j] < 0.0) {
                add(t[i] + (t[j] - t[i]) * (d[i] / (d[i] - d[j])));
            }
        }
        (lo, hi)
    };
    let (a, b) = (span(t1, &d1), span(t2, &d2));
    let len = dir.length();
    (a.1.min(b.1) - a.0.max(b.0)) / len > eps
}

/// Does any of the pairs overlap ([`bodies_overlap`])? The pairs are
/// checked in parallel; the answer is the same for any thread count.
pub fn any_overlap(pairs: &[(&cad_brep::Body, &cad_brep::Body)]) -> bool {
    use rayon::prelude::*;
    pairs.par_iter().any(|(a, b)| bodies_overlap(a, b))
}

/// [`bodies_overlap`] of each pair, in order, computed in parallel.
pub fn overlaps(pairs: &[(&cad_brep::Body, &cad_brep::Body)]) -> Vec<bool> {
    use rayon::prelude::*;
    pairs
        .par_iter()
        .map(|(a, b)| bodies_overlap(a, b))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Point3;
    use std::f64::consts::FRAC_PI_2;

    #[test]
    fn overlap_touch_and_clearance() {
        use cad_brep::primitives::{box_body, cylinder_body};
        let t = cad_math::Tolerance::default();
        let cube = |min: [f64; 3], max: [f64; 3], f: u32| {
            box_body(Point3::from(min), Point3::from(max), f, t).unwrap()
        };
        let rod = |x: f64, y: f64, z: f64, r: f64, h: f64, f: u32| {
            let frame = Frame::from_normal(Point3::new(x, y, z), Vec3::Z);
            cylinder_body(frame, r, h, f, t).unwrap()
        };
        let a = cube([0.0; 3], [10.0; 3], 1);
        // Overlapping by 1 mm: contact.
        let b = cube([9.0, 2.0, 2.0], [14.0, 7.0, 7.0], 2);
        assert!(bodies_overlap(&a, &b));
        // Face to face: touching only.
        let c = cube([10.0, 2.0, 2.0], [15.0, 7.0, 7.0], 3);
        assert!(!bodies_overlap(&a, &c));
        // Apart.
        let d = cube([20.0, 0.0, 0.0], [21.0, 1.0, 1.0], 4);
        assert!(!bodies_overlap(&a, &d));
        // A pin in a clearance hole: the boxes overlap, the solids do not.
        let plate = crate::boolean(
            &a,
            &rod(5.0, 5.0, -1.0, 3.0, 12.0, 5),
            crate::BoolOp::Subtract,
            6,
        )
        .unwrap();
        let pin = rod(5.0, 5.0, -5.0, 2.0, 20.0, 7);
        assert!(!bodies_overlap(&plate, &pin));
        let tight = rod(5.0, 5.0, -5.0, 3.5, 20.0, 8);
        assert!(bodies_overlap(&plate, &tight));
        assert!(any_overlap(&[(&a, &d), (&plate, &tight)]));
        assert!(!any_overlap(&[(&a, &d), (&plate, &pin)]));
    }

    fn close(a: Point3, b: Point3) {
        assert!(a.distance(b) < 1e-9, "{a:?} vs {b:?}");
    }

    #[test]
    fn names_round_trip() {
        for k in JointKind::ALL {
            assert_eq!(JointKind::from_name(k.name()), Some(k));
        }
        assert_eq!(JointKind::from_name("Pin-Slot"), Some(JointKind::PinSlot));
        assert_eq!(JointKind::from_name("weld"), None);
    }

    #[test]
    fn faces_meet_then_the_values_move_about_the_fixed_origin() {
        // The bottom face of a part (normal down at z = 0) onto the top of
        // a plate (normal up at z = 5).
        let m = Frame::from_normal(Point3::new(10.0, 0.0, 0.0), -Vec3::Z);
        let f = Frame::from_normal(Point3::new(0.0, 0.0, 5.0), Vec3::Z);
        let t = joint_transform(
            &m,
            &f,
            JointKind::Rigid,
            &JointValues::default(),
            false,
            false,
        );
        // The origin lands on the fixed one; a point above the moving face
        // stays above.
        close(t.point(m.origin), f.origin);
        let above = t.point(Point3::new(10.0, 0.0, 3.0));
        assert!((above.z - 8.0).abs() < 1e-9, "{above:?}");
        // Offset lifts it; a revolute angle turns it about the fixed axis.
        let v = JointValues {
            offset: 2.0,
            angle: FRAC_PI_2,
            ..Default::default()
        };
        let t2 = joint_transform(&m, &f, JointKind::Revolute, &v, false, false);
        close(t2.point(m.origin), Point3::new(0.0, 0.0, 7.0));
        let side = Point3::new(11.0, 0.0, 0.0);
        let p0 = t.point(side) - f.origin;
        let p1 = t2.point(side) - f.origin - Vec3::Z * 2.0;
        assert!((p0.dot(p1)).abs() < 1e-9, "a quarter turn");
        assert!((p0.length() - p1.length()).abs() < 1e-9);
    }

    #[test]
    fn flip_keeps_the_axes_the_same_way() {
        let m = Frame::from_normal(Point3::ZERO, Vec3::Z);
        let f = Frame::from_normal(Point3::new(0.0, 0.0, 5.0), Vec3::Z);
        let t = joint_transform(
            &m,
            &f,
            JointKind::Rigid,
            &JointValues::default(),
            true,
            false,
        );
        assert!((t.vector(Vec3::Z) - Vec3::Z).length() < 1e-9);
        let t = joint_transform(
            &m,
            &f,
            JointKind::Rigid,
            &JointValues::default(),
            false,
            false,
        );
        assert!((t.vector(Vec3::Z) + Vec3::Z).length() < 1e-9);
    }

    #[test]
    fn slider_and_as_built_moves() {
        let f = Frame::from_normal(Point3::new(1.0, 2.0, 3.0), Vec3::X);
        let v = JointValues {
            slide: 4.0,
            ..Default::default()
        };
        // As built: nothing moves at zero, the slide moves along the axis.
        let t0 = joint_transform(
            &f,
            &f,
            JointKind::Slider,
            &JointValues::default(),
            false,
            true,
        );
        close(
            t0.point(Point3::new(7.0, 8.0, 9.0)),
            Point3::new(7.0, 8.0, 9.0),
        );
        let t = joint_transform(&f, &f, JointKind::Slider, &v, false, true);
        close(
            t.point(Point3::new(7.0, 8.0, 9.0)),
            Point3::new(11.0, 8.0, 9.0),
        );
        assert_eq!(v.primary(JointKind::Slider), 4.0);
        assert_eq!(v.primary(JointKind::Rigid), 0.0);
    }
}
