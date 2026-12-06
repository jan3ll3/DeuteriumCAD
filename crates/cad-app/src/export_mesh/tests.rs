//! UTILITIES > MAKE > Export Mesh, driven the way a user drives it: the
//! real application, headless, with native dialogs off.

use super::*;
use crate::dialogs::Dialog;
use crate::headless::{Headless, new_app, pointer_button, pointer_move};
use crate::ui::marked;
use serde_json::json;

fn click(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

/// A 10 × 20 × 30 box (12 triangles) and a cylinder of radius 5 beside it.
fn scene() -> (Headless, CadApp, cad_doc::BodyId, cad_doc::BodyId) {
    let (mut h, mut app) = new_app(1.0);
    let b = app
        .run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [10, 20, 30]}),
        )
        .unwrap();
    let bx = cad_api::parse_body_id(&b["feature"]["created"][0]).unwrap();
    let c = app
        .run(
            "model.cylinder",
            json!({"base": [50, 0, 0], "radius": 5, "height": 20}),
        )
        .unwrap();
    let cyl = cad_api::parse_body_id(&c["feature"]["created"][0]).unwrap();
    app.session.selection.clear();
    h.settle(&mut app, 3);
    (h, app, bx, cyl)
}

fn open_utilities(h: &mut Headless, app: &mut CadApp) {
    let at = marked(&h.ctx, ("ribbon_tab", "UTILITIES"))
        .expect("the UTILITIES tab")
        .center();
    click(h, app, at);
}

/// Presses the Export Mesh button of UTILITIES > MAKE.
fn press_the_button(h: &mut Headless, app: &mut CadApp) {
    open_utilities(h, app);
    let at = marked(&h.ctx, ("ribbon", "Export Mesh"))
        .expect("Export Mesh is on MAKE")
        .center();
    click(h, app, at);
}

fn pending(app: &CadApp) -> &Pending {
    match &app.dialog {
        Some(Dialog::Pending(p)) => p,
        other => panic!("no Export Mesh dialog: {} ({other:?})", app.status),
    }
}

fn set(app: &mut CadApp, key: &str, text: &str) {
    let Some(Dialog::Pending(p)) = &mut app.dialog else {
        panic!("no dialog");
    };
    let f = p.fields.iter_mut().find(|f| f.0 == key).unwrap();
    f.2 = text.to_string();
}

fn held(app: &CadApp) -> Vec<cad_doc::BodyId> {
    pending(app).inputs[0]
        .held
        .iter()
        .filter_map(|i| match i {
            Item::Body(b) => Some(*b),
            _ => None,
        })
        .collect()
}

/// The count the dialog shows.
fn shown(h: &mut Headless, app: &mut CadApp) -> Option<usize> {
    h.settle(app, 2);
    h.app_texts_with(app, Vec::new()).iter().find_map(|t| {
        t.text
            .strip_prefix("Triangles: ")
            .map(|n| n.replace(',', "").parse().unwrap())
    })
}

/// Presses OK where the dialog has it after its last change.
fn press_ok(h: &mut Headless, app: &mut CadApp) {
    h.settle(app, 2);
    let ok = marked(&h.ctx, ("dialog", "ok")).expect("OK").center();
    click(h, app, ok);
}

/// Is `label` painted in the dialog now?
fn painted(h: &mut Headless, app: &mut CadApp, label: &str) -> bool {
    h.settle(app, 2);
    h.app_texts_with(app, Vec::new())
        .iter()
        .any(|t| t.text == label)
}

/// What `io.export` says the result has.
fn counted(app: &mut CadApp, args: serde_json::Value) -> usize {
    let mut a = args;
    a["dry_run"] = json!(true);
    cad_api::execute(&mut app.session, "io.export", &a).unwrap()["triangles"]
        .as_u64()
        .unwrap() as usize
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "deuteriumcad-export-mesh-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn it_is_called_export_mesh_and_is_in_make_not_3d_print() {
    use crate::ui::MenuEntry;
    let names: Vec<&str> = crate::ui_design::MAKE_MENU
        .iter()
        .filter_map(|e| match e {
            MenuEntry::Item(t) => Some(t.name),
            _ => None,
        })
        .collect();
    assert_eq!(names, ["Export Mesh", "Render"]);
    assert!(
        crate::ui_design::EXPORT_MESH
            .tip
            .contains("export bodies as a mesh (STL, OBJ or 3MF) for a slicer or other software")
    );
    let (mut h, mut app, _, _) = scene();
    open_utilities(&mut h, &mut app);
    let texts = h.app_texts_with(&mut app, Vec::new());
    assert!(texts.iter().any(|t| t.text == "Export Mesh"));
    assert!(!texts.iter().any(|t| t.text == "3D Print"));
}

