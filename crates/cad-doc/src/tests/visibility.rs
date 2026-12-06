//! Light bulbs: sketches and construction planes can be hidden like bodies,
//! the state is saved with the definition, and it never touches the model.

use super::*;

#[test]
fn sketches_and_planes_can_be_hidden_without_touching_the_model() {
    let mut doc = Document::new("bulbs");
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    let plane = doc.add_plane(PlaneFeature::Offset {
        to: None,
        base: PlaneRef::XY,
        distance: "5".into(),
    });
    let ex = doc.add_extrude(sk, vec![], "4", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    assert!(!doc.is_feature_hidden(sk) && !doc.is_feature_hidden(plane));
    assert!(doc.hidden_features().is_empty());

    // Display state: no undo step, nothing to regenerate, the model is the
    // same, and hiding twice changes nothing.
    let depth = doc.undo_depth();
    doc.set_feature_hidden(plane, true).unwrap();
    doc.set_feature_hidden(sk, true).unwrap();
    doc.set_feature_hidden(sk, true).unwrap();
    assert_eq!(doc.hidden_features(), &[sk, plane], "sorted by id");
    assert!(doc.is_feature_hidden(sk) && doc.is_feature_hidden(plane));
    assert_eq!(doc.undo_depth(), depth);
    assert!(!doc.is_dirty());
    let report = doc.regenerate();
    assert!(report.evaluated.is_empty(), "{report:?}");
    assert_eq!(doc.bodies().len(), 1);
    assert_eq!(doc.status(sk), FeatureStatus::Ok);
    assert!((total_volume(&doc) - 800.0).abs() < 1e-6);

    // A hidden sketch still drives the model.
    doc.set_parameter("h", "2 mm").unwrap();
    doc.edit_feature(ex, |f| {
        if let FeatureKind::Extrude(e) = &mut f.kind {
            e.distance = "h".into();
        }
    })
    .unwrap();
    doc.regenerate();
    assert!((total_volume(&doc) - 400.0).abs() < 1e-6);

    // Showing it again.
    doc.set_feature_hidden(sk, false).unwrap();
    doc.set_feature_hidden(sk, false).unwrap();
    assert_eq!(doc.hidden_features(), &[plane]);
    assert!(!doc.is_feature_hidden(sk));
}

#[test]
fn only_sketches_and_construction_planes_have_a_light_bulb() {
    let mut doc = Document::new("bulbs");
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    let ex = doc.add_extrude(sk, vec![], "4", Direction::Normal, Operation::NewBody);
    let bx = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["1".into(), "1".into(), "1".into()],
    });
    let plane = doc.add_plane(PlaneFeature::Offset {
        to: None,
        base: PlaneRef::XY,
        distance: "5".into(),
    });
    for f in doc.features() {
        assert_eq!(
            f.has_visibility(),
            f.id == sk || f.id == plane,
            "{} ({})",
            f.name,
            f.kind_label()
        );
    }
    assert!(matches!(
        doc.set_feature_hidden(ex, true),
        Err(DocError::WrongKind(id, _)) if id == ex
    ));
    assert!(matches!(
        doc.set_feature_hidden(bx, true),
        Err(DocError::WrongKind(..))
    ));
    assert!(matches!(
        doc.set_feature_hidden(FeatureId(99), true),
        Err(DocError::UnknownFeature(_))
    ));
    assert!(doc.hidden_features().is_empty());
    assert!(!doc.is_feature_hidden(FeatureId(99)));
}

#[test]
fn hidden_features_are_saved_loaded_and_forgotten_with_the_feature() {
    let mut doc = Document::new("bulbs");
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    let plane = doc.add_plane(PlaneFeature::Offset {
        to: None,
        base: PlaneRef::XY,
        distance: "5".into(),
    });
    let other = doc.add_sketch(PlaneRef::YZ);
    doc.set_feature_hidden(sk, true).unwrap();
    doc.set_feature_hidden(plane, true).unwrap();
    let text = doc.to_ron().unwrap();
    let mut back = Document::from_ron(&text).unwrap();
    assert!(back.is_feature_hidden(sk) && back.is_feature_hidden(plane));
    assert!(!back.is_feature_hidden(other));
    assert_eq!(back.def(), doc.def());
    // Deleting a feature forgets its light bulb...
    back.delete_feature(plane).unwrap();
    assert_eq!(back.hidden_features(), &[sk]);
    // ...and undoing the deletion brings the feature and its bulb back.
    assert!(back.undo());
    assert_eq!(back.hidden_features(), &[sk, plane]);
}

#[test]
fn definitions_without_hidden_features_load_and_odd_lists_are_tidied() {
    // A definition from before sketches had light bulbs.
    let doc = Document::from_ron("(name: \"Old\")").unwrap();
    assert!(doc.hidden_features().is_empty());
    // A hand-edited list in any order, with repeats, still answers.
    let def = DocumentDef {
        hidden_features: vec![FeatureId(5), FeatureId(2), FeatureId(5)],
        ..Default::default()
    };
    let doc = Document::from_def(def);
    assert_eq!(doc.hidden_features(), &[FeatureId(2), FeatureId(5)]);
    assert!(doc.is_feature_hidden(FeatureId(5)) && doc.is_feature_hidden(FeatureId(2)));
    assert!(!doc.is_feature_hidden(FeatureId(3)));
}

#[test]
fn profile_consumers_are_the_extrudes_and_revolves_built_on_a_sketch() {
    let mut doc = Document::new("consumers");
    let a = doc.add_sketch_with(PlaneRef::XY, rect_sketch(10.0, 10.0));
    let b = doc.add_sketch_with(PlaneRef::XY, rect_sketch(5.0, 5.0));
    assert!(doc.profile_consumers(a).is_empty());
    let e1 = doc.add_extrude(a, vec![], "2", Direction::Normal, Operation::NewBody);
    let r1 = doc.add_revolve(
        a,
        vec![],
        Vec2::ZERO,
        Vec2::new(0.0, 1.0),
        "360",
        Operation::NewBody,
    );
    let e2 = doc.add_extrude(b, vec![], "2", Direction::Normal, Operation::NewBody);
    assert_eq!(doc.profile_consumers(a), vec![e1, r1]);
    assert_eq!(doc.profile_consumers(b), vec![e2]);
    doc.delete_feature(e1).unwrap();
    assert_eq!(doc.profile_consumers(a), vec![r1]);
}
