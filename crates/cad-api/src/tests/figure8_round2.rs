//! Janelle's figure-8 / spline-extrude / fillet model of 2026-10-11
//! (`tests/fixtures/janelle/figure8-spline-fillet-2026-10-11.cadt`):
//! Sketch1 is a rectangle and two overlapping circles (four profiles),
//! Extrude1 extrudes three adjacent profiles, Sketch2 holds two closed
//! splines, Extrude2 extrudes both, Fillet1 rounds a spline edge of
//! Extrude2 with radius 5 (past the spline's curvature radius).

use super::run;
use crate::Session;
use cad_doc::FeatureStatus;
use serde_json::json;

fn open_fixture() -> Session {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/janelle/figure8-spline-fillet-2026-10-11.cadt");
    let mut s = Session::new();
    run(
        &mut s,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    s
}

fn status(s: &Session, name: &str) -> (FeatureStatus, String) {
    let f = s
        .document
        .features()
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no feature {name}"));
    let msg = s
        .document
        .result(f.id)
        .map(|r| r.messages.join("; "))
        .unwrap_or_default();
    (s.document.status(f.id), msg)
}

/// FIL-14: the document opens with Fillet1 (radius 5 on a spline edge
/// whose curvature radius is 3.1) built: the edge is split at its folds
/// and the blend trimmed at the creases; the result validates.
#[test]
fn the_fixture_opens_with_its_fold_back_fillet_built() {
    let t = std::time::Instant::now();
    let mut s = open_fixture();
    let took = t.elapsed();
    eprintln!("open: {took:?}");
    assert!(took.as_millis() < 5000, "{took:?}");
    for name in ["Sketch1", "Extrude1", "Sketch2", "Extrude2", "Fillet1"] {
        let (st, msg) = status(&s, name);
        assert_eq!(st, FeatureStatus::Ok, "{name}: {msg}");
    }
    for (id, b) in s.document.bodies().iter() {
        let issues = cad_brep::validate::validate(b);
        assert!(issues.is_empty(), "{id:?}: {issues:?}");
    }
    let _ = &mut s;
}

/// FIL-13: a fillet that cannot be made fails at once: Fillet1 edited to
/// a radius taller than the body (12 mm on a 10 mm extrusion) fails in
/// well under a second, naming the reason and an estimate of the limit;
/// the search for the exact limit is never run inside a regeneration
/// (it took 33 s).
#[test]
fn an_impossible_fillet_fails_fast() {
    let mut s = open_fixture();
    let fillet = s
        .document
        .features()
        .iter()
        .find(|f| f.name == "Fillet1")
        .unwrap()
        .id;
    let t = std::time::Instant::now();
    let r = crate::execute(
        &mut s,
        "feature.edit",
        &json!({"id": fillet.0, "changes": {"radius": "12 mm", "auto_limit": false}}),
    );
    let took = t.elapsed();
    eprintln!("edit to 12 mm: {took:?}: {r:?}");
    assert!(took.as_millis() < 1000, "{took:?}");
    let stats = run(&mut s, "inspect.feature_stats", json!({}));
    let row = stats["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "Fillet1")
        .unwrap();
    let ms = row["elapsed_ms"].as_f64().unwrap();
    assert!(ms < 500.0, "Fillet1 took {ms} ms");
    let (st, msg) = status(&s, "Fillet1");
    assert_eq!(st, FeatureStatus::Error, "{msg}");
    assert!(msg.contains("radius 12 does not fit"), "{msg}");
    assert!(msg.contains("about"), "{msg}");
}

#[test]
fn automatic_limiting_of_a_folded_spline_keeps_its_valid_seed_after_save() {
    let mut s = open_fixture();
    let id = s
        .document
        .features()
        .iter()
        .find(|f| f.name == "Fillet1")
        .unwrap()
        .id;
    let body_id = s.document.result(id).unwrap().modified[0].0;
    let measure = |s: &Session| {
        let b = s.document.body(body_id).unwrap();
        assert!(cad_brep::validate(b).is_empty());
        assert!(b.shells.iter().all(|(_, sh)| sh.closed));
        cad_brep::mass_props(&cad_brep::tessellate(b, &cad_geom::TessTol::fine())).volume
    };
    let before = measure(&s);
    let r = run(
        &mut s,
        "feature.edit",
        json!({"id": id.0, "changes": {"radius": 12, "auto_limit": true}}),
    );
    assert_eq!(r["feature"]["status"], "warning", "{r}");
    assert!(
        r["feature"]["metrics"]["blend_applied_size"]
            .as_f64()
            .unwrap()
            >= 5.0
    );
    assert!((measure(&s) - before).abs() < before * 1e-6);
    let text = s.document.to_ron().unwrap();
    let mut restored = Session::new();
    restored.document = cad_doc::Document::from_ron(&text).unwrap();
    restored.regenerate();
    assert!((measure(&restored) - before).abs() < before * 1e-6);
    run(
        &mut restored,
        "feature.edit",
        json!({"id": id.0, "changes": {"name": "Capped curve"}}),
    );
    assert!(
        (measure(&restored) - before).abs() < before * 1e-6,
        "renaming must not change the cap search"
    );
}

/// 28.3 #47a / COM-01: Extrude1's three adjacent profiles (the rectangle
/// region, the quarter disc inside its corner and the rest of that disc)
/// make one body: the union's outline, one cylindrical face for the disc,
/// one for the hole, no face where the regions met; Extrude2's two
/// separate splines still make two bodies.
#[test]
fn extrude1_of_adjacent_profiles_is_one_body_without_seam_faces() {
    let s = open_fixture();
    let of = |feature: u32| -> Vec<&cad_brep::Body> {
        s.document
            .bodies()
            .iter()
            .filter(|(id, _)| id.feature.0 == feature)
            .map(|(_, b)| b.as_ref())
            .collect()
    };
    let extrude1 = of(2);
    assert_eq!(extrude1.len(), 1, "one body from Extrude1");
    assert_eq!(of(4).len(), 2, "two bodies from Extrude2");
    let body = extrude1[0];
    assert!(cad_brep::validate::validate(body).is_empty());
    let want =
        (110.0 * 80.0 - std::f64::consts::PI * 200.0 + 0.75 * std::f64::consts::PI * 200.0) * 10.0;
    let v = cad_brep::mass_props(&cad_brep::tessellate(body, &cad_geom::TessTol::fine())).volume;
    assert!((v - want).abs() < 1e-3 * want, "{v} vs {want}");
    assert_eq!(body.faces.len(), 8, "{:?}", body.counts());
    let cylinders = body
        .faces
        .iter()
        .filter(|(_, f)| matches!(f.surface, cad_geom::Surface::Cylinder(_)))
        .count();
    assert_eq!(cylinders, 2, "the hole and the corner disc");
}
