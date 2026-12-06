//! Construction geometry (the CONSTRUCT panel): planes, axes and
//! points defined from other geometry. Every method of the
//! Construction Geometry dialog is a function here; the document resolves
//! its references (faces, edges, vertices, sketch entities, origin and
//! construction geometry) into [`Geom`] values and calls them.

use crate::{ModelError, ModelResult};
use cad_geom::{Curve3, Surface};
use cad_math::{Frame, Interval, Point3, Tolerance, Transform, Vec3};

/// A resolved geometric input.
#[derive(Clone, Debug)]
pub enum Geom {
    /// A point (vertex, sketch point, construction point, picked location).
    Point(Point3),
    /// An unbounded line (construction or origin axis). `reference` is the
    /// normal of a plane the line lies in (the 0° plane of Plane at Angle).
    Line {
        /// A point on the line.
        origin: Point3,
        /// Unit direction.
        dir: Vec3,
        /// Normal of a plane containing the line.
        reference: Option<Vec3>,
    },
    /// A plane (origin, construction or planar face), `z` its normal.
    Plane(Frame),
    /// A curve: an edge or a sketch curve over its interval. `reference` is
    /// the normal of a plane it lies in (a planar face next to the edge, the
    /// sketch plane).
    Curve {
        /// The curve.
        curve: Curve3,
        /// Its range.
        interval: Interval,
        /// Normal of a plane containing it.
        reference: Option<Vec3>,
    },
    /// A curved face: its surface, orientation and a point on the face.
    Face {
        /// Surface.
        surface: Surface,
        /// The face normal follows the surface normal.
        same_sense: bool,
        /// A point inside the face.
        at: Point3,
    },
}

impl Geom {
    /// What it is, for messages.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Geom::Point(_) => "a point",
            Geom::Line { .. } => "an axis",
            Geom::Plane(_) => "a plane",
            Geom::Curve { curve, .. } => match curve {
                Curve3::Line(_) => "a line",
                Curve3::Circle(_) => "a circle",
                _ => "a curve",
            },
            Geom::Face { .. } => "a curved face",
        }
    }

    /// As a line: an axis or a straight edge or sketch line.
    pub fn line(&self) -> Option<(Point3, Vec3, Option<Vec3>)> {
        match self {
            Geom::Line {
                origin,
                dir,
                reference,
            } => Some((*origin, *dir, *reference)),
            Geom::Curve {
                curve: Curve3::Line(l),
                interval,
                reference,
            } => Some((
                l.origin + l.dir * interval.t0,
                l.dir.try_normalize()?,
                *reference,
            )),
            _ => None,
        }
    }

    /// As a point.
    pub fn point(&self) -> Option<Point3> {
        match self {
            Geom::Point(p) => Some(*p),
            _ => None,
        }
    }

    /// As a plane.
    pub fn plane(&self) -> Option<Frame> {
        match self {
            Geom::Plane(f) => Some(*f),
            _ => None,
        }
    }
}

/// A construction axis: a point on it and its unit direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    /// A point on the axis.
    pub origin: Point3,
    /// Unit direction.
    pub dir: Vec3,
}

fn bad(msg: impl Into<String>) -> ModelError {
    ModelError::Degenerate(msg.into())
}

fn need_plane(g: &Geom, what: &str) -> ModelResult<Frame> {
    g.plane().ok_or_else(|| {
        bad(format!(
            "{what} must be a plane or planar face, not {}",
            g.kind_name()
        ))
    })
}

fn need_line(g: &Geom, what: &str) -> ModelResult<(Point3, Vec3, Option<Vec3>)> {
    g.line().ok_or_else(|| {
        bad(format!(
            "{what} must be a straight edge, sketch line or axis, not {}",
            g.kind_name()
        ))
    })
}

fn need_point(g: &Geom, what: &str) -> ModelResult<Point3> {
    g.point().ok_or_else(|| {
        bad(format!(
            "{what} must be a point or vertex, not {}",
            g.kind_name()
        ))
    })
}

/// Solves `a·x = d` for three plane normals `a` (rows).
fn solve3(n: [Vec3; 3], d: [f64; 3]) -> Option<Point3> {
    let det = n[0].dot(n[1].cross(n[2]));
    if det.abs() < 1e-12 {
        return None;
    }
    Some((n[1].cross(n[2]) * d[0] + n[2].cross(n[0]) * d[1] + n[0].cross(n[1]) * d[2]) / det)
}

/// The line where two planes meet.
fn planes_line(a: &Frame, b: &Frame) -> Option<Axis> {
    let dir = a.z.cross(b.z);
    if dir.length() < 1e-9 {
        return None;
    }
    let dir = dir.normalize();
    let p = solve3(
        [a.z, b.z, dir],
        [a.z.dot(a.origin), b.z.dot(b.origin), dir.dot(a.origin)],
    )?;
    Some(Axis { origin: p, dir })
}

