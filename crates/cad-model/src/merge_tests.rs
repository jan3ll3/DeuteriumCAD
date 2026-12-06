//! Face merging after booleans and extrudes
//! (`docs/behaviour/solid-modify-construct.md`, COM-01..04;
//! `solid-create.md`, 28.3 #47a).

use crate::{BoolOp, ExtrudeParams, boolean, extrude, merge_faces, split_by_plane};
use cad_brep::primitives::{box_body, cylinder_body};
use cad_brep::validate::validate;
use cad_brep::{Body, mass_props, tessellate};
use cad_geom::Surface;
use cad_geom::TessTol;
use cad_math::{Frame, Plane, Point3, Tolerance, Vec2, Vec3};
use std::f64::consts::PI;

fn volume(b: &Body) -> f64 {
    let issues = validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    mass_props(&tessellate(b, &TessTol::fine())).volume
}

fn names(b: &Body) -> Vec<cad_brep::TopoName> {
    b.faces.iter().map(|(_, f)| f.name).collect()
}

/// COM-01/02: two boxes joined side by side are one box of six faces;
/// the merged faces keep the larger box's names, the untouched faces
/// their own, and the dissolved names are recorded.
#[test]
fn two_boxes_side_by_side_join_into_one_box() {
    let tol = Tolerance::default();
    let a = box_body(Point3::ZERO, Point3::new(10.0, 10.0, 10.0), 1, tol).unwrap();
    let b = box_body(
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(30.0, 10.0, 10.0),
        2,
        tol,
    )
    .unwrap();
    let u = boolean(&a, &b, BoolOp::Union, 3).unwrap();
    assert_eq!(u.counts(), (8, 12, 6), "{:?}", u.counts());
    assert!((volume(&u) - 3000.0).abs() < 1e-6);
    // The far faces (x = 0 of `a`, x = 30 of `b`) keep their names; the
    // four long faces are named after `b`'s, the larger contributors.
    let face_at = |body: &Body, p: Point3| {
        body.faces
            .iter()
            .find(|(_, f)| match &f.surface {
                Surface::Plane(pl) => pl.frame.plane().signed_distance(p).abs() < 1e-9,
                _ => false,
            })
            .map(|(_, f)| f.name)
            .unwrap()
    };
    assert_eq!(
        face_at(&u, Point3::new(0.0, 5.0, 5.0)),
        face_at(&a, Point3::new(0.0, 5.0, 5.0))
    );
    assert_eq!(
        face_at(&u, Point3::new(30.0, 5.0, 5.0)),
        face_at(&b, Point3::new(30.0, 5.0, 5.0))
    );
    for p in [
        Point3::new(15.0, 5.0, 10.0),
        Point3::new(15.0, 5.0, 0.0),
        Point3::new(15.0, 0.0, 5.0),
        Point3::new(15.0, 10.0, 5.0),
    ] {
        assert_eq!(face_at(&u, p), face_at(&b, p), "{p:?}");
        let old = face_at(&a, p);
        assert!(
            u.dissolved.contains(&(old, face_at(&b, p))),
            "{old} recorded as dissolved"
        );
        assert_eq!(
            u.face_by_name_or_dissolved(old),
            u.face_by_name(face_at(&b, p))
        );
    }
    assert_eq!(u.dissolved.len(), 4);
    // The same for any thread count and operand order.
    let v = boolean(&b, &a, BoolOp::Union, 3).unwrap();
    assert_eq!(v.counts(), (8, 12, 6));
    let sorted = |b: &Body| {
        let mut n = names(b);
        n.sort_by_key(|n| (n.feature, n.tag));
        n
    };
    assert_eq!(sorted(&u), sorted(&v));
}

/// COM-01: a cylinder split by a plane through its axis and joined again
/// has one cylindrical face with one seam and two caps.
#[test]
fn a_split_cylinder_rejoined_has_one_cylindrical_face() {
    let tol = Tolerance::default();
    let c = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        20.0,
        1,
        tol,
    )
    .unwrap();
    let plane = Plane {
        origin: Point3::ZERO,
        normal: Vec3::X,
    };
    let (above, below) = split_by_plane(&c, &plane, 2).unwrap();
    assert_eq!(above.faces.len(), 4);
    let u = boolean(&above, &below, BoolOp::Union, 3).unwrap();
    assert_eq!(u.faces.len(), 3, "{:?}", u.counts());
    let cyl = u
        .faces
        .iter()
        .filter(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
        .count();
    assert_eq!(cyl, 1);
    let seams = u
        .edges
        .iter()
        .filter(|(_, e)| {
            e.coedges.len() == 2 && u.coedge_face(e.coedges[0]) == u.coedge_face(e.coedges[1])
        })
        .count();
    assert_eq!(seams, 1, "one seam");
    assert!((volume(&u) - PI * 100.0 * 20.0).abs() < 1e-3 * PI * 2000.0);
    assert_eq!(u.counts().1, 3, "two cap circles and the seam");
}

