//! Regression tests of the ASSEMBLE audit (docs/audits/audit-assemble.md):
//! one per bug found, through the commands.

use super::super::run;
use super::{base_and_block, bbox, face_along, near, new_box};
use crate::{Session, execute};
use serde_json::json;

fn joint_on_base(s: &mut Session, base: &str, block: &str, kind: &str) -> u64 {
    let origin = face_along(s, block, [0.0, 0.0, -1.0]);
    let target = face_along(s, base, [0.0, 0.0, 1.0]);
    run(
        s,
        "assemble.joint",
        json!({"origin": {"face": origin}, "target": {"face": target}, "type": kind}),
    )["feature"]["id"]
        .as_u64()
        .unwrap()
}

fn definition(s: &mut Session, id: u64) -> serde_json::Value {
    run(s, "feature.get", json!({"id": id}))["definition"].clone()
}

#[test]
fn a_long_motion_study_leaves_the_design_and_its_history_alone() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "revolute");
    let before = definition(&mut s, id);
    let depth = s.document.undo_depth();
    let m = run(
        &mut s,
        "assemble.motion_study",
        json!({"joint": id, "from": 0, "to": 360, "steps": 300}),
    );
    assert_eq!(m["steps"].as_array().unwrap().len(), 301);
    assert_eq!(definition(&mut s, id), before);
    assert_eq!(s.document.undo_depth(), depth, "a study takes no undo step");
    // The history before it is still there: undo removes the joint.
    run(&mut s, "document.undo", json!({}));
    assert!(s.document.feature(cad_doc::FeatureId(id as u32)).is_none());
}

#[test]
fn a_drive_with_contact_takes_one_undo_step() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let stop = new_box(&mut s, [10.0, 10.0, 20.0], [20.0, 20.0, 10.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [stop], "name": "Stop"}),
    );
    let id = joint_on_base(&mut s, &base, &block, "slider");
    run(&mut s, "assemble.contact", json!({"mode": "all"}));
    let depth = s.document.undo_depth();
    let r = run(&mut s, "assemble.drive", json!({"joint": id, "value": 20}));
    assert_eq!(r["stopped_by_contact"], true);
    assert_eq!(s.document.undo_depth(), depth + 1);
    run(&mut s, "document.undo", json!({}));
    near(bbox(&mut s, &block).0[2], 10.0);
}

#[test]
fn a_failed_drive_changes_nothing() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "revolute");
    let before = definition(&mut s, id);
    let depth = s.document.undo_depth();
    // A length for a revolute joint's angle.
    assert!(
        execute(
            &mut s,
            "assemble.drive",
            &json!({"joint": id, "value": "5 mm"})
        )
        .is_err()
    );
    assert_eq!(definition(&mut s, id), before);
    assert_eq!(s.document.undo_depth(), depth);
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(f["status"], "ok", "{f}");
    // A rigid joint does not move: refused without an undo step.
    let rigid = {
        let cap = new_box(&mut s, [200.0, 0.0, 0.0], [2.0, 2.0, 2.0]);
        run(
            &mut s,
            "component.create",
            json!({"bodies": [cap], "name": "Cap"}),
        );
        joint_on_base(&mut s, &base, &cap, "rigid")
    };
    let depth = s.document.undo_depth();
    let e = execute(
        &mut s,
        "assemble.drive",
        &json!({"joint": rigid, "value": 5}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("rigid"), "{e}");
    assert_eq!(s.document.undo_depth(), depth);
}

