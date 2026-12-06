//! Designs saved before blends and booleans changed their naming (the
//! SOLID > MODIFY audit) still regenerate: the fixtures in
//! `tests/fixtures/legacy_naming` were saved by `origin/main` at 56ec7a2,
//! each with a later feature that refers to a face or an edge a fillet, a
//! chamfer or a cut trimmed or made, by the names of that time. The volumes
//! and areas are what that build computed.

use super::run;
use crate::Session;
use cad_doc::FeatureStatus;
use cad_geom::TessTol;
use serde_json::json;

fn open(name: &str) -> Session {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/legacy_naming")
        .join(format!("{name}.cadt"));
    let mut s = Session::new();
    run(
        &mut s,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    s
}

/// Every feature regenerates without an error; the bodies validate.
fn all_ok(s: &Session, name: &str) {
    for f in s.document.features() {
        let st = s.document.status(f.id);
        let msg = s
            .document
            .result(f.id)
            .map(|r| r.messages.join("; "))
            .unwrap_or_default();
        assert_ne!(st, FeatureStatus::Error, "{name}: {} failed: {msg}", f.name);
    }
    for (id, b) in s.document.bodies().iter() {
        let issues = cad_brep::validate::validate(b);
        assert!(issues.is_empty(), "{name}: {id:?} invalid: {issues:?}");
    }
}

fn props(s: &Session, b: &str) -> cad_brep::MassProps {
    let id = crate::parse_body_id(&json!(b)).unwrap();
    cad_brep::mass_props(&cad_brep::tessellate(
        s.document.body(id).unwrap(),
        &TessTol::fine(),
    ))
}

fn close(got: f64, want: f64, what: &str) {
    assert!(
        (got - want).abs() <= 1e-4 * want.abs(),
        "{what}: {got} vs {want} on main"
    );
}

/// The body the last feature created (an Offset Surface).
fn last_created(s: &Session) -> String {
    let f = s.document.features().last().unwrap();
    let r = s.document.result(f.id).unwrap();
    crate::body_id_to_string(r.created[0].0)
}

#[test]
fn designs_saved_before_the_naming_change_regenerate() {
    for (name, volume) in [
        // Offset Face of the top face a fillet trimmed (the face
        // keeps its identity).
        ("fillet_then_offset_top", 27476.030968719),
        // Shell open at the top face four fillets trimmed.
        ("fillets_then_shell", 6938.146256818),
        // Offset Face of the top face a hole cut trimmed.
        ("cut_then_offset_top", 13458.751886038),
        // Offset Face of the top face a chamfer trimmed.
        ("chamfer_then_offset_top", 27496.5),
        // A fillet of the arc a fillet left on the top face.
        ("fillet_then_fillet_arc", 23890.662198317),
    ] {
        let s = open(name);
        all_ok(&s, name);
        close(props(&s, "1:0").volume, volume, name);
    }
}

#[test]
fn old_fillet_face_names_find_their_rounds() {
    // Offset Surface of a fillet's round.
    let s = open("fillet_then_offset_surface");
    all_ok(&s, "fillet_then_offset_surface");
    close(props(&s, "1:0").volume, 23892.200842364, "the body");
    close(
        props(&s, &last_created(&s)).area,
        188.447115644,
        "the offset round",
    );
    // Four rounds had one name on main; a reference to it meant the first
    // edge's round (at the origin corner), and still does.
    let s = open("fillets_then_offset_surface");
    all_ok(&s, "fillets_then_offset_surface");
    let sb = last_created(&s);
    close(props(&s, &sb).area, 157.029794515, "the offset round");
    let id = crate::parse_body_id(&json!(sb)).unwrap();
    let bb = s.document.body(id).unwrap().bbox();
    let c = (bb.min + bb.max) * 0.5;
    assert!(
        (c.x - 1.5).abs() < 1e-6 && (c.y - 1.5).abs() < 1e-6,
        "the round at the origin corner: {c:?}"
    );
}
