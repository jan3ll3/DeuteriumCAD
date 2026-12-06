use crate::app::CadApp;
use crate::dialogs::{self, Dialog};
use crate::headless::{Headless, new_app, pointer_button, pointer_move};
use serde_json::json;

fn scene() -> (Headless, CadApp, String) {
    let (mut h, mut app) = new_app(1.0);
    let body = app
        .run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
        )
        .unwrap()["feature"]["created"][0]
        .as_str()
        .unwrap()
        .to_string();
    h.settle(&mut app, 2);
    (h, app, body)
}

fn click(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

fn volume(app: &mut CadApp, body: &str) -> f64 {
    assert!(
        app.session
            .document
            .bodies()
            .values()
            .all(|b| cad_brep::validate(b).is_empty())
    );
    app.run("body.info", json!({"body": body})).unwrap()["volume"]
        .as_f64()
        .unwrap()
}

#[test]
fn modeling_mode_dialog_suspends_and_timeline_resumes_after_one_block() {
    let (mut h, mut app, body) = scene();
    dialogs::run_named(&mut app, "document.modeling_mode");
    assert!(matches!(app.dialog, Some(Dialog::ModelingMode)));
    h.settle(&mut app, 3);
    let p = crate::ui::marked(&h.ctx, ("modeling_mode", "suspend"))
        .unwrap()
        .center();
    click(&mut h, &mut app, p);
    assert_eq!(app.session.document.modeling_mode().name(), "suspended");
    assert!(app.dialog.is_none());
    app.run("model.scale", json!({"bodies": [body], "factor": 2}))
        .unwrap();
    h.settle(&mut app, 2);
    assert_eq!(app.session.document.features().len(), 2);
    assert!((volume(&mut app, &body) - 8000.0).abs() < 1e-6);
    // The command palette's Finish Direct Edits also commits its preview
    // and leaves one undo step, rather than an intermediate operation that
    // the next frame would immediately recapture.
    dialogs::run_named(&mut app, "model.scale");
    h.settle(&mut app, 2);
    let id = app.session.document.features().last().unwrap().id;
    app.run(
        "feature.edit",
        json!({"id": id.0, "changes": {"factor": "0.5"}}),
    )
    .unwrap();
    app.run("document.capture_direct", json!({})).unwrap();
    h.settle(&mut app, 2);
    assert!(app.dialog.is_none());
    assert_eq!(app.session.document.features().len(), 2);
    assert!((volume(&mut app, &body) - 1000.0).abs() < 1e-6);
    app.run("document.undo", json!({})).unwrap();
    h.settle(&mut app, 2);
    assert!((volume(&mut app, &body) - 8000.0).abs() < 1e-6);
    let p = crate::ui::marked(&h.ctx, "resume_parametric")
        .unwrap()
        .center();
    click(&mut h, &mut app, p);
    assert!(app.session.document.modeling_mode().is_parametric());
    assert_eq!(app.session.document.features().len(), 2);
    assert!((volume(&mut app, &body) - 8000.0).abs() < 1e-6);
}

#[test]
fn direct_dialog_previews_wait_for_ok_and_cancel_restores_the_solid() {
    let (mut h, mut app, body) = scene();
    app.run("document.modeling_mode", json!({"mode": "direct"}))
        .unwrap();
    for cancel in [true, false] {
        app.run("select.set", json!({"bodies": [body]})).unwrap();
        dialogs::run_named(&mut app, "model.scale");
        h.settle(&mut app, 2);
        assert!(app.dialog.is_some(), "{}", app.status);
        let id = app.session.document.features().last().unwrap().id;
        assert_ne!(Some(id), app.session.document.modeling_mode().base());
        app.run(
            "feature.edit",
            json!({"id": id.0, "changes": {"factor": "2"}}),
        )
        .unwrap();
        h.settle(&mut app, 2);
        assert_eq!(
            app.session.document.features().len(),
            2,
            "live preview must remain editable"
        );
        assert!((volume(&mut app, &body) - 8000.0).abs() < 1e-6);
        if cancel {
            app.dialog.take().unwrap().cancel(&mut app);
        } else {
            Dialog::commit_open(&mut app);
        }
        h.settle(&mut app, 2);
        assert_eq!(app.session.document.features().len(), 1);
        assert!((volume(&mut app, &body) - if cancel { 1000.0 } else { 8000.0 }).abs() < 1e-6);
    }
    app.run("document.undo", json!({})).unwrap();
    h.settle(&mut app, 2);
    assert!((volume(&mut app, &body) - 1000.0).abs() < 1e-6);
    app.run("document.redo", json!({})).unwrap();
    h.settle(&mut app, 2);
    assert!((volume(&mut app, &body) - 8000.0).abs() < 1e-6);
}

#[test]
fn preview_modeling_mode_dialog() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let (mut h, mut app, _) = scene();
    dialogs::run_named(&mut app, "document.modeling_mode");
    h.settle(&mut app, 20);
    h.app_frame(&mut app)
        .save_png(&dir.join("modeling-mode.png"), 1);
}
