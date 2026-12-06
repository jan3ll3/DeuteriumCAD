use super::*;

fn model() -> (Document, FeatureId, BodyId) {
    let mut doc = Document::new("history modes");
    doc.set_parameter("width", "10 mm").unwrap();
    let id = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["width".into(), "10".into(), "10".into()],
    });
    doc.regenerate();
    let body = BodyId::new(id, 0);
    doc.rename_body(body, "Bracket");
    (doc, id, body)
}

fn scale(doc: &mut Document, body: BodyId, factor: &str) {
    doc.add_transform(TransformFeature::Scale {
        bodies: vec![BodyRef(body)],
        point: Point3::ZERO,
        factor: factor.into(),
    });
    assert!(doc.regenerate().failed.is_empty());
    assert!(doc.capture_direct_edits().unwrap());
    assert!(doc.regenerate().failed.is_empty());
}

fn valid_volume(doc: &Document, body: BodyId, expected: f64) {
    let body = doc.body(body).expect("same body identity");
    assert!(cad_brep::validate(body).is_empty());
    assert!((volume(body) - expected).abs() < expected * 1e-6);
}

#[test]
fn direct_modeling_discards_history_and_updates_one_snapshot() {
    let (mut doc, original, body) = model();
    let names: Vec<_> = doc
        .body(body)
        .unwrap()
        .faces
        .iter()
        .map(|(_, f)| f.name)
        .collect();
    let depth = doc.undo_depth();
    doc.set_modeling_mode("direct").unwrap();
    doc.regenerate();
    assert_eq!(doc.undo_depth(), depth + 1);
    assert!(doc.feature(original).is_none());
    assert_eq!(doc.features().len(), 1);
    assert_eq!(doc.body_name(body), "Bracket");
    assert_eq!(
        names,
        doc.body(body)
            .unwrap()
            .faces
            .iter()
            .map(|(_, f)| f.name)
            .collect::<Vec<_>>()
    );
    valid_volume(&doc, body, 1000.0);
    scale(&mut doc, body, "2");
    scale(&mut doc, body, "0.5");
    assert_eq!(doc.features().len(), 1);
    valid_volume(&doc, body, 1000.0);
    doc.set_parameter("width", "30 mm").unwrap();
    doc.regenerate();
    valid_volume(&doc, body, 1000.0);
}

#[test]
fn suspended_modeling_is_a_replacement_interruption_then_new_parametric_history() {
    let (mut doc, original, body) = model();
    let original_feature = doc.feature(original).unwrap().clone();
    doc.set_modeling_mode("suspend").unwrap();
    doc.regenerate();
    assert!(doc.rename_feature(original, "Changed").is_err());
    assert!(doc.delete_feature(original).is_err());
    assert!(doc.set_rollback(Some(0)).is_err());
    scale(&mut doc, body, "2");
    scale(&mut doc, body, "0.5");
    scale(&mut doc, body, "2");
    assert_eq!(doc.features().len(), 2);
    assert_eq!(doc.feature(original), Some(&original_feature));
    valid_volume(&doc, body, 8000.0);
    // The suspended mode and final state survive reopening.
    let mut doc = Document::from_ron(&doc.to_ron().unwrap()).unwrap();
    assert_eq!(doc.modeling_mode().name(), "suspended");
    doc.regenerate();
    valid_volume(&doc, body, 8000.0);
    doc.set_modeling_mode("parametric").unwrap();
    let after = doc.add_transform(TransformFeature::Scale {
        bodies: vec![BodyRef(body)],
        point: Point3::ZERO,
        factor: "0.5".into(),
    });
    assert!(doc.regenerate().failed.is_empty());
    valid_volume(&doc, body, 1000.0);
    // Editing the original history changes the rolled-back original, but
    // cannot reach past the replacement to reshape the resumed model.
    doc.set_parameter("width", "30 mm").unwrap();
    assert!(doc.regenerate().failed.is_empty());
    valid_volume(&doc, body, 1000.0);
    doc.set_rollback(Some(1)).unwrap();
    doc.regenerate();
    valid_volume(&doc, body, 3000.0);
    doc.set_rollback(None).unwrap();
    doc.regenerate();
    doc.edit_feature(after, |f| {
        if let FeatureKind::Transform(TransformFeature::Scale { factor, .. }) = &mut f.kind {
            *factor = "1".into();
        }
    })
    .unwrap();
    doc.regenerate();
    valid_volume(&doc, body, 8000.0);
    doc.edit_feature(original, |f| {
        if let FeatureKind::Primitive(PrimitiveFeature::Box { size, .. }) = &mut f.kind {
            size[0] = "missing_parameter".into();
        }
    })
    .unwrap();
    doc.regenerate();
    assert_eq!(doc.status(original), FeatureStatus::Error);
    assert_eq!(doc.status(after), FeatureStatus::Ok);
    valid_volume(&doc, body, 8000.0);
    let next = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::new(50.0, 0.0, 0.0),
        size: ["5".into(), "5".into(), "5".into()],
    });
    let next_body = BodyId::new(next, 0);
    let next_scale = doc.add_transform(TransformFeature::Scale {
        bodies: vec![BodyRef(next_body)],
        point: Point3::ZERO,
        factor: "2".into(),
    });
    doc.regenerate();
    assert_eq!(doc.status(next_scale), FeatureStatus::Ok);
    valid_volume(&doc, next_body, 1000.0);
}