// ---------------------------------------------------------------------
// Planes
// ---------------------------------------------------------------------

/// Offset Plane: the base moved along its normal.
pub fn offset_plane(base: &Frame, distance: f64) -> Frame {
    base.translated(base.z * distance)
}

/// Offset Plane, To Object: parallel to the base through a point, then
/// moved by `offset`.
pub fn offset_plane_through(base: &Frame, p: Point3, offset: f64) -> Frame {
    base.translated(base.z * (base.z.dot(p - base.origin) + offset))
}

/// Plane at Angle: contains a line, turned by `angle` (radians) about it
/// from the line's reference plane (a sketch line's sketch, an edge's
/// planar face).
pub fn plane_at_angle(line: &Geom, angle: f64) -> ModelResult<Frame> {
    let (o, d, reference) = need_line(line, "the line")?;
    let n0 = reference
        .map(|n| n - d * n.dot(d))
        .and_then(|n| n.try_normalize())
        .unwrap_or_else(|| Frame::from_normal(o, d).y);
    let n = n0 * angle.cos() + d.cross(n0) * angle.sin();
    Ok(Frame {
        origin: o,
        x: d,
        y: n.cross(d),
        z: n,
    })
}

/// Tangent Plane: tangent to a cylinder, cone, sphere or torus. Without a
/// reference it touches the face where the face is picked (its interior
/// point); a point reference fixes the touching line through that point,
/// a plane reference makes 0° the plane parallel to it. `angle` turns the
/// touching line about the face's axis.
pub fn tangent_plane(face: &Geom, angle: f64, reference: Option<&Geom>) -> ModelResult<Frame> {
    let Geom::Face {
        surface,
        same_sense,
        at,
    } = face
    else {
        return Err(bad(format!(
            "the face must be a cylinder, cone, sphere or torus, not {}",
            face.kind_name()
        )));
    };
    let axis_frame = match surface {
        Surface::Cylinder(c) => c.frame,
        Surface::Cone(c) => c.frame,
        Surface::Sphere(s) => s.frame,
        Surface::Torus(t) => t.frame,
        _ => {
            return Err(bad("the face must be a cylinder, cone, sphere or torus"));
        }
    };
    let (mut u, v) = match reference {
        None => surface.closest_point(*at),
        Some(Geom::Point(p)) => surface.closest_point(*p),
        Some(Geom::Plane(pl)) => {
            let (_, v) = surface.closest_point(*at);
            let z = axis_frame.z;
            let r = (pl.z - z * pl.z.dot(z))
                .try_normalize()
                .ok_or_else(|| bad("the reference plane is square to the face's axis"))?;
            (r.dot(axis_frame.y).atan2(r.dot(axis_frame.x)), v)
        }
        Some(g) => {
            return Err(bad(format!(
                "the reference must be a point or a plane, not {}",
                g.kind_name()
            )));
        }
    };
    u += angle;
    let d = surface.derivs(u, v);
    let n = surface.normal(u, v) * if *same_sense { 1.0 } else { -1.0 };
    Ok(Frame::from_normal_x(d.p, n, d.dv))
}

/// Midplane: halfway between two parallel planes, or bisecting the angle
/// of two that meet (the bisector whose points are equally far behind
/// both, which for two faces of a wedge runs through the wedge).
pub fn midplane(a: &Geom, b: &Geom) -> ModelResult<Frame> {
    let a = need_plane(a, "the first plane")?;
    let b = need_plane(b, "the second plane")?;
    match planes_line(&a, &b) {
        None => {
            let half = (a.z.dot(b.origin) - a.z.dot(a.origin)) / 2.0;
            Ok(a.translated(a.z * half))
        }
        Some(line) => {
            let n = (a.z - b.z).normalize();
            let origin = line.origin + line.dir * line.dir.dot(a.origin - line.origin);
            Ok(Frame::from_normal_x(origin, n, line.dir))
        }
    }
}

/// Plane Through Two Edges: the plane holding two coplanar lines.
pub fn plane_two_edges(a: &Geom, b: &Geom, tol: &Tolerance) -> ModelResult<Frame> {
    let (o1, d1, _) = need_line(a, "the first edge")?;
    let (o2, d2, _) = need_line(b, "the second edge")?;
    let mut n = d1.cross(d2);
    if n.length() < 1e-9 {
        n = d1.cross(o2 - o1);
        if n.length() < tol.linear {
            return Err(bad("the two lines are the same line"));
        }
    }
    let n = n.normalize();
    if n.dot(o2 - o1).abs() > tol.linear * 1e3 {
        return Err(bad("the two lines do not lie in one plane"));
    }
    Ok(Frame::from_normal_x(o1, n, d1))
}

