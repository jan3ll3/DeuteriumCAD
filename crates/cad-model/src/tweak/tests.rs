//! Offset Face, Shell, Draft and Replace Face against analytic volumes.

use super::*;
use crate::hole::{HoleHead, HoleSpec, drill};
use cad_brep::primitives::{box_body, cylinder_body};
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate_with_cache;
use cad_brep::validate;
use cad_geom::TessTol;
use cad_math::{Tolerance, Vec2};
use std::f64::consts::PI;

fn fine() -> TessTol {
    TessTol {
        chord: 0.002,
        angle: 3f64.to_radians(),
        max_len: 0.0,
    }
}

fn volume(b: &Body) -> f64 {
    let issues = validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    let (mesh, _) = tessellate_with_cache(b, &fine());
    let v = mass_props(&mesh).volume;
    assert!(v > 0.0, "volume {v}");
    v
}

fn close(a: f64, b: f64, rel: f64) {
    assert!((a - b).abs() <= rel * b.abs(), "{a} vs {b}");
}

fn bx() -> Body {
    box_body(
        Point3::ZERO,
        Point3::new(20.0, 10.0, 5.0),
        1,
        Tolerance::default(),
    )
    .unwrap()
}

/// The face whose outward normal is `n` (planar faces).
fn face_along(b: &Body, n: Vec3) -> FaceId {
    b.faces
        .iter()
        .find(|(f, face)| {
            let (u, v) = face.surface.closest_point(Point3::ZERO);
            matches!(face.surface, Surface::Plane(_))
                && b.face_normal_at(*f, Vec2::new(u, v)).dot(n) > 0.999
        })
        .map(|(f, _)| f)
        .unwrap()
}

#[test]
fn offset_face_pulls_and_pushes_a_box() {
    let b = bx();
    let top = face_along(&b, Vec3::Z);
    let r = offset_face(&b, &[top], 3.0, 2).unwrap();
    close(volume(&r), 20.0 * 10.0 * 8.0, 1e-3);
    let side = face_along(&b, Vec3::X);
    let r = offset_face(&b, &[side], -2.0, 2).unwrap();
    close(volume(&r), 18.0 * 10.0 * 5.0, 1e-3);
    // Two faces at once.
    let r = offset_face(&b, &[top, side], 1.0, 2).unwrap();
    close(volume(&r), 21.0 * 10.0 * 6.0, 1e-3);
    // The faces keep their names.
    assert_eq!(r.faces[top].name, b.faces[top].name);
}

#[test]
fn offset_face_refuses_to_turn_a_body_inside_out() {
    let b = bx();
    let side = face_along(&b, Vec3::X);
    assert!(offset_face(&b, &[side], -25.0, 2).is_err());
    assert!(offset_face(&b, &[], 1.0, 2).is_err());
}

#[test]
fn offset_face_on_a_cylinder_end_and_side() {
    let b = cylinder_body(Frame::default(), 4.0, 10.0, 1, Tolerance::default()).unwrap();
    let top = face_along(&b, Vec3::Z);
    let r = offset_face(&b, &[top], 2.0, 2).unwrap();
    close(volume(&r), PI * 16.0 * 12.0, 1e-3);
    let side = b
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
        .map(|(f, _)| f)
        .unwrap();
    let r = offset_face(&b, &[side], 1.0, 2).unwrap();
    close(volume(&r), PI * 25.0 * 10.0, 1e-3);
}

#[test]
fn shell_inside_open_closed_and_outside() {
    let b = bx();
    let top = face_along(&b, Vec3::Z);
    let open = shell(&b, &[top], 1.0, ShellDirection::Inside, 2).unwrap();
    close(volume(&open), 1000.0 - 18.0 * 8.0 * 4.0, 1e-3);
    let closed = shell(&b, &[], 1.0, ShellDirection::Inside, 2).unwrap();
    close(volume(&closed), 1000.0 - 18.0 * 8.0 * 3.0, 1e-3);
    let outside = shell(&b, &[top], 1.0, ShellDirection::Outside, 2).unwrap();
    close(volume(&outside), 22.0 * 12.0 * 6.0 - 1000.0, 1e-3);
    assert!(shell(&b, &[top], 0.0, ShellDirection::Inside, 2).is_err());
    assert!(shell(&b, &[top], 6.0, ShellDirection::Inside, 2).is_err());
}

