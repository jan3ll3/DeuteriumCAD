//! Ruled, Extend, Trim, Untrim and Fill against analytic areas.

use super::*;
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate_with_cache;
use cad_math::{Tolerance, Vec2};
use cad_sketch::{Sketch, extract_profiles};
use std::f64::consts::PI;

fn area(b: &Body) -> f64 {
    let issues = cad_brep::validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    let tol = TessTol {
        chord: 0.002,
        angle: 3f64.to_radians(),
        max_len: 0.0,
    };
    mass_props(&tessellate_with_cache(b, &tol).0).area
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() / b < 2e-3, "{a} vs {b}");
}

/// A flat 20 × 10 sheet in XY (with a hole of radius 2 when `hole`).
fn sheet(hole: bool) -> Body {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(20.0, 10.0));
    if hole {
        sk.add_circle(Vec2::new(10.0, 5.0), 2.0);
    }
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let p = profiles
        .iter()
        .find(|p| p.holes.is_empty() != hole)
        .unwrap();
    crate::surface::patch(p, &Frame::IDENTITY, 1, Tolerance::default()).unwrap()
}

fn boundary(b: &Body) -> Vec<EdgeId> {
    b.edges
        .iter()
        .filter(|(_, e)| e.coedges.len() == 1)
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn ruled_strips_from_a_sheets_edges_make_one_fence() {
    let s = sheet(false);
    let r = ruled(&s, &boundary(&s), 5.0, RuledMode::Normal, 2).unwrap();
    assert!(r.is_sheet());
    close(area(&r), 2.0 * (20.0 + 10.0) * 5.0);
    // Tangent: a frame around the sheet in its plane.
    let r = ruled(&s, &boundary(&s), 2.0, RuledMode::Tangent, 2).unwrap();
    close(area(&r), 2.0 * (20.0 + 10.0) * 2.0);
    // A fixed direction along an edge has no width.
    let along = ruled(&s, &boundary(&s), 2.0, RuledMode::Direction(Vec3::X), 2);
    assert!(along.is_err());
}

#[test]
fn extend_carries_a_sheet_on_past_an_edge() {
    let s = sheet(false);
    // The edge at x = 20.
    let e = boundary(&s)
        .into_iter()
        .find(|e| {
            let ed = &s.edges[*e];
            (ed.curve.eval(ed.interval.mid()).x - 20.0).abs() < 1e-9
        })
        .unwrap();
    let r = extend(&s, &[e], 5.0, true, 2).unwrap();
    close(area(&r), 200.0 + 50.0);
    let r = extend(&s, &[e], 5.0, false, 2).unwrap();
    close(area(&r), 200.0 + 50.0);
}

#[test]
fn trim_keeps_one_side_of_a_plane_or_a_solid() {
    let s = sheet(false);
    let plane = Plane::new(Point3::new(5.0, 0.0, 0.0), Vec3::X);
    let r = trim(&s, TrimTool::Plane(plane), true, 2).unwrap();
    close(area(&r), 15.0 * 10.0);
    let r = trim(&s, TrimTool::Plane(plane), false, 2).unwrap();
    close(area(&r), 5.0 * 10.0);
    // By a box: what lies inside it.
    let b = cad_brep::primitives::box_body(
        Point3::new(-5.0, -5.0, -5.0),
        Point3::new(8.0, 4.0, 5.0),
        3,
        Tolerance::default(),
    )
    .unwrap();
    let r = trim(&s, TrimTool::Solid(&b), true, 2).unwrap();
    close(area(&r), 8.0 * 4.0);
}

#[test]
fn untrim_fills_a_hole_and_fill_closes_an_opening() {
    let s = sheet(true);
    close(area(&s), 200.0 - PI * 4.0);
    let r = untrim(&s, &[]).unwrap();
    close(area(&r), 200.0);
    assert!(untrim(&r, &[]).is_err());
    // An open box (five faces) filled shut is a solid.
    let b = cad_brep::primitives::box_body(
        Point3::ZERO,
        Point3::new(10.0, 10.0, 10.0),
        4,
        Tolerance::default(),
    )
    .unwrap();
    let top = b
        .faces
        .iter()
        .find(|(f, face)| {
            let (u, v) = face.surface.closest_point(Point3::ZERO);
            b.face_normal_at(*f, cad_math::Vec2::new(u, v)).z > 0.99
        })
        .map(|(f, _)| f)
        .unwrap();
    let mut open = b.clone();
    open.remove_face(top);
    crate::builder::build_shells(&mut open);
    assert!(open.is_sheet());
    let shut = fill(&open, 5).unwrap();
    assert!(!shut.is_sheet());
    close(area(&shut), 600.0);
}