/// Plane Through Three Points: the first point is the origin, the second
/// sets `x`.
pub fn plane_three_points(a: &Geom, b: &Geom, c: &Geom, tol: &Tolerance) -> ModelResult<Frame> {
    let (p1, p2, p3) = (
        need_point(a, "point 1")?,
        need_point(b, "point 2")?,
        need_point(c, "point 3")?,
    );
    let n = (p2 - p1).cross(p3 - p1);
    if n.length() <= tol.linear * (p2 - p1).length().max((p3 - p1).length()).max(1.0) {
        return Err(bad("the three points are in line"));
    }
    Ok(Frame::from_normal_x(p1, n, p2 - p1))
}

/// The foot of `p` on a plane or face, with the face directions there.
fn foot(face: &Geom, p: Point3) -> ModelResult<(Point3, Vec3, Vec3, Vec3)> {
    match face {
        Geom::Plane(f) => {
            let q = p - f.z * f.z.dot(p - f.origin);
            Ok((q, f.z, f.x, f.y))
        }
        Geom::Face {
            surface,
            same_sense,
            ..
        } => {
            let (u, v) = surface.closest_point(p);
            let d = surface.derivs(u, v);
            let n = surface.normal(u, v) * if *same_sense { 1.0 } else { -1.0 };
            let du =
                d.du.try_normalize()
                    .unwrap_or_else(|| Frame::from_normal(d.p, n).x);
            let dv = d.dv.try_normalize().unwrap_or_else(|| n.cross(du));
            Ok((d.p, n, du, dv))
        }
        g => Err(bad(format!(
            "the face must be a face or plane, not {}",
            g.kind_name()
        ))),
    }
}

/// Perpendicular Plane: square to a face or plane at a location,
/// containing the face's U (or V) direction there, moved `distance` along
/// its normal.
pub fn perpendicular_plane(
    face: &Geom,
    location: Point3,
    along_v: bool,
    distance: f64,
) -> ModelResult<Frame> {
    let (p, n, du, dv) = foot(face, location)?;
    let d = if along_v { dv } else { du };
    let z = d.cross(n).normalize();
    Ok(Frame {
        origin: p + z * distance,
        x: d,
        y: z.cross(d),
        z,
    })
}

/// A point and unit tangent `distance` along a path (a fraction 0..1 when
/// `proportional`, else a length). Past either end the path continues
/// straight along its end tangent.
pub fn path_point(path: &Geom, distance: f64, proportional: bool) -> ModelResult<(Point3, Vec3)> {
    let (curve, iv) = match path {
        Geom::Line { origin, dir, .. } => {
            // An axis has no end to take a fraction of: the distance is a
            // length from its point whatever the type.
            let _ = proportional;
            return Ok((*origin + *dir * distance, *dir));
        }
        Geom::Curve {
            curve, interval, ..
        } => (curve, *interval),
        g => {
            return Err(bad(format!(
                "the path must be an edge, sketch curve or axis, not {}",
                g.kind_name()
            )));
        }
    };
    let length = curve.length(iv);
    if length <= 1e-12 {
        return Err(bad("the path has no length"));
    }
    let s = if proportional {
        distance * length
    } else {
        distance
    };
    if s < 0.0 {
        let t = curve.tangent(iv.t0).normalize();
        return Ok((curve.eval(iv.t0) + t * s, t));
    }
    if s > length {
        let t = curve.tangent(iv.t1).normalize();
        return Ok((curve.eval(iv.t1) + t * (s - length), t));
    }
    let t = param_at_length(curve, iv, s);
    Ok((curve.eval(t), curve.tangent(t).normalize()))
}