#[test]
fn shell_a_cylinder_open_at_the_top() {
    let b = cylinder_body(Frame::default(), 5.0, 10.0, 1, Tolerance::default()).unwrap();
    let top = face_along(&b, Vec3::Z);
    let r = shell(&b, &[top], 1.0, ShellDirection::Inside, 2).unwrap();
    close(volume(&r), PI * 25.0 * 10.0 - PI * 16.0 * 9.0, 1e-3);
}

#[test]
fn draft_tapers_the_walls_of_a_box() {
    let b = bx();
    let walls: Vec<FaceId> = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y]
        .into_iter()
        .map(|n| face_along(&b, n))
        .collect();
    let theta = 5f64.to_radians();
    let neutral = Plane::new(Point3::ZERO, Vec3::Z);
    let r = draft(&b, &walls, &neutral, theta, 2).unwrap();
    // ∫ (20 - 2tz)(10 - 2tz) dz over 0..5.
    let t = theta.tan();
    let h: f64 = 5.0;
    let exact = 200.0 * h - 2.0 * t * 30.0 * h * h / 2.0 + 4.0 * t * t * h.powi(3) / 3.0;
    close(volume(&r), exact, 1e-3);
    // The top cannot be drafted against its own normal.
    let top = face_along(&b, Vec3::Z);
    assert!(draft(&b, &[top], &neutral, theta, 2).is_err());
}

#[test]
fn draft_turns_a_cylinder_into_a_frustum() {
    let b = cylinder_body(Frame::default(), 5.0, 10.0, 1, Tolerance::default()).unwrap();
    let side = b
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
        .map(|(f, _)| f)
        .unwrap();
    let theta = 10f64.to_radians();
    let neutral = Plane::new(Point3::ZERO, Vec3::Z);
    let r = draft(&b, &[side], &neutral, theta, 2).unwrap();
    let (r0, r1) = (5.0, 5.0 - 10.0 * theta.tan());
    let exact = PI * 10.0 / 3.0 * (r0 * r0 + r0 * r1 + r1 * r1);
    close(volume(&r), exact, 1e-3);
}

#[test]
fn replace_face_moves_the_top_onto_a_plane() {
    let b = bx();
    let top = face_along(&b, Vec3::Z);
    let flat = Surface::plane(Frame::from_normal(Point3::new(0.0, 0.0, 7.0), Vec3::Z));
    let r = replace_face(&b, &[top], &flat, 2).unwrap();
    close(volume(&r), 1400.0, 1e-3);
    // A sloped plane: z = 5 + 0.1·x, the mean height 6.
    let n = Vec3::new(-0.1, 0.0, 1.0).normalize();
    let slope = Surface::plane(Frame::from_normal(Point3::new(0.0, 0.0, 5.0), -n));
    let r = replace_face(&b, &[top], &slope, 2).unwrap();
    close(volume(&r), 20.0 * 10.0 * 6.0, 1e-3);
}

fn plate_with_hole() -> Body {
    use cad_sketch::{Sketch, extract_profiles};
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
    sk.add_circle(Vec2::new(3.0, 3.0), 1.0);
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let plate = profiles.iter().find(|p| !p.holes.is_empty()).unwrap();
    crate::extrude(
        plate,
        &Frame::IDENTITY,
        &crate::ExtrudeParams::distance(2.0),
        3,
        Tolerance::default(),
    )
    .unwrap()
}

fn l_block() -> Body {
    use cad_sketch::{Sketch, extract_profiles};
    let mut sk = Sketch::new();
    let p = [
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 4.0),
        Vec2::new(4.0, 4.0),
        Vec2::new(4.0, 10.0),
        Vec2::new(0.0, 10.0),
    ];
    for i in 0..6 {
        sk.add_line(p[i], p[(i + 1) % 6]);
    }
    let profiles = extract_profiles(&sk, &Tolerance::default());
    crate::extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &crate::ExtrudeParams::distance(5.0),
        3,
        Tolerance::default(),
    )
    .unwrap()
}

