use super::*;

fn box_model(s: &mut Session) -> String {
    run(
        s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    )["feature"]["created"][0]
        .as_str()
        .unwrap()
        .into()
}

fn volume(s: &mut Session, body: &str) -> f64 {
    let info = run(s, "body.info", json!({"body": body}));
    assert!(
        s.document
            .bodies()
            .values()
            .all(|b| cad_brep::validate(b).is_empty())
    );
    info["volume"].as_f64().unwrap()
}

#[test]
fn direct_commands_capture_current_geometry_with_one_undo_step_and_save_reopen() {
    let mut s = Session::new();
    let body = box_model(&mut s);
    run(&mut s, "body.rename", json!({"body": body, "name": "Part"}));
    run(&mut s, "document.modeling_mode", json!({"mode": "direct"}));
    let depth = s.document.undo_depth();
    let scaled = run(
        &mut s,
        "model.scale",
        json!({"bodies": [body], "factor": 2}),
    );
    assert_eq!(scaled["direct_edit"], true);
    assert_eq!(s.document.features().len(), 1);
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert!((volume(&mut s, &body) - 8000.0).abs() < 1e-6);
    run(&mut s, "document.undo", json!({}));
    assert!((volume(&mut s, &body) - 1000.0).abs() < 1e-6);
    run(&mut s, "document.redo", json!({}));
    assert!((volume(&mut s, &body) - 8000.0).abs() < 1e-6);
    // Native binary saves collect snapshot blobs just like imported data.
    let bytes = cad_io::native::document_to_bytes(&s.document).unwrap();
    let doc = cad_io::native::document_from_bytes(&bytes).unwrap();
    let mut reopened = Session::with_document(doc);
    reopened.regenerate();
    assert_eq!(
        run(&mut reopened, "document.info", json!({}))["modeling_mode"],
        "direct"
    );
    assert!((volume(&mut reopened, &body) - 8000.0).abs() < 1e-6);
    assert_eq!(
        run(&mut reopened, "body.info", json!({"body": body}))["name"],
        "Part"
    );
    run(
        &mut reopened,
        "model.scale",
        json!({"bodies": [body], "factor": 0.5}),
    );
    assert!((volume(&mut reopened, &body) - 1000.0).abs() < 1e-6);
    let second = box_model(&mut reopened);
    assert_ne!(
        body, second,
        "a direct creation must report its newly created body"
    );
    assert_eq!(reopened.document.bodies().len(), 2);
    assert_eq!(reopened.document.features().len(), 1);
    assert!((volume(&mut reopened, &second) - 1000.0).abs() < 1e-6);
}

#[test]
fn suspended_commands_keep_original_history_and_resume_after_one_final_block() {
    let mut s = Session::new();
    let body = box_model(&mut s);
    let original = s.document.features()[0].id;
    run(&mut s, "document.modeling_mode", json!({"mode": "suspend"}));
    assert!(execute(&mut s, "feature.delete", &json!({"id": original.0})).is_err());
    assert!(execute(&mut s, "document.rollback", &json!({"count": 0})).is_err());
    run(
        &mut s,
        "model.scale",
        json!({"bodies": [body], "factor": 2}),
    );
    run(
        &mut s,
        "model.scale",
        json!({"bodies": [body], "factor": 0.5}),
    );
    assert_eq!(s.document.features().len(), 2);
    run(
        &mut s,
        "document.modeling_mode",
        json!({"mode": "parametric"}),
    );
    run(
        &mut s,
        "model.scale",
        json!({"bodies": [body], "factor": 2}),
    );
    assert_eq!(s.document.features().len(), 3);
    run(
        &mut s,
        "feature.edit",
        json!({"id": original.0, "changes": {"size": [30, 30, 30]}}),
    );
    assert!((volume(&mut s, &body) - 8000.0).abs() < 1e-6);
    run(&mut s, "document.rollback", json!({"count": 1}));
    assert!((volume(&mut s, &body) - 27000.0).abs() < 1e-6);
    run(&mut s, "document.rollback", json!({}));
    assert!((volume(&mut s, &body) - 8000.0).abs() < 1e-6);
}

#[test]
fn failed_direct_commands_leave_the_document_and_undo_unchanged() {
    let mut s = Session::new();
    let body = box_model(&mut s);
    run(&mut s, "document.modeling_mode", json!({"mode": "direct"}));
    let before = s.document.def().clone();
    let depth = s.document.undo_depth();
    assert!(
        execute(
            &mut s,
            "model.scale",
            &json!({"bodies": [body], "factor": "unknown_parameter"})
        )
        .is_err()
    );
    assert_eq!(s.document.def(), &before);
    assert_eq!(s.document.undo_depth(), depth);
    assert!((volume(&mut s, &body) - 1000.0).abs() < 1e-6);
}

#[test]
fn direct_face_edits_keep_persistent_face_references_and_final_geometry() {
    let mut s = Session::new();
    let body = box_model(&mut s);
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .max_by(|a, b| {
            a["normal"][2]
                .as_f64()
                .unwrap()
                .total_cmp(&b["normal"][2].as_f64().unwrap())
        })
        .unwrap();
    let face = format!("{body}/{}", top["name"].as_str().unwrap());
    run(&mut s, "document.modeling_mode", json!({"mode": "suspend"}));
    run(
        &mut s,
        "model.offset_face",
        json!({"faces": [face], "distance": 3}),
    );
    assert!((volume(&mut s, &body) - 1300.0).abs() < 1e-6);
    run(
        &mut s,
        "model.press_pull",
        json!({"faces": [face], "distance": 2}),
    );
    assert!((volume(&mut s, &body) - 1500.0).abs() < 1e-6);
    assert_eq!(s.document.features().len(), 2);
    run(
        &mut s,
        "document.modeling_mode",
        json!({"mode": "parametric"}),
    );
    run(
        &mut s,
        "model.offset_face",
        json!({"faces": [face], "distance": -1}),
    );
    assert!((volume(&mut s, &body) - 1400.0).abs() < 1e-6);
}

#[test]
fn creating_solids_from_working_sketches_and_empty_direct_documents() {
    let mut s = Session::new();
    run(&mut s, "document.modeling_mode", json!({"mode": "direct"}));
    let sketch = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"sketch": sketch, "corner1": [0, 0], "corner2": [10, 10]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let extrusion = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": 10}),
    );
    assert_eq!(extrusion["direct_edit"], true);
    assert_eq!(s.document.bodies().len(), 1);
    assert_eq!(s.document.features().len(), 2, "base plus working sketch");
    let body = crate::body_id_to_string(*s.document.bodies().keys().next().unwrap());
    assert!((volume(&mut s, &body) - 1000.0).abs() < 1e-6);
    run(
        &mut s,
        "document.modeling_mode",
        json!({"mode": "parametric"}),
    );
    run(
        &mut s,
        "sketch.rectangle",
        json!({"sketch": sketch, "corner1": [20, 20], "corner2": [30, 30]}),
    );
    assert!((volume(&mut s, &body) - 1000.0).abs() < 1e-6);
}