#[test]
fn a_body_belongs_to_one_component_only() {
    let mut s = Session::new();
    // Made while Wheel was active: Wheel holds it through its feature.
    run(
        &mut s,
        "component.create",
        json!({"bodies": [], "name": "Wheel"}),
    );
    let b = new_box(&mut s, [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    run(&mut s, "component.activate", json!({"component": null}));
    let l = run(&mut s, "component.list", json!({}));
    assert_eq!(l["components"][0]["bodies"], json!([b]));
    // Moved into a new component: only there.
    run(
        &mut s,
        "component.create",
        json!({"bodies": [b], "name": "Axle"}),
    );
    let l = run(&mut s, "component.list", json!({}));
    assert_eq!(l["components"][0]["bodies"], json!([]), "{l}");
    assert_eq!(l["components"][1]["bodies"], json!([b]), "{l}");
    // Back into Wheel, then out of it: in no component.
    run(
        &mut s,
        "component.edit",
        json!({"component": "Wheel", "add_bodies": [b]}),
    );
    let l = run(&mut s, "component.list", json!({}));
    assert_eq!(l["components"][0]["bodies"], json!([b]), "{l}");
    assert_eq!(l["components"][1]["bodies"], json!([]), "{l}");
    run(
        &mut s,
        "component.edit",
        json!({"component": "Wheel", "remove_bodies": [b]}),
    );
    let l = run(&mut s, "component.list", json!({}));
    assert_eq!(l["components"][0]["bodies"], json!([]), "{l}");
    assert_eq!(l["components"][1]["bodies"], json!([]), "{l}");
}

#[test]
fn deleting_a_component_keeps_its_joints_working() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "revolute");
    run(&mut s, "component.delete", json!({"component": "Block"}));
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(f["status"], "ok", "{f}");
    near(bbox(&mut s, &block).0[2], 10.0);
}

#[test]
fn frozen_joints_are_not_driven_linked_or_studied() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "revolute");
    run(&mut s, "timeline.freeze", json!({"feature": id}));
    for (cmd, args) in [
        ("assemble.drive", json!({"joint": id, "value": 30})),
        (
            "assemble.motion_study",
            json!({"joint": id, "from": 0, "to": 90, "steps": 2}),
        ),
    ] {
        let e = execute(&mut s, cmd, &args).unwrap_err();
        assert!(e.to_string().contains("frozen"), "{cmd}: {e}");
    }
}

#[test]
fn a_linked_joint_is_driven_through_its_lead() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let nut = new_box(&mut s, [200.0, 0.0, 0.0], [4.0, 4.0, 4.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [nut], "name": "Nut"}),
    );
    let j1 = joint_on_base(&mut s, &base, &block, "revolute");
    let side = face_along(&mut s, &base, [1.0, 0.0, 0.0]);
    let o2 = face_along(&mut s, &nut, [-1.0, 0.0, 0.0]);
    let j2 = run(
        &mut s,
        "assemble.joint",
        json!({"origin": {"face": o2}, "target": {"face": side}, "type": "slider"}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "assemble.motion_link",
        json!({"joint": j2, "lead": j1, "from": 360, "to": 10}),
    );
    let e = execute(&mut s, "assemble.drive", &json!({"joint": j2, "value": 5})).unwrap_err();
    assert!(e.to_string().contains("follows"), "{e}");
    // Unlinked again (lead null), it is driven on its own.
    run(
        &mut s,
        "assemble.motion_link",
        json!({"joint": j2, "lead": null}),
    );
    run(&mut s, "assemble.drive", json!({"joint": j2, "value": 5}));
    near(bbox(&mut s, &nut).0[0], 45.0);
}

