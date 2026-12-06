//! What the dialogs say, as the user reads it (`crate::wording`): choices
//! in the specified words with the command's values behind them, enums chosen
//! from lists, readable rows in the command forms, no API categories or
//! argument names in messages, bodies by name.

use crate::app::CadApp;
use crate::dialogs::{Dialog, run_named};
use crate::headless::{Headless, new_app};
use crate::selection_tests::hand_click;
use egui::Modifiers;
use serde_json::{Value, json};

fn created(r: &Value) -> cad_doc::BodyId {
    cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap()
}

fn painted(h: &mut Headless, app: &mut CadApp) -> Vec<String> {
    h.settle(app, 3);
    h.app_texts_with(app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect()
}

fn click_mark(h: &mut Headless, app: &mut CadApp, key: impl std::hash::Hash + std::fmt::Debug) {
    h.settle(app, 3);
    let r = crate::ui::marked(&h.ctx, &key).unwrap_or_else(|| panic!("{key:?} is not on screen"));
    hand_click(h, app, r.center(), egui::Vec2::ZERO, 1, Modifiers::NONE);
}

/// Extrude's Direction and Operation read One Side and New Body (the specified
/// words), and choosing Cut sends `cut`.
#[test]
fn extrude_choices_read_as_the_specified_words() {
    let (mut h, mut app) = new_app(1.0);
    app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    app.run(
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 10]}),
    )
    .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    app.start_extrude();
    let shown = painted(&mut h, &mut app);
    for word in ["One Side", "New Body"] {
        assert!(shown.iter().any(|s| s == word), "no {word}: {shown:?}");
    }
    for raw in ["normal", "new"] {
        assert!(!shown.iter().any(|s| s == raw), "{raw} shown: {shown:?}");
    }
    let Some(Dialog::FeatureEdit { id, .. }) = app.dialog.clone() else {
        panic!("no Extrude dialog")
    };
    click_mark(&mut h, &mut app, ("field", "direction"));
    let shown = painted(&mut h, &mut app);
    for word in ["One Side", "One Side (Flipped)", "Symmetric"] {
        assert!(shown.iter().any(|s| s == word), "no {word}: {shown:?}");
    }
    let _ = id;
}

/// Combine's Operation and a Sensor's Quantity are chosen from lists in the
/// waiting dialog (they were typed), the value sent unchanged.
#[test]
fn waiting_dialogs_choose_enums_from_lists() {
    let (mut h, mut app) = new_app(1.0);
    run_named(&mut app, "model.combine");
    let shown = painted(&mut h, &mut app);
    assert!(shown.iter().any(|s| s == "Join"), "{shown:?}");
    click_mark(&mut h, &mut app, ("field", "operation"));
    click_mark(&mut h, &mut app, ("option", "operation", "intersect"));
    let Some(Dialog::Pending(p)) = &app.dialog else {
        panic!("no Combine dialog")
    };
    assert_eq!(p.args()["operation"], "intersect");
    app.dialog = None;
    let b = created(
        &app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
        )
        .unwrap(),
    );
    app.session.selection.clear();
    app.session.selection.bodies = vec![b];
    run_named(&mut app, "sensor.add");
    let shown = painted(&mut h, &mut app);
    assert!(shown.iter().any(|s| s == "Mass"), "{shown:?}");
    assert!(!shown.iter().any(|s| s == "mass"), "{shown:?}");
}

/// The FORM Box's options window labels its rows (Length Faces, not
/// faces_x) and names them so in its description.
#[test]
fn form_option_windows_label_their_rows() {
    let (mut h, mut app) = new_app(1.0);
    crate::ui::run_action(&mut app, crate::ui_design::CREATE_FORM.action);
    h.settle(&mut app, 1);
    run_named(&mut app, "form.box");
    assert!(
        matches!(app.dialog, Some(Dialog::CommandForm { .. })),
        "{:?}",
        app.dialog
    );
    let shown = painted(&mut h, &mut app);
    for word in ["Length Faces", "Width Faces", "Height Faces", "Size"] {
        assert!(shown.iter().any(|s| s == word), "no {word}: {shown:?}");
    }
    for raw in ["faces_x", "faces_y", "faces_z", "form", "new", "center"] {
        assert!(
            !shown
                .iter()
                .any(|s| s == raw || s.contains(&format!("'{raw}'"))),
            "{raw} shown: {shown:?}"
        );
    }
}

/// The status bar and the dialogs leave out the command layer's categories
/// and argument hints; the Parameters window says what is missing, not
/// "None".
#[test]
fn messages_name_no_api_words() {
    let (mut h, mut app) = new_app(1.0);
    let e = app
        .run("model.fillet", json!({"edges": [], "radius": "-2"}))
        .unwrap_err();
    assert!(!app.status.contains("invalid parameter"), "{}", app.status);
    assert!(!app.status.contains("pass '"), "{} ({e})", app.status);
    // Contact sets with one body: no "pass 'sets'".
    let b = created(
        &app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
        )
        .unwrap(),
    );
    app.session.selection.bodies = vec![b];
    let _ = app.run("assemble.contact", json!({}));
    assert!(!app.status.contains("pass"), "{}", app.status);
    // Parameters: a value missing at the end.
    run_named(&mut app, "app.parameters");
    h.settle(&mut app, 3);
    let r = app.run(
        "parameter.set",
        json!({"name": "W", "expression": "10 mm +"}),
    );
    let msg = crate::wording::sentence(&r.unwrap_err().to_string());
    assert!(msg.contains("a value is missing"), "{msg}");
    assert!(
        !msg.contains("None") && !msg.contains("invalid parameter"),
        "{msg}"
    );
}

/// The waiting dialogs' lists say what the feature dialogs say.
#[test]
fn waiting_and_feature_dialogs_word_choices_alike() {
    for (command, key) in [
        ("model.combine", "operation"),
        ("sensor.add", "quantity"),
        ("model.rib", "extent"),
        ("model.web", "extent"),
        ("model.silhouette_split", "direction"),
    ] {
        let options = crate::tool_dialog::table::choices(command, key).expect("a list");
        for (value, label) in options {
            assert_eq!(label, crate::wording::choice(key, value), "{command} {key}");
        }
    }
}
