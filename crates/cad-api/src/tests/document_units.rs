use super::*;

#[test]
fn mixed_units_create_valid_geometry_and_settings_do_not_rescale_it() {
    let mut session = Session::new();
    let created = run(
        &mut session,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["1in", "2cm", "3mm"]}),
    );
    let body = created["feature"]["created"][0].clone();
    let info = run(&mut session, "body.info", json!({"body": body}));
    let volume = info["volume"].as_f64().unwrap();
    assert!((volume - 25.4 * 20.0 * 3.0).abs() < 1e-6);
    assert_eq!(info["validation_issues"], json!([]));
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "in", "angle_unit": "rad", "length_precision": 4, "grid_spacing_mm": 6.35, "snap_increment_mm": 3.175}}),
    );
    let after = run(&mut session, "body.info", json!({"body": body}));
    assert_eq!(after["volume"], info["volume"]);
    assert_eq!(
        session.document.settings().length_unit,
        cad_doc::LengthUnit::Inch
    );
    let bytes = cad_io::native::document_to_bytes(&session.document).unwrap();
    let mut reopened = cad_io::native::document_from_bytes(&bytes).unwrap();
    assert_eq!(reopened.settings(), session.document.settings());
    reopened.regenerate();
    session.document = reopened;
    let reopened_info = run(&mut session, "body.info", json!({"body": body}));
    assert_eq!(reopened_info["volume"], info["volume"]);
    assert_eq!(reopened_info["validation_issues"], json!([]));
}

#[test]
fn bare_text_uses_document_units_while_json_numbers_remain_canonical() {
    let mut session = Session::new();
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "in"}}),
    );
    let spec = find_command("sketch.circle").unwrap();
    let text = commands::unit_input::normalize(
        &session,
        spec,
        &json!({"center": ["1", "2cm"], "radius": "1/2in"}),
    )
    .unwrap();
    assert_eq!(text["center"], json!([25.4, 20.0]));
    assert_eq!(text["radius"], 12.7);
    let numeric = commands::unit_input::normalize(
        &session,
        spec,
        &json!({"center": [1.0, 2.0], "radius": 1.0}),
    )
    .unwrap();
    assert_eq!(numeric["radius"], 1.0);
    for unit in cad_doc::LengthUnit::ALL {
        let text = format!("{}{}", 25.4 / unit.millimeters(), unit.symbol());
        let value =
            commands::unit_input::normalize(&session, spec, &json!({"radius": text})).unwrap();
        assert!((value["radius"].as_f64().unwrap() - 25.4).abs() < 1e-8);
    }
}

#[test]
fn settings_are_undoable_and_reject_invalid_edits_without_mutation() {
    let mut session = Session::new();
    let original = session.document.settings();
    let depth = session.document.undo_depth();
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "ft"}}),
    );
    assert_eq!(session.document.undo_depth(), depth + 1);
    run(&mut session, "document.undo", json!({}));
    assert_eq!(session.document.settings(), original);
    run(&mut session, "document.redo", json!({}));
    assert_eq!(
        session.document.settings().length_unit,
        cad_doc::LengthUnit::Foot
    );
    let saved = session.document.settings();
    for settings in [
        json!({"grid_spacing_mm": -1}),
        json!({"length_precision": 10}),
        json!({"length_unit": "potato"}),
        json!({"unknown": 1}),
    ] {
        assert!(
            execute(
                &mut session,
                "document.set_settings",
                &json!({"settings": settings})
            )
            .is_err()
        );
        assert_eq!(session.document.settings(), saved);
    }
    let depth = session.document.undo_depth();
    assert!(
        execute(
            &mut session,
            "model.box",
            &json!({"corner": [0, 0, 0], "size": ["1in", "1deg", "1mm"]})
        )
        .is_err()
    );
    assert_eq!(session.document.undo_depth(), depth);
}

#[test]
fn typed_feature_expressions_are_frozen_when_document_units_change() {
    let mut session = Session::new();
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "in"}}),
    );
    let created = run(
        &mut session,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["1", "2", "3"]}),
    );
    let body = created["feature"]["created"][0].clone();
    let before = run(&mut session, "body.info", json!({"body": body}));
    assert!((before["volume"].as_f64().unwrap() - 6.0 * 25.4_f64.powi(3)).abs() < 1e-6);
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "cm"}}),
    );
    let after = run(&mut session, "body.info", json!({"body": body}));
    assert_eq!(before["volume"], after["volume"]);
    assert_eq!(after["validation_issues"], json!([]));
}

#[test]
fn angular_inputs_and_direction_vectors_use_their_physical_kind() {
    let mut session = Session::new();
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "ft", "angle_unit": "turn"}}),
    );
    let spec = find_command("model.revolve").unwrap();
    for unit in cad_doc::AngleUnit::ALL {
        let input = format!("{}{}", std::f64::consts::PI / unit.radians(), unit.symbol());
        let args = commands::unit_input::normalize(
            &session,
            spec,
            &json!({"angle": input, "axis_dir": ["0", "1"]}),
        )
        .unwrap();
        // A value arrives as the plain number the command takes: degrees.
        let angle = args["angle"].as_f64().expect("a number");
        assert!((angle - 180.0).abs() < 1e-9, "{}: {angle}", unit.symbol());
        assert_eq!(args["axis_dir"], json!([0.0, 1.0]));
    }
}

#[test]
fn legacy_native_documents_without_settings_use_mm_and_degrees() {
    let session = Session::new();
    let mut definition = serde_json::to_value(session.document.def()).unwrap();
    definition.as_object_mut().unwrap().remove("settings");
    let definition: cad_doc::DocumentDef = serde_json::from_value(definition).unwrap();
    assert_eq!(definition.settings, cad_doc::DocumentSettings::default());
}