#[test]
fn a_pin_in_a_clearance_hole_is_not_in_contact() {
    let mut s = Session::new();
    let plate = new_box(&mut s, [-20.0, -20.0, 0.0], [40.0, 40.0, 10.0]);
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [0, 0, -1], "axis": [0, 0, 1], "radius": 5, "height": 12}),
    );
    let tool = r["feature"]["created"][0].as_str().unwrap().to_string();
    run(
        &mut s,
        "model.combine",
        json!({"target": plate, "tools": [tool], "operation": "cut"}),
    );
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [0, 0, -5], "axis": [0, 0, 1], "radius": 4, "height": 20}),
    );
    let pin = r["feature"]["created"][0].as_str().unwrap().to_string();
    run(
        &mut s,
        "component.create",
        json!({"bodies": [plate], "name": "Plate"}),
    );
    run(
        &mut s,
        "component.edit",
        json!({"component": "Plate", "grounded": true}),
    );
    run(
        &mut s,
        "component.create",
        json!({"bodies": [pin], "name": "Pin"}),
    );
    let j = run(
        &mut s,
        "assemble.as_built_joint",
        json!({"component": "Pin", "target": "Z", "type": "cylindrical"}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    run(&mut s, "assemble.contact", json!({"mode": "all"}));
    let r = run(&mut s, "assemble.drive", json!({"joint": j, "value": 180}));
    assert_eq!(r["stopped_by_contact"], false, "{r}");
    near(r["value"].as_f64().unwrap(), std::f64::consts::PI);
}

#[test]
fn contact_sets_only_stop_components_of_the_same_set() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let stop = new_box(&mut s, [10.0, 10.0, 20.0], [20.0, 20.0, 10.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [stop], "name": "Stop"}),
    );
    let other = new_box(&mut s, [300.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [other], "name": "Other"}),
    );
    let id = joint_on_base(&mut s, &base, &block, "slider");
    // Block with Other, Stop with Base: the block passes the stop.
    run(
        &mut s,
        "assemble.contact",
        json!({"mode": "sets", "sets": [["Block", "Other"], ["Stop", "Base"]]}),
    );
    let r = run(&mut s, "assemble.drive", json!({"joint": id, "value": 20}));
    assert_eq!(r["stopped_by_contact"], false, "{r}");
    run(&mut s, "assemble.drive", json!({"joint": id, "value": 0}));
    // Block with Stop: it stops.
    run(
        &mut s,
        "assemble.contact",
        json!({"mode": "sets", "sets": [["Block", "Stop"]]}),
    );
    let r = run(&mut s, "assemble.drive", json!({"joint": id, "value": 20}));
    assert_eq!(r["stopped_by_contact"], true, "{r}");
    // A set of one component, or none, is refused.
    for sets in [json!([["Block"]]), json!([])] {
        assert!(
            execute(
                &mut s,
                "assemble.contact",
                &json!({"mode": "sets", "sets": sets})
            )
            .is_err(),
            "{sets}"
        );
    }
}

#[test]
fn grounding_a_jointed_component_holds_it() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "revolute");
    near(bbox(&mut s, &block).0[2], 10.0);
    run(
        &mut s,
        "component.edit",
        json!({"component": "Block", "grounded": true}),
    );
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(f["status"], "warning", "{f}");
    near(bbox(&mut s, &block).0[2], 0.0);
    run(
        &mut s,
        "component.edit",
        json!({"component": "Block", "grounded": false}),
    );
    near(bbox(&mut s, &block).0[2], 10.0);
}

#[test]
fn a_joint_keeps_bodies_a_later_feature_consumes() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "rigid");
    // A later combine joins the moved block into the base.
    run(
        &mut s,
        "model.combine",
        json!({"target": base, "tools": [block], "operation": "join"}),
    );
    // A component change refreshes the joints: the joint still moves the
    // block it moved before the combine.
    let extra = new_box(&mut s, [500.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [extra], "name": "Extra"}),
    );
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(f["status"], "ok", "{f}");
    let v = run(&mut s, "body.info", json!({"body": base}));
    let vol = v["volume"].as_f64().unwrap();
    let expected = 40.0 * 40.0 * 10.0 + 10.0 * 4.0 * 2.0;
    assert!(
        (vol - expected).abs() < 1e-3 * expected,
        "{vol} vs {expected}"
    );
}