#[test]
fn direct_snapshots_preserve_meshes_and_body_display_and_component_state() {
    let (mut doc, _, body) = model();
    let component = doc.create_component(Some("Assembly"), &[]);
    let mesh = cad_mesh::Mesh::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![[0, 1, 2]],
    );
    let mesh_feature = doc.add_import("mesh", vec![], vec![("Triangle".into(), mesh)]);
    doc.regenerate();
    let mesh_body = BodyId::new(mesh_feature, 0);
    assert_eq!(doc.component_of(mesh_body).unwrap().id, component);
    doc.set_body_material(&[body], Some("steel"));
    doc.set_body_hidden(body, true);
    doc.set_modeling_mode("direct").unwrap();
    doc.regenerate();
    assert!(doc.is_body_hidden(body));
    assert_eq!(doc.assigned_material(body), Some("steel"));
    assert_eq!(doc.component_of(mesh_body).unwrap().id, component);
    let mut reopened = Document::from_ron(&doc.to_ron().unwrap()).unwrap();
    reopened.regenerate();
    assert_eq!(reopened.bodies().len(), 2);
    assert_eq!(
        reopened
            .body(mesh_body)
            .unwrap()
            .mesh
            .as_ref()
            .unwrap()
            .triangle_count(),
        1
    );
    assert_eq!(reopened.component_of(mesh_body).unwrap().id, component);
    assert_eq!(reopened.body_name(body), "Bracket");
}

#[test]
fn replacement_erases_removed_bodies_and_handles_new_body_ids() {
    let (mut doc, original, old) = model();
    doc.set_modeling_mode("suspend").unwrap();
    doc.regenerate();
    doc.add_boolean(BodyRef(old), vec![], Operation::Cut, false);
    doc.regenerate();
    doc.capture_direct_edits().unwrap();
    doc.regenerate();
    assert!(doc.bodies().is_empty());
    let new = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["5".into(), "5".into(), "5".into()],
    });
    doc.regenerate();
    doc.capture_direct_edits().unwrap();
    doc.regenerate();
    let new_body = BodyId::new(new, 0);
    assert!(doc.feature(new).is_none());
    scale(&mut doc, new_body, "2");
    valid_volume(&doc, new_body, 1000.0);
    doc.set_modeling_mode("parametric").unwrap();
    // A new body added before the block also cannot leak through it.
    doc.set_rollback(Some(1)).unwrap();
    doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["20".into(), "20".into(), "20".into()],
    });
    doc.set_rollback(None).unwrap();
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 1);
    assert!(doc.body(BodyId::new(original, 0)).is_none());
    valid_volume(&doc, new_body, 1000.0);
}

#[test]
fn modeling_mode_changes_undo_redo_and_reject_rolled_back_conversion() {
    let (mut doc, original, body) = model();
    doc.set_rollback(Some(0)).unwrap();
    assert!(doc.set_modeling_mode("direct").is_err());
    doc.set_rollback(None).unwrap();
    doc.set_modeling_mode("direct").unwrap();
    doc.regenerate();
    assert!(doc.undo());
    doc.regenerate();
    assert!(doc.modeling_mode().is_parametric());
    assert!(doc.feature(original).is_some());
    valid_volume(&doc, body, 1000.0);
    assert!(doc.redo());
    doc.regenerate();
    assert_eq!(doc.modeling_mode().name(), "direct");
    assert!(doc.feature(original).is_none());
    doc.set_modeling_mode("parametric").unwrap();
    assert!(doc.undo());
    doc.regenerate();
    assert_eq!(doc.modeling_mode().name(), "direct");
}