/// COM-03: faces on one surface facing opposite ways, coaxial cylinders
/// of different radii and faces meeting at a vertex only are left alone.
#[test]
fn faces_that_are_not_on_one_surface_stay_apart() {
    let tol = Tolerance::default();
    // A stepped shaft: coaxial cylinders of different radii.
    let big = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        10.0,
        1,
        tol,
    )
    .unwrap();
    let small = cylinder_body(
        Frame::from_normal(Point3::new(0.0, 0.0, 10.0), Vec3::Z),
        5.0,
        10.0,
        2,
        tol,
    )
    .unwrap();
    let u = boolean(&big, &small, BoolOp::Union, 3).unwrap();
    assert_eq!(u.faces.len(), 5, "{:?}", u.counts());
    assert!((volume(&u) - PI * (100.0 + 25.0) * 10.0).abs() < 1e-3 * 4000.0);
    // A slot: the two walls lie on parallel planes facing each other.
    let block = box_body(Point3::ZERO, Point3::new(30.0, 10.0, 10.0), 4, tol).unwrap();
    let slot = box_body(
        Point3::new(10.0, -1.0, 5.0),
        Point3::new(20.0, 11.0, 11.0),
        5,
        tol,
    )
    .unwrap();
    let cut = boolean(&block, &slot, BoolOp::Subtract, 6).unwrap();
    assert_eq!(cut.faces.len(), 10, "{:?}", cut.counts());
    assert!((volume(&cut) - (3000.0 - 500.0)).abs() < 1e-6);
    // Two boxes touching along an edge only share no face.
    let a = box_body(Point3::ZERO, Point3::new(10.0, 10.0, 10.0), 7, tol).unwrap();
    let b = box_body(
        Point3::new(10.0, 10.0, 0.0),
        Point3::new(20.0, 20.0, 10.0),
        8,
        tol,
    )
    .unwrap();
    if let Ok(u) = boolean(&a, &b, BoolOp::Union, 9) {
        assert!(validate(&u).is_empty());
        assert_eq!(u.faces.len(), 12);
    }
}

/// `merge_faces` on a body with nothing to merge changes nothing, and is
/// idempotent after a merge.
#[test]
fn merging_is_idempotent() {
    let tol = Tolerance::default();
    let mut a = box_body(Point3::ZERO, Point3::new(10.0, 10.0, 10.0), 1, tol).unwrap();
    let before = a.clone();
    let m = merge_faces(&mut a);
    assert!(m.faces.is_empty() && m.edges.is_empty());
    assert_eq!(a, before);
    let b = box_body(
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(20.0, 10.0, 10.0),
        2,
        tol,
    )
    .unwrap();
    let mut u = boolean(&a, &b, BoolOp::Union, 3).unwrap();
    let before = u.clone();
    let m = merge_faces(&mut u);
    assert!(m.faces.is_empty() && m.edges.is_empty());
    assert_eq!(u, before);
}

/// 28.3 #47a: the fixture's Sketch1 (a rectangle, a circle inside it and
/// a circle on its corner) picked as the rectangle region, the quarter
/// disc inside it and the rest of the disc: the merged profile extrudes
/// to one body with one cylindrical face for the disc's outline and no
/// face where the regions met.
#[test]
fn adjacent_profiles_extrude_to_one_body_without_seams() {
    let tol = Tolerance::default();
    let mut sk = cad_sketch::Sketch::new();
    sk.add_rectangle(Vec2::new(-50.0, -50.0), Vec2::new(60.0, 30.0));
    let r = 200f64.sqrt();
    sk.add_circle(Vec2::new(-30.0, 0.0), r);
    sk.add_circle(Vec2::new(60.0, 30.0), r);
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(
        profiles.len(),
        4,
        "the rectangle region, the inner disc, the quarter and the rest of the corner disc"
    );
    let picked: Vec<&cad_sketch::Profile> = profiles
        .iter()
        .filter(|p| {
            p.contains(Vec2::new(43.36, 15.76))
                || p.contains(Vec2::new(51.48, 21.48))
                || p.contains(Vec2::new(62.8, 32.8))
        })
        .collect();
    assert_eq!(picked.len(), 3);
    let merged = cad_sketch::merge_profiles(&picked, &tol);
    assert_eq!(merged.len(), 1, "one region");
    assert_eq!(merged[0].holes.len(), 1, "the inner circle stays a hole");
    let want_area = 110.0 * 80.0 - PI * 200.0 + 0.75 * PI * 200.0;
    assert!(
        (merged[0].area - want_area).abs() < 1e-6 * want_area,
        "{} vs {want_area}",
        merged[0].area
    );
    let body = extrude(
        &merged[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(10.0),
        2,
        tol,
    )
    .unwrap();
    assert!((volume(&body) - want_area * 10.0).abs() < 1e-3 * want_area * 10.0);
    let cylinders = body
        .faces
        .iter()
        .filter(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
        .count();
    assert_eq!(cylinders, 2, "the hole and the corner disc's outline");
    assert_eq!(body.faces.len(), 8, "{:?}", body.counts());
    // The disc and the ring around it merge into the rectangle region.
    let picked: Vec<&cad_sketch::Profile> = profiles
        .iter()
        .filter(|p| p.contains(Vec2::new(43.36, 15.76)) || p.contains(Vec2::new(-30.0, 0.0)))
        .collect();
    let merged = cad_sketch::merge_profiles(&picked, &tol);
    assert_eq!(merged.len(), 1);
    assert!(merged[0].holes.is_empty());
    // Disjoint profiles stay apart.
    let picked: Vec<&cad_sketch::Profile> = profiles
        .iter()
        .filter(|p| p.contains(Vec2::new(-30.0, 0.0)) || p.contains(Vec2::new(62.8, 32.8)))
        .collect();
    assert_eq!(cad_sketch::merge_profiles(&picked, &tol).len(), 2);
}