#[test]
fn a_deleted_rigid_group_no_longer_carries_its_components() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let cap = new_box(&mut s, [100.0, 0.0, 2.0], [10.0, 4.0, 1.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [cap], "name": "Cap"}),
    );
    let g = run(
        &mut s,
        "assemble.rigid_group",
        json!({"components": ["Block", "Cap"]}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    joint_on_base(&mut s, &base, &block, "rigid");
    near(bbox(&mut s, &cap).0[2], 12.0);
    run(&mut s, "feature.delete", json!({"id": g}));
    near(bbox(&mut s, &cap).0[2], 2.0);
    run(&mut s, "document.undo", json!({}));
    near(bbox(&mut s, &cap).0[2], 12.0);
    // Suppressed: the same.
    run(&mut s, "feature.suppress", json!({"id": g}));
    near(bbox(&mut s, &cap).0[2], 2.0);
    // A duplicate component is one member: a group of one is refused.
    assert!(
        execute(
            &mut s,
            "assemble.rigid_group",
            &json!({"components": ["Cap", "Cap"]})
        )
        .is_err()
    );
}

#[test]
fn a_body_added_before_a_joint_moves_with_its_component() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "rigid");
    // Roll back to before the joint, activate Block and add a body.
    let n = s
        .document
        .def()
        .index_of(cad_doc::FeatureId(id as u32))
        .unwrap();
    run(&mut s, "document.rollback", json!({"count": n}));
    run(&mut s, "component.activate", json!({"component": "Block"}));
    let lug = new_box(&mut s, [100.0, 0.0, 2.0], [2.0, 2.0, 2.0]);
    run(&mut s, "component.activate", json!({"component": null}));
    run(&mut s, "document.rollback", json!({}));
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(f["status"], "ok", "{f}");
    // The lug sits on the block's top (z 12 to 14), carried by the joint.
    let (lo, hi) = bbox(&mut s, &lug);
    near(lo[2], 12.0);
    near(hi[2], 14.0);
}

#[test]
fn limits_typed_in_document_units() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "slider");
    run(
        &mut s,
        "document.set_settings",
        json!({"settings": {"length_unit": "in"}}),
    );
    // "0, 1": inches in an inch document.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"limits": "0, 1", "slide": "2"}}),
    );
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(f["status"], "warning", "{f}");
    near(f["metrics"]["value"].as_f64().unwrap(), 25.4);
    near(bbox(&mut s, &block).0[2], 10.0 + 25.4);
}

#[test]
fn a_joint_origin_on_a_jointed_component_moves_with_it() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let cap = new_box(&mut s, [300.0, 0.0, 0.0], [2.0, 2.0, 2.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [cap], "name": "Cap"}),
    );
    // A joint origin on the block's top, made before the block is joined.
    let top = face_along(&mut s, &block, [0.0, 0.0, 1.0]);
    let jo = run(
        &mut s,
        "assemble.joint_origin",
        json!({"at": {"face": top}}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    joint_on_base(&mut s, &base, &block, "rigid");
    // The cap goes onto the joint origin where the block now is (z 12).
    let bottom = face_along(&mut s, &cap, [0.0, 0.0, -1.0]);
    run(
        &mut s,
        "assemble.joint",
        json!({"origin": {"face": bottom}, "target": jo}),
    );
    let (lo, _) = bbox(&mut s, &cap);
    near(lo[2], 12.0);
    // A joint origin on the moving component names it.
    let cap_top = face_along(&mut s, &cap, [0.0, 0.0, 1.0]);
    let jo2 = run(
        &mut s,
        "assemble.joint_origin",
        json!({"at": {"face": cap_top}}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let side = face_along(&mut s, &base, [1.0, 0.0, 0.0]);
    let r = execute(
        &mut s,
        "assemble.joint",
        &json!({"origin": jo2, "target": {"face": side}}),
    );
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn a_drive_past_a_limit_stops_there() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let id = joint_on_base(&mut s, &base, &block, "slider");
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"limits": [0, 5]}}),
    );
    let r = run(&mut s, "assemble.drive", json!({"joint": id, "value": 8}));
    assert_eq!(r["held_at_limit"], true, "{r}");
    near(r["value"].as_f64().unwrap(), 5.0);
    assert_eq!(r["unit"], "mm");
    // The stored value is the limit: no warning left.
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(f["status"], "ok", "{f}");
    near(bbox(&mut s, &block).0[2], 15.0);
    // A study reports where the limit holds it.
    let m = run(
        &mut s,
        "assemble.motion_study",
        json!({"joint": id, "from": 0, "to": 10, "steps": 2}),
    );
    let st = m["steps"].as_array().unwrap();
    assert_eq!(st[2]["held"], true, "{m}");
    near(st[2]["actual"].as_f64().unwrap(), 5.0);
    assert_eq!(st[1]["held"], false, "{m}");
}