#[test]
fn the_button_opens_the_dialog_with_the_defaults() {
    let (mut h, mut app, bx, cyl) = scene();
    press_the_button(&mut h, &mut app);
    let p = pending(&app);
    assert_eq!(p.title, "Export Mesh");
    assert_eq!(p.command, "io.export");
    // Nothing was selected: every visible body.
    let mut bodies = held(&app);
    bodies.sort();
    let mut all = vec![bx, cyl];
    all.sort();
    assert_eq!(bodies, all);
    let value = |k: &str| value(pending(&app), k).to_string();
    assert_eq!(value("format"), "stl");
    assert_eq!(value("units"), "mm");
    assert_eq!(value("refinement"), "medium");
    // The preset's numbers wait behind Custom.
    assert_eq!(value("chord"), "0.02");
    assert_eq!(value("angle"), "15");
    assert_eq!(hidden_values(pending(&app)), ["chord", "angle"]);
    assert!(!painted(&mut h, &mut app, "Surface Deviation (mm)"));
    assert!(!painted(&mut h, &mut app, "Normal Deviation (°)"));
    for label in ["Format", "Units", "Refinement"] {
        assert!(painted(&mut h, &mut app, label), "{label}");
    }
    for key in ["format", "units", "refinement"] {
        assert!(marked(&h.ctx, ("field", key)).is_some(), "{key}");
    }
    // The count is what the command says for the same values, shown live.
    let want = counted(&mut app, json!({"refinement": "medium"}));
    assert_eq!(shown(&mut h, &mut app), Some(want));
    assert!(want > 12, "{want}");
    // OK is on: the bodies are in.
    assert!(marked(&h.ctx, ("dialog", "ok")).is_some());
    assert!(crate::tool_dialog::ready(app.dialog.as_ref().unwrap()));
    // The button shows pressed.
    assert!(crate::ui_design::app_active(
        &app,
        crate::ui_design::AppAction::ExportMesh
    ));
    // The format, units and refinement are chosen from lists.
    let options = |k: &str| -> Vec<&'static str> {
        choices(k)
            .unwrap()
            .iter()
            .map(|(_, label)| *label)
            .collect()
    };
    assert_eq!(
        options("format"),
        ["STL (binary)", "STL (ASCII)", "OBJ", "3MF"]
    );
    assert_eq!(options("units"), ["Millimeters", "Centimeters", "Inches"]);
    assert_eq!(options("refinement"), ["Low", "Medium", "High", "Custom"]);
}

#[test]
fn the_selected_bodies_are_the_default_not_all_of_them() {
    let (mut h, mut app, bx, cyl) = scene();
    app.session.selection.bodies = vec![cyl];
    press_the_button(&mut h, &mut app);
    assert_eq!(held(&app), vec![cyl]);
    let want = counted(&mut app, json!({"bodies": [cyl], "refinement": "medium"}));
    assert_eq!(shown(&mut h, &mut app), Some(want));
    app.escape();
    // A selected face stands for its body, as in every tool dialog.
    let top = {
        let body = app.session.document.body(bx).unwrap();
        let (_, f) = body
            .faces
            .iter()
            .find(|(_, f)| f.surface.distance(cad_math::DVec3::new(5.0, 10.0, 30.0)) < 1e-9)
            .unwrap();
        cad_api::FaceRef {
            body: bx,
            name: f.name,
        }
    };
    app.session.selection.clear();
    app.session.selection.faces = vec![top];
    start(&mut app);
    assert_eq!(held(&app), vec![bx]);
    // A hidden body is not one of "every visible body".
    app.escape();
    app.session.selection.clear();
    app.run(
        "body.visibility",
        json!({"body": body_id(cyl), "visible": false}),
    )
    .unwrap();
    start(&mut app);
    assert_eq!(held(&app), vec![bx]);
}

fn body_id(b: cad_doc::BodyId) -> String {
    cad_api::body_id_to_string(b)
}