/// The parameter `s` along a curve from `iv.t0`: exact for lines and
/// circles, by bisection on the arc length otherwise.
fn param_at_length(curve: &Curve3, iv: Interval, s: f64) -> f64 {
    match curve {
        Curve3::Line(l) => iv.t0 + s / l.dir.length(),
        Curve3::Circle(c) => iv.t0 + s / c.radius,
        _ => {
            let (mut lo, mut hi) = (iv.t0, iv.t1);
            for _ in 0..60 {
                let mid = 0.5 * (lo + hi);
                if curve.length(Interval::new(iv.t0, mid)) < s {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            0.5 * (lo + hi)
        }
    }
}

/// Plane Along Path: normal to the path at a distance along it.
pub fn plane_along_path(path: &Geom, distance: f64, proportional: bool) -> ModelResult<Frame> {
    let (p, t) = path_point(path, distance, proportional)?;
    let x_hint = match path {
        Geom::Curve {
            reference: Some(n), ..
        }
        | Geom::Line {
            reference: Some(n), ..
        } => *n,
        _ => Frame::from_normal(p, t).x,
    };
    Ok(Frame::from_normal_x(p, t, x_hint))
}

/// A direction from a UCS alignment input: along a line or axis, normal
/// to a plane, the axis of a round face or circular edge.
pub fn direction_of(g: &Geom) -> ModelResult<Vec3> {
    if let Some((_, d, _)) = g.line() {
        return Ok(d);
    }
    match g {
        Geom::Plane(f) => Ok(f.z),
        Geom::Face { .. }
        | Geom::Curve {
            curve: Curve3::Circle(_),
            ..
        } => axis_through_face(g).map(|a| a.dir),
        g => Err(bad(format!("{} gives no direction", g.kind_name()))),
    }
}

/// User Coordinate System: a frame at `origin`, its Z (and X) aligned to
/// directions when given (else the world's), turned about its own X, Y
/// and Z by `angles` (radians, in that order) and moved by `offsets`
/// along the turned axes.
pub fn ucs(
    origin: Point3,
    z_dir: Option<Vec3>,
    x_dir: Option<Vec3>,
    angles: [f64; 3],
    offsets: [f64; 3],
) -> ModelResult<Frame> {
    let z = z_dir
        .unwrap_or(Vec3::Z)
        .try_normalize()
        .ok_or_else(|| bad("the Z direction is zero"))?;
    let mut f = Frame::from_normal_x(origin, z, x_dir.unwrap_or(Vec3::X));
    for (i, a) in angles.iter().enumerate() {
        if *a == 0.0 {
            continue;
        }
        let axis = [f.x, f.y, f.z][i];
        f = f.transformed(&cad_math::Transform::rotation_about(f.origin, axis, *a));
    }
    Ok(f.translated(f.x * offsets[0] + f.y * offsets[1] + f.z * offsets[2]))
}

// ---------------------------------------------------------------------
// Axes
// ---------------------------------------------------------------------

/// Axis Through Cylinder/Cone/Torus (or the axis of a circular edge).
pub fn axis_through_face(face: &Geom) -> ModelResult<Axis> {
    let frame = match face {
        Geom::Face { surface, .. } => match surface {
            Surface::Cylinder(c) => c.frame,
            Surface::Cone(c) => c.frame,
            Surface::Torus(t) => t.frame,
            Surface::Sphere(s) => s.frame,
            _ => return Err(bad("the face has no axis")),
        },
        Geom::Curve {
            curve: Curve3::Circle(c),
            ..
        } => c.frame,
        g => {
            return Err(bad(format!(
                "pick a cylinder, cone or torus face or a circular edge, not {}",
                g.kind_name()
            )));
        }
    };
    Ok(Axis {
        origin: frame.origin,
        dir: frame.z,
    })
}

/// Axis Perpendicular To Face: normal to a face or plane through a
/// location on it (projected onto it).
pub fn axis_normal_to_face(face: &Geom, location: Point3) -> ModelResult<Axis> {
    let (p, n, _, _) = foot(face, location)?;
    Ok(Axis { origin: p, dir: n })
}

/// Axis Through Two Planes: where they meet.
pub fn axis_two_planes(a: &Geom, b: &Geom) -> ModelResult<Axis> {
    let a = need_plane(a, "the first plane")?;
    let b = need_plane(b, "the second plane")?;
    planes_line(&a, &b).ok_or_else(|| bad("the planes are parallel"))
}

/// Axis Through Two Points.
pub fn axis_two_points(a: &Geom, b: &Geom, tol: &Tolerance) -> ModelResult<Axis> {
    let p = need_point(a, "point 1")?;
    let q = need_point(b, "point 2")?;
    if p.distance(q) <= tol.linear {
        return Err(bad("the points coincide"));
    }
    Ok(Axis {
        origin: p,
        dir: (q - p).normalize(),
    })
}

/// Axis Through Edge: along a straight edge, sketch line or axis (a
/// circular edge gives its axis).
pub fn axis_through_edge(edge: &Geom) -> ModelResult<Axis> {
    if let Some((origin, dir, _)) = edge.line() {
        return Ok(Axis { origin, dir });
    }
    if let Geom::Curve {
        curve: Curve3::Circle(_),
        ..
    } = edge
    {
        return axis_through_face(edge);
    }
    Err(bad(format!(
        "the edge must be straight, not {}",
        edge.kind_name()
    )))
}

// ---------------------------------------------------------------------
// Points
// ---------------------------------------------------------------------

/// Point Through Two Edges: where two lines (extended) cross.
pub fn point_two_edges(a: &Geom, b: &Geom, tol: &Tolerance) -> ModelResult<Point3> {
    let (o1, d1, _) = need_line(a, "the first edge")?;
    let (o2, d2, _) = need_line(b, "the second edge")?;
    let n = d1.cross(d2);
    let nn = n.length_squared();
    if nn < 1e-18 {
        return Err(bad("the lines are parallel"));
    }
    let w = o2 - o1;
    let t1 = w.cross(d2).dot(n) / nn;
    let t2 = w.cross(d1).dot(n) / nn;
    let (p1, p2) = (o1 + d1 * t1, o2 + d2 * t2);
    if p1.distance(p2) > tol.linear * 1e3 {
        return Err(bad("the lines do not meet"));
    }
    Ok((p1 + p2) * 0.5)
}

/// Point Through Three Planes.
pub fn point_three_planes(a: &Geom, b: &Geom, c: &Geom) -> ModelResult<Point3> {
    let f = [
        need_plane(a, "plane 1")?,
        need_plane(b, "plane 2")?,
        need_plane(c, "plane 3")?,
    ];
    solve3(
        [f[0].z, f[1].z, f[2].z],
        [
            f[0].z.dot(f[0].origin),
            f[1].z.dot(f[1].origin),
            f[2].z.dot(f[2].origin),
        ],
    )
    .ok_or_else(|| bad("the planes do not meet in one point"))
}

/// Point at Center of Circle/Sphere/Torus (also arcs and ellipses).
pub fn point_center(entity: &Geom) -> ModelResult<Point3> {
    match entity {
        Geom::Curve { curve, .. } => match curve {
            Curve3::Circle(c) => Ok(c.frame.origin),
            Curve3::Ellipse(e) => Ok(e.frame.origin),
            _ => Err(bad("the curve has no centre")),
        },
        Geom::Face { surface, .. } => match surface {
            Surface::Sphere(s) => Ok(s.frame.origin),
            Surface::Torus(t) => Ok(t.frame.origin),
            _ => Err(bad("pick a sphere or torus face, or a circular edge")),
        },
        g => Err(bad(format!("{} has no centre", g.kind_name()))),
    }
}

/// Point at Edge and Plane: where a line (extended) pierces a plane.
pub fn point_edge_plane(line: &Geom, plane: &Geom) -> ModelResult<Point3> {
    let (o, d, _) = need_line(line, "the edge")?;
    let f = need_plane(plane, "the plane")?;
    let den = f.z.dot(d);
    if den.abs() < 1e-9 {
        return Err(bad("the line is parallel to the plane"));
    }
    Ok(o + d * (f.z.dot(f.origin - o) / den))
}

/// Point Along Path.
pub fn point_along_path(path: &Geom, distance: f64, proportional: bool) -> ModelResult<Point3> {
    path_point(path, distance, proportional).map(|(p, _)| p)
}

// ---------------------------------------------------------------------
// Align
// ---------------------------------------------------------------------

/// What a geometry contributes to Align: a point, a direction through a
/// point (lines, circle axes) or a plane.
enum Anchor {
    Point(Point3),
    Line(Point3, Vec3),
    Plane(Point3, Vec3),
}

fn anchor(g: &Geom) -> ModelResult<Anchor> {
    Ok(match g {
        Geom::Point(p) => Anchor::Point(*p),
        Geom::Plane(f) => Anchor::Plane(f.origin, f.z),
        Geom::Line { origin, dir, .. } => Anchor::Line(*origin, *dir),
        Geom::Curve {
            curve: Curve3::Line(l),
            ..
        } => Anchor::Line(l.origin, l.dir),
        Geom::Curve {
            curve: Curve3::Circle(c),
            ..
        } => Anchor::Line(c.center(), c.normal()),
        Geom::Curve { .. } => {
            return Err(bad("Align takes points, lines, circles and planes"));
        }
        Geom::Face { surface, .. } => match surface {
            Surface::Cylinder(c) => Anchor::Line(c.frame.origin, c.frame.z),
            Surface::Cone(c) => Anchor::Line(c.frame.origin, c.frame.z),
            Surface::Sphere(s) => Anchor::Point(s.frame.origin),
            _ => return Err(bad("Align takes points, lines, circles and planes")),
        },
    })
}

/// The rotation turning unit `a` onto unit `b` (about a perpendicular
/// axis when they are opposite).
fn rotate_onto(a: Vec3, b: Vec3) -> Transform {
    let axis = a.cross(b);
    let s = axis.length();
    let c = a.dot(b);
    if s < 1e-12 {
        if c > 0.0 {
            return Transform::IDENTITY;
        }
        let perp = if a.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
        return Transform::rotation(a.cross(perp).normalize(), std::f64::consts::PI);
    }
    Transform::rotation(axis / s, s.atan2(c))
}

/// `r` (about the origin) turned about `p` instead.
fn about(p: Point3, r: Transform) -> Transform {
    Transform::translation(p) * r * Transform::translation(-p)
}

/// Align (MODIFY > Align): the rigid motion taking `from` (on the bodies to
/// move) onto `to`. Planes become coplanar facing each other (the same way
/// with `flip`), lines and circle axes collinear (circle centres meet),
/// points coincide; a point goes onto a line or plane.
pub fn align_transform(from: &Geom, to: &Geom, flip: bool) -> ModelResult<Transform> {
    let (a, b) = (anchor(from)?, anchor(to)?);
    Ok(match (a, b) {
        (Anchor::Point(p), Anchor::Point(q)) => Transform::translation(q - p),
        (Anchor::Point(p), Anchor::Line(o, d)) => {
            let foot = o + d * (p - o).dot(d);
            Transform::translation(foot - p)
        }
        (Anchor::Point(p), Anchor::Plane(o, n)) => Transform::translation(n * (o - p).dot(n)),
        (Anchor::Plane(p, n), Anchor::Plane(o, m)) => {
            let target = if flip { m } else { -m };
            // Turned about its own point, so the body stays near it.
            let rot = about(p, rotate_onto(n, target));
            Transform::translation(m * (o - p).dot(m)) * rot
        }
        (Anchor::Line(p, d), Anchor::Line(o, e)) => {
            let target = if flip { -e } else { e };
            let rot = about(p, rotate_onto(d, target));
            let p2 = p;
            // Circles and points on the axes meet; a line slides onto the
            // other along the shortest way.
            let foot = o + e * (p2 - o).dot(e);
            let shift = match (from, to) {
                (
                    Geom::Curve {
                        curve: Curve3::Circle(_),
                        ..
                    },
                    _,
                )
                | (
                    _,
                    Geom::Curve {
                        curve: Curve3::Circle(_),
                        ..
                    },
                ) => o - p2,
                _ => foot - p2,
            };
            Transform::translation(shift) * rot
        }
        (Anchor::Line(p, d), Anchor::Plane(o, m)) => {
            // The line lies down in the plane.
            let along = (d - m * d.dot(m)).try_normalize().unwrap_or_else(|| {
                if m.x.abs() < 0.9 {
                    m.cross(Vec3::X)
                } else {
                    m.cross(Vec3::Y)
                }
                .normalize()
            });
            let rot = about(p, rotate_onto(d, if flip { -along } else { along }));
            Transform::translation(m * (o - p).dot(m)) * rot
        }
        _ => {
            return Err(bad(
                "align a point to a point, line or plane; a line to a line or plane; a plane \
                 to a plane",
            ));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_geom::{Circle3, Line3};
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    fn tol() -> Tolerance {
        Tolerance::default()
    }

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-9
    }

    fn world(z: Vec3, origin: Point3) -> Geom {
        Geom::Plane(Frame::from_normal(origin, z))
    }

    fn line(o: Point3, d: Vec3) -> Geom {
        Geom::Line {
            origin: o,
            dir: d.normalize(),
            reference: None,
        }
    }

    fn edge(a: Point3, b: Point3) -> Geom {
        Geom::Curve {
            curve: Curve3::Line(Line3 {
                origin: a,
                dir: (b - a).normalize(),
            }),
            interval: Interval::new(0.0, a.distance(b)),
            reference: Some(Vec3::Z),
        }
    }

    #[test]
    fn planes_by_offset_angle_midplane_edges_and_points() {
        let xy = Frame::from_normal(Point3::ZERO, Vec3::Z);
        assert!(near(
            offset_plane(&xy, 5.0).origin,
            Vec3::new(0.0, 0.0, 5.0)
        ));
        let p = offset_plane_through(&xy, Point3::new(3.0, 4.0, 7.0), 1.0);
        assert!((p.origin.z - 8.0).abs() < 1e-12 && near(p.z, Vec3::Z));
        // 0° lies in the line's reference plane, 90° stands on it.
        let x_axis = Geom::Line {
            origin: Point3::ZERO,
            dir: Vec3::X,
            reference: Some(Vec3::Z),
        };
        assert!(near(plane_at_angle(&x_axis, 0.0).unwrap().z, Vec3::Z));
        assert!(near(
            plane_at_angle(&x_axis, FRAC_PI_2).unwrap().z,
            -Vec3::Y
        ));
        // Midplane of two parallel planes, and the bisector of XY and YZ.
        let m = midplane(
            &world(Vec3::Z, Point3::ZERO),
            &world(Vec3::Z, Point3::new(0.0, 0.0, 10.0)),
        )
        .unwrap();
        assert!((m.origin.z - 5.0).abs() < 1e-12);
        let b = midplane(&world(Vec3::Z, Point3::ZERO), &world(Vec3::X, Point3::ZERO)).unwrap();
        assert!(near(b.z, (Vec3::Z - Vec3::X).normalize()));
        assert!(b.z.dot(b.origin).abs() < 1e-12);
        // Two edges of a square, three corners of it.
        let e = plane_two_edges(
            &edge(Point3::ZERO, Point3::new(10.0, 0.0, 2.0)),
            &edge(Point3::new(0.0, 5.0, 0.0), Point3::new(10.0, 5.0, 2.0)),
            &tol(),
        )
        .unwrap();
        assert!(near(e.z.abs(), Vec3::new(2.0, 0.0, 10.0).normalize().abs()));
        assert!(
            plane_two_edges(
                &edge(Point3::ZERO, Point3::X),
                &edge(Point3::new(0.0, 1.0, 1.0), Point3::new(0.0, 2.0, 1.0)),
                &tol()
            )
            .is_err()
        );
        let t = plane_three_points(
            &Geom::Point(Point3::new(1.0, 1.0, 3.0)),
            &Geom::Point(Point3::new(2.0, 1.0, 3.0)),
            &Geom::Point(Point3::new(1.0, 2.0, 3.0)),
            &tol(),
        )
        .unwrap();
        assert!(
            near(t.z, Vec3::Z) && near(t.x, Vec3::X) && near(t.origin, Vec3::new(1.0, 1.0, 3.0))
        );
        assert!(
            plane_three_points(
                &Geom::Point(Point3::ZERO),
                &Geom::Point(Point3::X),
                &Geom::Point(Point3::X * 2.0),
                &tol()
            )
            .is_err()
        );
    }

    #[test]
    fn tangent_and_perpendicular_planes_on_a_cylinder() {
        let cyl = Geom::Face {
            surface: Surface::cylinder(Frame::IDENTITY, 5.0),
            same_sense: true,
            at: Point3::new(5.0, 0.0, 3.0),
        };
        let t = tangent_plane(&cyl, 0.0, None).unwrap();
        assert!(near(t.z, Vec3::X) && (t.origin.x - 5.0).abs() < 1e-9);
        let t = tangent_plane(&cyl, FRAC_PI_2, None).unwrap();
        assert!(near(t.z, Vec3::Y) && (t.origin.y - 5.0).abs() < 1e-9);
        // Through a point: the touching line passes through it.
        let p = Point3::new(0.0, -5.0, 2.0);
        let t = tangent_plane(&cyl, 0.0, Some(&Geom::Point(p))).unwrap();
        assert!(t.z.dot(p - t.origin).abs() < 1e-9 && near(t.z, -Vec3::Y));
        // Parallel to a plane.
        let t = tangent_plane(
            &cyl,
            0.0,
            Some(&world(Vec3::new(1.0, 1.0, 0.0), Point3::ZERO)),
        )
        .unwrap();
        assert!(near(t.z, Vec3::new(1.0, 1.0, 0.0).normalize()));
        // Square to the XY plane at a point, holding X.
        let xy = world(Vec3::Z, Point3::ZERO);
        let q = perpendicular_plane(&xy, Point3::new(2.0, 3.0, 9.0), false, 1.0).unwrap();
        assert!(
            near(q.z, -Vec3::Y) && near(q.origin, Vec3::new(2.0, 2.0, 0.0)),
            "{q:?}"
        );
        // Sphere: tangent at a reference point.
        let sph = Geom::Face {
            surface: Surface::sphere(Frame::IDENTITY, 2.0),
            same_sense: true,
            at: Point3::new(2.0, 0.0, 0.0),
        };
        let s = tangent_plane(&sph, 0.0, Some(&Geom::Point(Point3::new(0.0, 0.0, 9.0)))).unwrap();
        assert!(near(s.z, Vec3::Z) && near(s.origin, Vec3::new(0.0, 0.0, 2.0)));
    }

    #[test]
    fn along_a_path_proportional_and_physical() {
        let arc = Geom::Curve {
            curve: Curve3::Circle(Circle3 {
                frame: Frame::IDENTITY,
                radius: 4.0,
            }),
            interval: Interval::new(0.0, PI),
            reference: Some(Vec3::Z),
        };
        let f = plane_along_path(&arc, 0.5, true).unwrap();
        assert!(near(f.origin, Vec3::new(0.0, 4.0, 0.0)) && near(f.z, -Vec3::X));
        let p = point_along_path(&arc, 4.0 * FRAC_PI_4, false).unwrap();
        let want = Vec3::new(4.0 * FRAC_PI_4.cos(), 4.0 * FRAC_PI_4.sin(), 0.0);
        assert!(p.distance(want) < 1e-6, "{p:?}");
        // Past the end: straight on along the end tangent.
        let p = point_along_path(&edge(Point3::ZERO, Point3::X * 10.0), 1.5, true).unwrap();
        assert!(near(p, Vec3::X * 15.0));
    }

    #[test]
    fn a_ucs_aligned_turned_and_moved() {
        let f = ucs(Point3::new(1.0, 2.0, 3.0), None, None, [0.0; 3], [0.0; 3]).unwrap();
        assert!(near(f.x, Vec3::X) && near(f.z, Vec3::Z));
        // Z along world X, X along world Y.
        let f = ucs(
            Point3::ZERO,
            Some(Vec3::X),
            Some(Vec3::Y),
            [0.0; 3],
            [0.0; 3],
        )
        .unwrap();
        assert!(near(f.z, Vec3::X) && near(f.x, Vec3::Y) && near(f.y, Vec3::Z));
        // 90° about its Z, then 5 along its (new) X.
        let f = ucs(
            Point3::ZERO,
            None,
            None,
            [0.0, 0.0, FRAC_PI_2],
            [5.0, 0.0, 0.0],
        )
        .unwrap();
        assert!(near(f.x, Vec3::Y) && near(f.origin, Vec3::new(0.0, 5.0, 0.0)));
        assert!(near(
            direction_of(&line(Point3::ZERO, Vec3::Y)).unwrap(),
            Vec3::Y
        ));
    }

    #[test]
    fn axes_and_points() {
        let cyl = Geom::Face {
            surface: Surface::cylinder(
                Frame::from_normal(Point3::new(1.0, 2.0, 0.0), Vec3::Y),
                5.0,
            ),
            same_sense: true,
            at: Point3::ZERO,
        };
        let a = axis_through_face(&cyl).unwrap();
        assert!(near(a.dir, Vec3::Y) && near(a.origin, Vec3::new(1.0, 2.0, 0.0)));
        let xy = world(Vec3::Z, Point3::ZERO);
        let yz = world(Vec3::X, Point3::new(3.0, 0.0, 0.0));
        let n = axis_normal_to_face(&xy, Point3::new(4.0, 5.0, 6.0)).unwrap();
        assert!(near(n.origin, Vec3::new(4.0, 5.0, 0.0)) && near(n.dir, Vec3::Z));
        let ab = axis_two_planes(&xy, &yz).unwrap();
        assert!(near(ab.dir.abs(), Vec3::Y));
        assert!((ab.origin.x - 3.0).abs() < 1e-12 && ab.origin.z.abs() < 1e-12);
        assert!(axis_two_planes(&xy, &world(Vec3::Z, Point3::Z)).is_err());
        let tp = axis_two_points(
            &Geom::Point(Point3::ZERO),
            &Geom::Point(Point3::Z * 3.0),
            &tol(),
        );
        assert!(near(tp.unwrap().dir, Vec3::Z));
        let te = axis_through_edge(&edge(Point3::X, Point3::new(1.0, 4.0, 0.0))).unwrap();
        assert!(near(te.dir, Vec3::Y));
        // Points.
        let p = point_two_edges(
            &line(Point3::ZERO, Vec3::X),
            &edge(Point3::new(2.0, -1.0, 0.0), Point3::new(2.0, 1.0, 0.0)),
            &tol(),
        )
        .unwrap();
        assert!(near(p, Vec3::new(2.0, 0.0, 0.0)));
        assert!(
            point_two_edges(
                &line(Point3::ZERO, Vec3::X),
                &line(Point3::Z, Vec3::Y),
                &tol()
            )
            .is_err()
        );
        let p = point_three_planes(&xy, &yz, &world(Vec3::Y, Point3::new(0.0, 7.0, 0.0))).unwrap();
        assert!(near(p, Vec3::new(3.0, 7.0, 0.0)));
        let c = point_center(&Geom::Face {
            surface: Surface::torus(
                Frame::from_normal(Point3::new(0.0, 0.0, 4.0), Vec3::Z),
                5.0,
                1.0,
            ),
            same_sense: true,
            at: Point3::ZERO,
        })
        .unwrap();
        assert!(near(c, Vec3::new(0.0, 0.0, 4.0)));
        let ep = point_edge_plane(&line(Point3::new(1.0, 1.0, 5.0), Vec3::Z), &xy).unwrap();
        assert!(near(ep, Vec3::new(1.0, 1.0, 0.0)));
        assert!(point_edge_plane(&line(Point3::Z, Vec3::X), &xy).is_err());
    }
}