#[test]
fn offset_face_grows_and_shrinks_a_hole() {
    let b = plate_with_hole();
    let hole = b
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
        .map(|(f, _)| f)
        .unwrap();
    // Outward from the material: into the hole, which narrows.
    let r = offset_face(&b, &[hole], 0.5, 2).unwrap();
    close(volume(&r), (60.0 - PI * 0.25) * 2.0, 2e-3);
    let r = offset_face(&b, &[hole], -0.5, 2).unwrap();
    close(volume(&r), (60.0 - PI * 2.25) * 2.0, 2e-3);
    // Past the axis the hole closes: refused.
    assert!(offset_face(&b, &[hole], 1.5, 2).is_err());
}

#[test]
fn shell_an_l_block_with_a_concave_corner() {
    let b = l_block();
    let top = face_along(&b, Vec3::Z);
    let r = shell(&b, &[top], 1.0, ShellDirection::Inside, 2).unwrap();
    // The L's area: 10×4 + 4×6 = 64; the cavity's, 1 inward:
    // x 1..9 × y 1..3 plus x 1..3 × y 3..9.
    let inner = 8.0 * 2.0 + 2.0 * 6.0;
    close(volume(&r), 64.0 * 5.0 - inner * 4.0, 1e-3);
}

#[test]
fn split_face_by_a_plane_keeps_the_volume_and_adds_faces() {
    let b = bx();
    let top = face_along(&b, Vec3::Z);
    let plane = Plane::new(Point3::new(8.0, 0.0, 0.0), Vec3::X);
    // Only the top face splits; the box keeps its volume.
    let r = crate::split_faces_by_plane(&b, &[top], &plane, 2).unwrap();
    assert_eq!(r.faces.len(), b.faces.len() + 1);
    close(volume(&r), 1000.0, 1e-6);
    // Every crossing face: top, bottom, front, back.
    let r = crate::split_faces_by_plane(&b, &[], &plane, 2).unwrap();
    assert_eq!(r.faces.len(), b.faces.len() + 4);
    close(volume(&r), 1000.0, 1e-6);
    // A split face can be offset alone: a step.
    let piece = r
        .faces
        .iter()
        .find(|(f, face)| {
            matches!(face.surface, Surface::Plane(_)) && {
                let (u, v) = face.surface.closest_point(Point3::ZERO);
                r.face_normal_at(*f, Vec2::new(u, v)).z > 0.999
                    && r.face_vertices(*f)
                        .iter()
                        .all(|&v| r.vertices[v].point.x >= 8.0 - 1e-9)
            }
        })
        .map(|(f, _)| f)
        .unwrap();
    // It would need a step wall to its twin on the same plane: refused
    // with that reason.
    let e = offset_face(&r, &[piece], 2.0, 3).unwrap_err();
    assert!(e.to_string().contains("same surface"), "{e}");
    // A plane that misses.
    let away = Plane::new(Point3::new(50.0, 0.0, 0.0), Vec3::X);
    assert!(crate::split_faces_by_plane(&b, &[top], &away, 2).is_err());
}

#[test]
fn silhouette_split_halves_a_sphere_and_a_cylinder() {
    use crate::revolve::{RevolveParams, revolve};
    use cad_sketch::{Sketch, extract_profiles};
    // A ball: a half disc turned about Y.
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(0.0, -5.0), Vec2::new(0.0, 5.0));
    sk.add_arc(Vec2::ZERO, Vec2::new(0.0, -5.0), Vec2::new(0.0, 5.0));
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let ball = revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle: std::f64::consts::TAU,
        },
        1,
        Tolerance::default(),
    );
    let ball = ball.unwrap();
    let n = ball.faces.len();
    // Seen along its axis: split at the equator.
    let r = crate::silhouette_split(&ball, &[], Vec3::Y, 2).unwrap();
    assert!(r.faces.len() > n, "{} faces", r.faces.len());
    close(volume(&r), 4.0 / 3.0 * PI * 125.0, 5e-3);
    // A cylinder lying along X seen from above: split along its two
    // outline lines.
    let frame = Frame::from_normal(Point3::ZERO, Vec3::X);
    let c = cylinder_body(frame, 3.0, 10.0, 1, Tolerance::default()).unwrap();
    let n = c.faces.len();
    let r = crate::silhouette_split(&c, &[], Vec3::Z, 2).unwrap();
    assert!(r.faces.len() > n, "{} faces", r.faces.len());
    close(volume(&r), PI * 9.0 * 10.0, 1e-3);
    // A box has no outline to split.
    assert!(crate::silhouette_split(&bx(), &[], Vec3::Z, 2).is_err());
}