#[test]
fn the_triangle_count_follows_the_refinement_and_the_bodies() {
    let (mut h, mut app, bx, _) = scene();
    press_the_button(&mut h, &mut app);
    let medium = shown(&mut h, &mut app).unwrap();
    set(&mut app, "refinement", "low");
    let low = shown(&mut h, &mut app).unwrap();
    set(&mut app, "refinement", "high");
    let high = shown(&mut h, &mut app).unwrap();
    assert!(low < medium && medium < high, "{low} {medium} {high}");
    assert_eq!(high, counted(&mut app, json!({"refinement": "high"})));
    // Custom shows its numbers, starting from the preset set last.
    set(&mut app, "refinement", "custom");
    assert_eq!(shown(&mut h, &mut app), Some(high));
    assert_eq!(value(pending(&app), "chord"), "0.005");
    assert_eq!(value(pending(&app), "angle"), "8");
    for label in ["Surface Deviation (mm)", "Normal Deviation (°)"] {
        assert!(painted(&mut h, &mut app, label), "{label} shown");
    }
    for key in ["chord", "angle"] {
        assert!(marked(&h.ctx, ("field", key)).is_some(), "{key} box");
    }
    set(&mut app, "chord", "1");
    set(&mut app, "angle", "45");
    let coarse = shown(&mut h, &mut app).unwrap();
    assert!(coarse < low, "{coarse} {low}");
    assert_eq!(coarse, counted(&mut app, json!({"chord": 1, "angle": 45})));
    // A number that is not one says so where the count was.
    set(&mut app, "chord", "fine");
    h.settle(&mut app, 2);
    let texts = h.app_texts_with(&mut app, Vec::new());
    assert!(
        texts
            .iter()
            .any(|t| t.text.contains("'fine' is not a number")),
        "{:?}",
        texts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
    assert!(shown(&mut h, &mut app).is_none());
    // Back on a preset the box is out of it again.
    set(&mut app, "chord", "1");
    set(&mut app, "refinement", "medium");
    assert_eq!(shown(&mut h, &mut app), Some(medium));
    assert!(!painted(&mut h, &mut app, "Surface Deviation (mm)"));
    // Fewer bodies, fewer triangles; none, no count and no OK.
    {
        let Some(Dialog::Pending(p)) = &mut app.dialog else {
            panic!()
        };
        p.inputs[0].held = vec![Item::Body(bx)];
    }
    assert_eq!(shown(&mut h, &mut app), Some(12));
    {
        let Some(Dialog::Pending(p)) = &mut app.dialog else {
            panic!()
        };
        p.inputs[0].held.clear();
    }
    assert_eq!(shown(&mut h, &mut app), None);
    assert!(!crate::tool_dialog::ready(app.dialog.as_ref().unwrap()));
    // The format and the units are not the triangles.
    {
        let Some(Dialog::Pending(p)) = &mut app.dialog else {
            panic!()
        };
        p.inputs[0].held = vec![Item::Body(bx)];
    }
    set(&mut app, "format", "3mf");
    set(&mut app, "units", "in");
    assert_eq!(shown(&mut h, &mut app), Some(12));
}

#[test]
fn ok_with_native_dialogs_off_says_so_in_the_status_bar_and_exports_nothing() {
    let (mut h, mut app, _, _) = scene();
    assert!(!app.allow_native_dialogs);
    press_the_button(&mut h, &mut app);
    let depth = app.session.document.undo_depth();
    let ok = marked(&h.ctx, ("dialog", "ok")).expect("OK").center();
    click(&mut h, &mut app, ok);
    assert!(
        app.status.contains("Export Mesh") && app.status.contains("file dialogs are off"),
        "{}",
        app.status
    );
    // The dialog stays, nothing changed.
    assert_eq!(
        pending(&app).error.as_deref(),
        Some("file dialogs are off in this session")
    );
    assert_eq!(app.session.document.undo_depth(), depth);
    assert!(
        app.session
            .log
            .iter()
            .any(|l| l.contains("Export Mesh: file dialogs are off")),
        "{:?}",
        app.session.log
    );
}

#[test]
fn ok_writes_the_file_the_save_dialog_gave_in_the_chosen_format_and_units() {
    let (mut h, mut app, bx, cyl) = scene();
    let dir = scratch("ok");
    press_the_button(&mut h, &mut app);
    set(&mut app, "format", "3mf");
    set(&mut app, "units", "in");
    set(&mut app, "refinement", "high");
    // The user types a name without the extension.
    TEST_PATH.with(|c| *c.borrow_mut() = Some(dir.join("parts")));
    press_ok(&mut h, &mut app);
    assert!(app.dialog.is_none(), "{}", app.status);
    let file = dir.join("parts.3mf");
    assert!(file.exists(), "{}", app.status);
    assert!(
        app.status.contains("Export Mesh")
            && app.status.contains("parts.3mf")
            && app.status.contains("3MF")
            && app.status.contains("in"),
        "{}",
        app.status
    );
    // Two mesh bodies back, in millimetres, as many triangles as shown.
    let back = cad_io::import_file(&file, cad_math::Tolerance::default()).unwrap();
    assert_eq!(back.meshes.len(), 2);
    assert!((back.meshes[0].mesh.volume() - 6000.0).abs() < 1e-3);
    let triangles: usize = back.meshes.iter().map(|m| m.mesh.triangle_count()).sum();
    assert_eq!(triangles, counted(&mut app, json!({"refinement": "high"})));
    // The design is untouched by an export.
    assert!(app.session.document.body(bx).is_some() && app.session.document.body(cyl).is_some());
    // Custom deviations reach the command: a coarse cut is smaller.
    press_the_button(&mut h, &mut app);
    set(&mut app, "format", "stl_ascii");
    set(&mut app, "refinement", "custom");
    set(&mut app, "chord", "1");
    set(&mut app, "angle", "45");
    TEST_PATH.with(|c| *c.borrow_mut() = Some(dir.join("coarse.stl")));
    press_ok(&mut h, &mut app);
    let text = std::fs::read_to_string(dir.join("coarse.stl")).unwrap();
    assert!(text.starts_with("solid coarse"));
    let facets = text.matches("facet normal").count();
    assert_eq!(facets, counted(&mut app, json!({"chord": 1, "angle": 45})));
    assert!(facets < triangles);
    // A name with another extension gets the format's.
    press_the_button(&mut h, &mut app);
    TEST_PATH.with(|c| *c.borrow_mut() = Some(dir.join("odd.dat")));
    press_ok(&mut h, &mut app);
    assert!(dir.join("odd.dat.stl").exists(), "{}", app.status);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancel_and_escape_leave_nothing_and_the_selection_comes_back() {
    let (mut h, mut app, _, cyl) = scene();
    app.session.selection.bodies = vec![cyl];
    press_the_button(&mut h, &mut app);
    let depth = app.session.document.undo_depth();
    let cancel = marked(&h.ctx, ("dialog", "cancel")).unwrap().center();
    click(&mut h, &mut app, cancel);
    assert!(app.dialog.is_none());
    assert_eq!(app.session.selection.bodies, vec![cyl]);
    assert_eq!(app.session.document.undo_depth(), depth);
    start(&mut app);
    app.escape();
    assert!(app.dialog.is_none());
    assert_eq!(app.session.selection.bodies, vec![cyl]);
}

#[test]
fn clicking_a_body_in_the_dialog_takes_it_out_and_clear_all_empties_the_field() {
    let (mut h, mut app, bx, cyl) = scene();
    press_the_button(&mut h, &mut app);
    crate::tool_dialog::give_body(&mut app, cyl);
    assert_eq!(held(&app), vec![bx], "a held body leaves on a second pick");
    let clear = marked(&h.ctx, ("dialog", "clear_all")).expect("Clear All");
    click(&mut h, &mut app, clear.center());
    assert!(held(&app).is_empty());
    assert_eq!(shown(&mut h, &mut app), None);
}

#[test]
fn file_export_and_the_command_palette_keep_the_generic_export() {
    let (mut h, mut app, _, _) = scene();
    // File > Export is the file chooser, not the mesh dialog.
    crate::dialogs::run_named(&mut app, "io.export");
    assert!(app.dialog.is_none());
    assert!(
        app.status.contains("file dialogs are off"),
        "{}",
        app.status
    );
    // The search lists Export Mesh as its own entry.
    app.palette.open_at(&app.session);
    app.palette.query = "export mesh".into();
    let titles = crate::dialogs::palette_titles(&app);
    assert_eq!(
        titles.first().map(String::as_str),
        Some("Export Mesh"),
        "{titles:?}"
    );
    assert!(titles.iter().any(|t| t == "Export"), "{titles:?}");
    app.palette.open = false;
    // Running the entry opens the dialog.
    crate::dialogs::run_extra(&mut app, &h.ctx, "export_mesh");
    h.settle(&mut app, 2);
    assert_eq!(pending(&app).title, "Export Mesh");
}

#[test]
fn an_empty_design_opens_the_dialog_with_ok_off() {
    let (mut h, mut app) = new_app(1.0);
    press_the_button(&mut h, &mut app);
    assert!(held(&app).is_empty());
    assert!(!crate::tool_dialog::ready(app.dialog.as_ref().unwrap()));
    assert_eq!(shown(&mut h, &mut app), None);
    app.escape();
    assert!(app.dialog.is_none());
}

/// Pictures of the dialog when `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_export_mesh() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let (mut h, mut app, _, _) = scene();
    app.run("view.fit", json!({})).unwrap();
    press_the_button(&mut h, &mut app);
    h.settle(&mut app, 3);
    h.app_frame(&mut app)
        .save_png(&dir.join("export-mesh-dialog.png"), 1);
    set(&mut app, "refinement", "custom");
    h.settle(&mut app, 3);
    h.app_frame(&mut app)
        .save_png(&dir.join("export-mesh-custom.png"), 1);
}