#[test]
fn feature_edits_preserve_enum_controls_while_converting_lengths() {
    let mut session = Session::new();
    new_sketch(&mut session);
    run(
        &mut session,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 10]}),
    );
    let created = run(&mut session, "model.extrude", json!({"distance": "1in"}));
    let body = created["feature"]["created"][0].clone();
    let feature = session.document.features().last().unwrap().id;
    run(
        &mut session,
        "feature.edit",
        json!({"id": feature.0, "changes": {"direction": "reverse", "distance": "1cm"}}),
    );
    let info = run(&mut session, "body.info", json!({"body": body}));
    assert!((info["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-6);
    assert_eq!(info["validation_issues"], json!([]));
}

#[test]
fn physical_parameter_expressions_use_defaults_without_scaling_counts() {
    let mut session = Session::new();
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "in"}}),
    );
    run(
        &mut session,
        "parameter.set",
        json!({"name": "Width", "expression": "25.4mm"}),
    );
    run(
        &mut session,
        "parameter.set",
        json!({"name": "Span", "expression": "Width + 1"}),
    );
    run(
        &mut session,
        "parameter.set",
        json!({"name": "Copies", "expression": "2*3"}),
    );
    assert_eq!(
        session.document.parameter_value("Span"),
        Some(cad_doc::Value::mm(50.8))
    );
    assert_eq!(
        session.document.parameter_value("Copies"),
        Some(cad_doc::Value::number(6.0))
    );
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "cm"}}),
    );
    assert_eq!(
        session.document.parameter_value("Span"),
        Some(cad_doc::Value::mm(50.8))
    );
}

#[test]
fn editing_a_scale_converts_its_pivot_but_keeps_the_factor_dimensionless() {
    let mut session = Session::new();
    let made = run(
        &mut session,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    );
    let body = made["feature"]["created"][0].clone();
    // Scale updates its input body rather than allocating a new body ID.
    run(
        &mut session,
        "model.scale",
        json!({"bodies": [body.clone()], "factor": 2, "point": [0, 0, 0]}),
    );
    let feature = session.document.features().last().unwrap().id;
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "in"}}),
    );
    run(
        &mut session,
        "feature.edit",
        json!({"id": feature.0, "changes": {"point": ["1in", "0mm", "0mm"], "factor": "3"}}),
    );
    let info = run(&mut session, "body.info", json!({"body": body}));
    assert!((info["volume"].as_f64().unwrap() - 27000.0).abs() < 1e-6);
    assert_eq!(info["validation_issues"], json!([]));
}

#[test]
fn values_typed_in_other_units_stay_values_and_expressions_stay_expressions() {
    let mut session = Session::new();
    run(
        &mut session,
        "document.set_settings",
        json!({"settings": {"length_unit": "in", "angle_unit": "turn"}}),
    );
    new_sketch(&mut session);
    let line = run(
        &mut session,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )["entities"][0]
        .clone();
    let r = run(
        &mut session,
        "sketch.constrain",
        json!({"kind": "length", "entities": [line], "value": "2"}),
    );
    let id = r["constraint"].clone();
    let dimension = |s: &mut Session| {
        info(s)["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .cloned()
            .expect("the length dimension")
    };
    // A bare number, a number with a unit, a fraction and a compound length
    // are values: the dimension has no expression (no `fx:`), so it stays
    // editable and draggable as a number, in the API's millimetres.
    for (text, mm) in [
        ("2", 50.8),
        ("1/2in", 12.7),
        ("25.4mm", 25.4),
        ("5ft 3in", 1600.2),
        ("2 1/2 in", 63.5),
    ] {
        if text != "2" {
            run(
                &mut session,
                "sketch.set_dimension",
                json!({"constraint": id, "value": text}),
            );
        }
        let d = dimension(&mut session);
        assert_eq!(d["expression"], Value::Null, "{text}");
        assert!(
            (d["value"].as_f64().unwrap() - mm).abs() < 1e-9,
            "{text}: {d}"
        );
    }
    // An expression stays one, with its units frozen in millimetres.
    run(
        &mut session,
        "sketch.set_dimension",
        json!({"constraint": id, "value": "2 + 3"}),
    );
    let d = dimension(&mut session);
    assert!(d["expression"].is_string(), "{d}");
    assert!((d["value"].as_f64().unwrap() - 127.0).abs() < 1e-9, "{d}");
    // Angles: a bare number is in the document's angle unit and arrives as
    // degrees, which is what the commands take.
    let other = run(
        &mut session,
        "sketch.line",
        json!({"start": [0, 0], "end": [0, 10]}),
    )["entities"][0]
        .clone();
    let r = run(
        &mut session,
        "sketch.constrain",
        json!({"kind": "angle", "entities": [line, other], "value": "0.25"}),
    );
    let angle = r["constraint"].clone();
    let d = info(&mut session)["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == angle)
        .cloned()
        .unwrap();
    assert_eq!(d["expression"], Value::Null, "{d}");
    assert!((d["value"].as_f64().unwrap() - 90.0).abs() < 1e-9, "{d}");
    // Features take the same path: a typed `2` is a 2 in extrude.
    run(
        &mut session,
        "sketch.rectangle",
        json!({"corner1": [20, 20], "corner2": [30, 30]}),
    );
    let created = run(&mut session, "model.extrude", json!({"distance": "2"}));
    let body = created["feature"]["created"][0].clone();
    let info = run(&mut session, "body.info", json!({"body": body}));
    assert!((info["volume"].as_f64().unwrap() - 100.0 * 50.8).abs() < 1e-6);
}
