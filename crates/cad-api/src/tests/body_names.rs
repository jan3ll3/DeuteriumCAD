//! Names of the bodies an operation makes (`body_name`, `split_name`).

use super::*;

fn name(s: &Session, body: &Value) -> String {
    s.document.body_name(crate::parse_body_id(body).unwrap())
}

fn split_box(s: &mut Session, args: Value) -> (Value, Value) {
    let r = run(
        s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [20, 10, 10]}),
    );
    let b = r["feature"]["created"][0].clone();
    let mut a = json!({"body": b, "plane": "YZ", "offset": 5});
    for (k, v) in args.as_object().unwrap() {
        a[k] = v.clone();
    }
    let r = run(s, "model.split_body", a);
    (b, r["feature"]["created"][0].clone())
}

#[test]
fn a_new_body_takes_the_name_asked_for_and_keeps_the_default_otherwise() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    );
    assert_eq!(name(&s, &r["feature"]["created"][0]), "Body1");
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [30, 0, 0], "radius": 5, "height": 10, "body_name": "Pin"}),
    );
    assert_eq!(name(&s, &r["feature"]["created"][0]), "Pin");
    // Blank is the default.
    let r = run(
        &mut s,
        "model.sphere",
        json!({"center": [60, 0, 0], "radius": 5, "body_name": "  "}),
    );
    assert_eq!(name(&s, &r["feature"]["created"][0]), "Body3");
    // Every command that makes bodies offers it.
    for c in [
        "model.extrude",
        "model.split_body",
        "generate.lattice",
        "mesh.convert",
    ] {
        assert!(crate::makes_bodies(c), "{c}");
    }
    assert!(!crate::makes_bodies("model.fillet"));
}

#[test]
fn several_new_bodies_are_numbered_after_the_name() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [5, 5, 5]}),
    );
    let b = r["feature"]["created"][0].clone();
    let r = run(
        &mut s,
        "model.pattern_linear",
        json!({"bodies": [b], "direction": [1, 0, 0], "spacing": 10, "count": 3, "body_name": "Tooth"}),
    );
    let made: Vec<String> = r["feature"]["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| name(&s, b))
        .collect();
    assert_eq!(made, ["Tooth", "Tooth (2)"], "{r}");
}

/// Janelle: "Split body, the two bodies would have the default of the first
/// name and the 2nd name would be the first name with -split1 -split2".
#[test]
fn a_split_keeps_the_name_and_the_piece_is_named_after_it() {
    let mut s = Session::new();
    let (b, piece) = split_box(&mut s, json!({}));
    assert_eq!(name(&s, &b), "Body1");
    assert_eq!(name(&s, &piece), "Body1-split1");
    // Splitting it again: the next number.
    let r = run(
        &mut s,
        "model.split_body",
        json!({"body": b, "plane": "YZ", "offset": 12}),
    );
    assert_eq!(name(&s, &r["feature"]["created"][0]), "Body1-split2");
    // No BodyN number was used up by the pieces.
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [50, 0, 0], "size": [5, 5, 5]}),
    );
    assert_eq!(name(&s, &r["feature"]["created"][0]), "Body2");
}

#[test]
fn a_split_names_both_bodies_as_asked_and_edits_rename_them() {
    let mut s = Session::new();
    // The body's name: the piece follows it.
    let (b, piece) = split_box(&mut s, json!({"body_name": "Lid"}));
    assert_eq!(name(&s, &b), "Lid");
    assert_eq!(name(&s, &piece), "Lid-split1");
    // Both.
    let mut s = Session::new();
    let (b, piece) = split_box(&mut s, json!({"body_name": "Base", "split_name": "Cap"}));
    assert_eq!(
        (name(&s, &b), name(&s, &piece)),
        ("Base".into(), "Cap".into())
    );
    // Renamed from the feature's dialog, one undo step.
    let split = s.document.features().last().unwrap().id;
    let depth = s.document.undo_depth();
    run(
        &mut s,
        "feature.edit",
        json!({"id": split.0, "changes": {"split_name": "Top", "offset": 4}}),
    );
    assert_eq!(name(&s, &piece), "Top");
    assert_eq!(s.document.undo_depth(), depth + 1);
    // Sending a name back unchanged renames nothing.
    run(
        &mut s,
        "feature.edit",
        json!({"id": split.0, "changes": {"body_name": "Base"}}),
    );
    assert_eq!(
        (name(&s, &b), name(&s, &piece)),
        ("Base".into(), "Top".into())
    );
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.undo", json!({}));
    assert_eq!(name(&s, &piece), "Cap");
}