fn square_prism(cx: f64, cy: f64, side: f64) -> Body {
    use cad_sketch::{Sketch, extract_profiles};
    let mut sk = Sketch::new();
    let h = side / 2.0;
    sk.add_rectangle(Vec2::new(cx - h, cy - h), Vec2::new(cx + h, cy + h));
    let p = extract_profiles(&sk, &Tolerance::default()).remove(0);
    crate::extrude(
        &p,
        &Frame::IDENTITY,
        &crate::ExtrudeParams {
            start: -100.0,
            end: 100.0,
        },
        9,
        Tolerance::default(),
    )
    .unwrap()
}

#[test]
fn emboss_and_deboss_a_square_on_a_box_and_on_a_cylinder() {
    let b = bx();
    let top = face_along(&b, Vec3::Z);
    let prism = square_prism(10.0, 5.0, 4.0);
    let r = emboss(&b, &[top], &prism, 1.0, false, 2).unwrap();
    close(volume(&r), 1000.0 + 16.0, 1e-3);
    let r = emboss(&b, &[top], &prism, 1.0, true, 2).unwrap();
    close(volume(&r), 1000.0 - 16.0, 1e-3);
    // On the side of a cylinder lying along x, seen from above: the square
    // follows the round face.
    let frame = Frame::from_normal(Point3::new(-10.0, 0.0, 0.0), Vec3::X);
    let c = cylinder_body(frame, 5.0, 20.0, 1, Tolerance::default()).unwrap();
    let side = c
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
        .map(|(f, _)| f)
        .unwrap();
    let v0 = volume(&c);
    let prism = square_prism(0.0, 0.0, 4.0);
    let r = emboss(&c, &[side], &prism, 0.5, false, 2).unwrap();
    // Between r = 5 and 5.5 over |y| < 2 (top and bottom: the prism runs
    // through), 4 long: 4 × (A(5.5) - A(5)) with A(r) the disc's area
    // over |y| < 2.
    let area = |r: f64| 2.0 * (2.0 * (r * r - 4.0).sqrt() + r * r * (2.0 / r).asin());
    let want = 4.0 * (area(5.5) - area(5.0));
    close(volume(&r), v0 + want, 1e-3);
}

/// A 30×20×10 block with a 6 mm hole at (10, 10) drilled into its top:
/// `depth` deep (`None`: through), with a drill point of `tip` (`None`:
/// flat).
fn drilled(tip: Option<f64>, depth: Option<f64>) -> Body {
    let b = box_body(
        Point3::ZERO,
        Point3::new(30.0, 20.0, 10.0),
        1,
        Tolerance::default(),
    )
    .unwrap();
    let spec = HoleSpec {
        diameter: 6.0,
        depth,
        tip_angle: tip,
        head: HoleHead::Simple,
    };
    drill(&b, &spec, &[Point3::new(10.0, 10.0, 10.0)], -Vec3::Z, 2).unwrap()
}

/// The block's top: the planar face looking up with its vertices at z = 10
/// (a flat hole bottom looks up too).
fn top_of(b: &Body) -> FaceId {
    b.faces
        .iter()
        .find(|(f, face)| {
            matches!(face.surface, Surface::Plane(_))
                && b.face_normal_at(*f, Vec2::ZERO).z > 0.999
                && b.vertices[b.face_vertices(*f)[0]].point.z > 9.9
        })
        .map(|(f, _)| f)
        .unwrap()
}

/// Shell of the drilled block, open at the top and 1.5 thick: the block
/// less the hole, less the block 1.5 in, plus what the hole grown by 1.5
/// takes out of that inner block.
#[test]
fn shell_a_block_with_a_drilled_hole() {
    let cyl = |r: f64, h: f64| PI * r * r * h;
    let cone = |r: f64, h: f64| PI * r * r * h / 3.0;
    let (block, inner) = (30.0 * 20.0 * 10.0, 27.0 * 17.0 * 8.5);
    let (r, r2, d) = (3.0, 4.5, 1.5);
    // A 118° drill point: the offset cone's apex is d / sin 59° further
    // down the axis. This once aborted the process: the apex was solved as
    // the nearest point on the offset cone, a ring around the axis, and
    // the boolean's refit of the collapsed edge's pcurve (a zero-length
    // curve, which the adaptive sampler split to its depth limit) asked
    // for 2 TB.
    let half = 59f64.to_radians();
    let b = drilled(Some(118f64.to_radians()), Some(4.0));
    let s = shell(&b, &[top_of(&b)], d, ShellDirection::Inside, 3).unwrap();
    let apex = 6.0 - r / half.tan() - d / half.sin();
    let junction = apex + r2 / half.tan();
    let hole = cyl(r, 4.0) + cone(r, r / half.tan());
    let grown = cyl(r2, 10.0 - junction) + cone(r2, junction - apex);
    close(volume(&s), block - hole - inner + grown, 1e-3);
    let on_axis = Point3::new(10.0, 10.0, apex);
    assert!(
        s.vertices
            .iter()
            .any(|(_, v)| v.point.distance(on_axis) < 1e-6),
        "the cavity's apex is off the axis"
    );
    // A flat bottom: the disc moves down by d.
    let b = drilled(None, Some(4.0));
    let s = shell(&b, &[top_of(&b)], d, ShellDirection::Inside, 3).unwrap();
    close(
        volume(&s),
        block - cyl(r, 4.0) - inner + cyl(r2, 4.0 + d),
        1e-3,
    );
    // Through: a tube from the top down to the floor.
    let b = drilled(None, None);
    let s = shell(&b, &[top_of(&b)], d, ShellDirection::Inside, 3).unwrap();
    close(
        volume(&s),
        block - cyl(r, 10.0) - inner + cyl(r2, 8.5),
        1e-3,
    );
    // Outside: the walls grow around the block (the open top stays) and
    // the hole shrinks, its apex up the axis; the drilled block itself is
    // the cavity.
    let b = drilled(Some(118f64.to_radians()), Some(4.0));
    let s = shell(&b, &[top_of(&b)], d, ShellDirection::Outside, 3).unwrap();
    let r3 = r - d;
    let apex = 6.0 - r / half.tan() + d / half.sin();
    let junction = apex + r3 / half.tan();
    let outer = 33.0 * 23.0 * 11.5 - cyl(r3, 10.0 - junction) - cone(r3, junction - apex);
    close(volume(&s), outer - (block - hole), 1e-3);
}

/// Offsetting a drill point's cone alone: its apex moves along the axis
/// and the bore lengthens to meet it.
#[test]
fn offset_face_keeps_a_drill_points_apex_on_the_axis() {
    let half = 59f64.to_radians();
    let b = drilled(Some(118f64.to_radians()), Some(4.0));
    let cone = b
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, Surface::Cone(_)))
        .map(|(f, _)| f)
        .unwrap();
    let r = offset_face(&b, &[cone], -1.0, 3).unwrap();
    let apex = 6.0 - 3.0 / half.tan() - 1.0 / half.sin();
    let junction = apex + 3.0 / half.tan();
    let hole = PI * 9.0 * (10.0 - junction) + PI * 9.0 * (3.0 / half.tan()) / 3.0;
    close(volume(&r), 6000.0 - hole, 1e-3);
    let on_axis = Point3::new(10.0, 10.0, apex);
    assert!(
        r.vertices
            .iter()
            .any(|(_, v)| v.point.distance(on_axis) < 1e-6),
        "the apex is off the axis"
    );
}
