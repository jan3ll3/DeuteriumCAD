//! Audit of SOLID > MODIFY (and CREATE's patterns and mirror) in the real
//! application, headless (`docs/audits/audit-solid-modify.md`): on a
//! bracket with the right selection, each entry opens its dialog (after
//! the plane picked in its plane field where it asks for one), the dialog
//! shows the feature and its fields, a value typed into a field changes
//! the feature, OK keeps it as one undo step, Cancel leaves nothing, and
//! the windows and the tools that run on OK do what they say. The keyboard
//! shortcuts of the area start the same tools.

use crate::app::{CadApp, PlanePick};
use crate::dialogs::{Dialog, FieldKind};
use crate::headless::{Headless, PaintedText, new_app, pointer_button, pointer_move};
use crate::ui::{ToolEntry, run_action};
use crate::ui_design as d;
use cad_api::{EdgeRef, FaceRef};
use cad_brep::Body;
use cad_doc::{BodyId, FeatureStatus, PlaneRef};
use cad_geom::{Curve3, Surface};
use cad_math::DVec3;
use serde_json::json;

fn click(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

fn texts(h: &mut Headless, app: &mut CadApp) -> Vec<PaintedText> {
    h.app_texts_with(app, Vec::new())
}

fn find_text(t: &[PaintedText], s: &str) -> Option<egui::Rect> {
    t.iter().find(|t| t.text == s).map(|t| t.rect)
}

fn key(h: &mut Headless, app: &mut CadApp, k: egui::Key, modifiers: egui::Modifiers) {
    let ev = |pressed| egui::Event::Key {
        key: k,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    h.app_frame_with(app, vec![ev(true)]);
    h.app_frame_with(app, vec![ev(false)]);
    h.settle(app, 2);
}

struct Scene {
    h: Headless,
    app: CadApp,
    /// The bracket.
    b: BodyId,
    /// A 10 mm block beside it.
    k: BodyId,
}

fn created(r: &serde_json::Value) -> BodyId {
    cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap()
}

/// The bracket of the command audit (an 80 × 50 × 10 plate, bosses r 8 to
/// z 25 at x 20 and 60, a hole r 4 in the first) and a block at x 100.
fn scene() -> Scene {
    let (mut h, mut app) = new_app(1.0);
    app.run("parameter.set", json!({"name": "t", "expression": "10 mm"}))
        .unwrap();
    let b = created(
        &app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": ["80", "50", "t"]}),
        )
        .unwrap(),
    );
    let c1 = created(
        &app.run(
            "model.cylinder",
            json!({"base": [20, 25, 0], "radius": 8, "height": 25}),
        )
        .unwrap(),
    );
    let c2 = created(
        &app.run(
            "model.cylinder",
            json!({"base": [60, 25, 0], "radius": 8, "height": 25}),
        )
        .unwrap(),
    );
    let s = cad_api::body_id_to_string;
    app.run(
        "model.combine",
        json!({"target": s(b), "tools": [s(c1), s(c2)], "operation": "join"}),
    )
    .unwrap();
    let hole = created(
        &app.run(
            "model.cylinder",
            json!({"base": [20, 25, -5], "radius": 4, "height": 40}),
        )
        .unwrap(),
    );
    app.run(
        "model.combine",
        json!({"target": s(b), "tools": [s(hole)], "operation": "cut"}),
    )
    .unwrap();
    let k = created(
        &app.run(
            "model.box",
            json!({"corner": [100, 0, 0], "size": [10, 10, 10]}),
        )
        .unwrap(),
    );
    app.session.selection.clear();
    h.settle(&mut app, 3);
    Scene { h, app, b, k }
}

fn body(s: &Scene, id: BodyId) -> Body {
    (**s.app.session.document.body(id).unwrap()).clone()
}

/// The planar face of `id` on z = `z` facing `nz`.
fn face_z(s: &Scene, id: BodyId, z: f64, nz: f64) -> FaceRef {
    let b = body(s, id);
    let (_, f) = b
        .faces
        .iter()
        .find(|(_, f)| match &f.surface {
            Surface::Plane(p) => {
                let n = if f.same_sense { p.frame.z } else { -p.frame.z };
                (n.z - nz).abs() < 1e-9 && (p.frame.origin.z - z).abs() < 1e-9
            }
            _ => false,
        })
        .unwrap();
    FaceRef {
        body: id,
        name: f.name,
    }
}

fn side_face(s: &Scene, id: BodyId, n: DVec3) -> FaceRef {
    let b = body(s, id);
    let (_, f) = b
        .faces
        .iter()
        .find(|(_, f)| match &f.surface {
            Surface::Plane(p) => {
                let fn_ = if f.same_sense { p.frame.z } else { -p.frame.z };
                fn_.dot(n) > 0.999
            }
            _ => false,
        })
        .unwrap();
    FaceRef {
        body: id,
        name: f.name,
    }
}

/// The plate's vertical corner edge at (0, 0).
fn corner_edge(s: &Scene) -> EdgeRef {
    let b = body(s, s.b);
    let p = DVec3::new(0.0, 0.0, 5.0);
    let (_, e) = b
        .edges
        .iter()
        .find(|(_, e)| {
            matches!(e.curve, Curve3::Line(_)) && e.curve.eval(e.interval.mid()).distance(p) < 1e-6
        })
        .unwrap();
    EdgeRef {
        body: s.b,
        name: e.name,
    }
}

/// The plane field a tool's dialog waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaneField {
    /// Mirror's Mirror Plane.
    Mirror,
    /// Split Face's Splitting Tool.
    SplitFace,
    /// Split Body's Splitting Tool.
    SplitBody,
}

/// What an entry should do.
#[derive(Clone, Copy)]
enum Expect {
    /// A feature dialog for a new feature named like this.
    Dialog(&'static str),
    /// The dialog waits for a plane in its plane field first, then the
    /// feature's dialog.
    Pick(PlaneField, &'static str),
    /// A window opens.
    Window(fn(&CadApp) -> bool),
    /// Its dialog holds the selection and OK changes the model (one undo
    /// step).
    Direct,
}

fn select(s: &mut Scene, what: &str) {
    let sel = &mut s.app.session.selection;
    sel.clear();
    match what {
        "body" => s.app.session.selection.bodies = vec![s.b],
        "bodies" => s.app.session.selection.bodies = vec![s.b, s.k],
        "block" => s.app.session.selection.bodies = vec![s.k],
        "top" => {
            let f = face_z(s, s.b, 10.0, 1.0);
            s.app.session.selection.faces = vec![f];
        }
        "sides" => {
            let f = [DVec3::X, -DVec3::X, DVec3::Y, -DVec3::Y]
                .map(|n| side_face(s, s.k, n))
                .to_vec();
            s.app.session.selection.faces = f;
        }
        "edge" => {
            let e = corner_edge(s);
            s.app.session.selection.edges = vec![e];
        }
        "replace" => {
            // The plate's top, then the block's top as the target.
            let a = face_z(s, s.b, 10.0, 1.0);
            let t = face_z(s, s.k, 10.0, 1.0);
            s.app.session.selection.faces = vec![a, t];
        }
        "align" => {
            let a = face_z(s, s.k, 0.0, -1.0);
            let t = face_z(s, s.b, 10.0, 1.0);
            s.app.session.selection.faces = vec![a, t];
        }
        "blocktop" => {
            let f = face_z(s, s.k, 10.0, 1.0);
            s.app.session.selection.faces = vec![f];
        }
        _ => {}
    }
}

fn cases() -> Vec<(&'static ToolEntry, &'static str, Expect)> {
    use Expect::*;
    let windows_material: fn(&CadApp) -> bool =
        |a| a.material_window.as_ref().is_some_and(|w| !w.appearance);
    let windows_appearance: fn(&CadApp) -> bool =
        |a| a.material_window.as_ref().is_some_and(|w| w.appearance);
    let windows_config: fn(&CadApp) -> bool = |a| a.config_window.is_some();
    let windows_params: fn(&CadApp) -> bool =
        |a| matches!(a.dialog, Some(crate::dialogs::Dialog::Parameters { .. }));
    vec![
        (&d::PRESS_PULL, "top", Dialog("OffsetFace")),
        (&d::PRESS_PULL, "edge", Dialog("Fillet")),
        (&d::FILLET, "edge", Dialog("Fillet")),
        (&d::CHAMFER, "edge", Dialog("Chamfer")),
        (&d::SHELL, "blocktop", Dialog("Shell")),
        (&d::DRAFT, "sides", Dialog("Draft")),
        (&d::SCALE, "body", Dialog("Scale")),
        (&d::COMBINE, "bodies", Dialog("Combine")),
        (&d::OFFSET_FACE, "top", Dialog("OffsetFace")),
        (&d::REPLACE_FACE, "replace", Dialog("ReplaceFace")),
        (
            &d::SPLIT_FACE,
            "top",
            Pick(PlaneField::SplitFace, "SplitFace"),
        ),
        (
            &d::SPLIT_BODY,
            "body",
            Pick(PlaneField::SplitBody, "SplitBody"),
        ),
        (&d::DEFORM[0], "block", Dialog("Bend")),
        (&d::DEFORM[1], "block", Dialog("Twist")),
        (&d::DEFORM[2], "block", Dialog("Taper")),
        (&d::DEFORM[3], "block", Dialog("Shear")),
        (&d::DEFORM[4], "block", Dialog("Lattice")),
        (&d::MOVE_COPY, "block", Dialog("Move")),
        (&d::ALIGN, "align", Dialog("Align")),
        (&d::DELETE, "block", Direct),
        (&d::REMOVE, "block", Direct),
        (&d::MATERIAL, "body", Window(windows_material)),
        (&d::APPEARANCE, "body", Window(windows_appearance)),
        (&d::MANAGE_MATERIALS, "", Window(windows_material)),
        (&d::PARAMETERS, "", Window(windows_params)),
        (&d::CONFIGURATIONS, "", Window(windows_config)),
        (&d::RECT_PATTERN, "block", Dialog("RectangularPattern")),
        (&d::CIRC_PATTERN, "block", Dialog("CircularPattern")),
        (&d::PATTERN[3], "block", Dialog("VariablePattern")),
        (&d::MIRROR, "block", Pick(PlaneField::Mirror, "Mirror")),
    ]
}

/// A value to type into a dialog field that changes the feature.
fn typed(f: &crate::dialogs::Field) -> Option<String> {
    match f.kind {
        FieldKind::Expr => {
            let v = f.value.trim();
            Some(match v.parse::<f64>() {
                Ok(0.0) => "3".into(),
                Ok(n) if n.fract() == 0.0 && n.abs() < 20.0 => format!("{}", n + 1.0),
                Ok(n) => format!("{}", n * 0.8),
                Err(_) => format!("({v}) * 0.8"),
            })
        }
        _ => None,
    }
}

/// The timeline as data (names, suppression and definitions): what one
/// undo must restore.
fn timeline(app: &CadApp) -> serde_json::Value {
    serde_json::Value::Array(
        app.session
            .document
            .features()
            .iter()
            .map(|f| {
                json!({
                    "name": f.name,
                    "suppressed": f.suppressed,
                    "kind": serde_json::to_value(&f.kind).unwrap(),
                })
            })
            .collect(),
    )
}

fn feature_kind(app: &CadApp, id: cad_doc::FeatureId) -> serde_json::Value {
    serde_json::to_value(&app.session.document.feature(id).unwrap().kind).unwrap()
}

/// Runs one entry to its dialog; returns the dialog's feature.
fn open(
    s: &mut Scene,
    entry: &'static ToolEntry,
    what: &str,
    expect: Expect,
) -> Result<(), String> {
    select(s, what);
    run_action(&mut s.app, entry.action);
    s.h.settle(&mut s.app, 2);
    if let Expect::Pick(pick, _) = expect {
        let waits = matches!(
            &s.app.dialog,
            Some(Dialog::Pending(p)) if p.active.is_some_and(|i| p.inputs[i].input.key != "bodies"
                && p.inputs[i].input.key != "faces" && p.inputs[i].input.key != "body")
        );
        if !waits {
            return Err(format!(
                "the dialog does not wait for the plane: {}",
                s.app.status
            ));
        }
        // The status bar says what to pick.
        if !s.app.status.to_lowercase().contains("plane") {
            return Err(format!(
                "the status does not ask for the plane: {}",
                s.app.status
            ));
        }
        let plane = if pick == PlaneField::Mirror {
            PlaneRef::ZX
        } else {
            PlaneRef::YZ
        };
        // Split at x = 0 misses the plate: the plane through its middle.
        let plane = if pick == PlaneField::Mirror {
            plane
        } else {
            let r = s
                .app
                .run("model.plane_offset", json!({"base": "YZ", "distance": 40}))
                .unwrap();
            let id = cad_doc::FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
            PlaneRef::Plane(id)
        };
        crate::tool_dialog::give(&mut s.app, vec![crate::tool_dialog::Item::Plane(plane)])?;
        s.h.settle(&mut s.app, 2);
    }
    Ok(())
}

#[test]
fn modify_entries_open_their_dialog_ok_keeps_one_undo_step_and_cancel_leaves_nothing() {
    let mut problems: Vec<String> = Vec::new();
    for (entry, what, expect) in cases() {
        let label = format!("{} [{what}]", entry.name);
        // ---- OK path ----
        let mut s = scene();
        let n0 = s.app.session.document.features().len();
        let before_def = timeline(&s.app);
        let d0 = s.app.session.document.undo_depth();
        if let Err(e) = open(&mut s, entry, what, expect) {
            problems.push(format!("{label}: {e}"));
            continue;
        }
        match expect {
            Expect::Window(open) => {
                if !open(&s.app) {
                    problems.push(format!(
                        "{label}: the window did not open ({})",
                        s.app.status
                    ));
                }
                if s.app.session.document.features().len() != n0 {
                    problems.push(format!("{label}: opening the window changed the timeline"));
                }
                continue;
            }
            Expect::Direct => {
                // Its dialog holds the block; OK runs it.
                let t = texts(&mut s.h, &mut s.app);
                match find_text(&t, "OK") {
                    Some(r) => click(&mut s.h, &mut s.app, r.center()),
                    None => {
                        problems.push(format!("{label}: no OK ({})", s.app.status));
                        continue;
                    }
                }
                if s.app.dialog.is_some() {
                    problems.push(format!("{label}: OK did not close the dialog"));
                }
                let n = s.app.session.document.features().len();
                if n != n0 + 1 || s.app.session.document.body(s.k).is_some() {
                    problems.push(format!(
                        "{label}: the block is still there ({})",
                        s.app.status
                    ));
                    continue;
                }
                s.app.run("document.undo", json!({})).unwrap();
                if s.app.session.document.body(s.k).is_none() {
                    problems.push(format!("{label}: one undo did not bring the block back"));
                }
                continue;
            }
            _ => {}
        }
        let want = match expect {
            Expect::Dialog(n) | Expect::Pick(_, n) => n,
            _ => unreachable!(),
        };
        let Some(Dialog::FeatureEdit {
            id,
            fields,
            created: true,
            ..
        }) = s.app.dialog.clone()
        else {
            problems.push(format!("{label}: no dialog ({})", s.app.status));
            continue;
        };
        let doc = &s.app.session.document;
        let feature = doc.feature(id).unwrap().clone();
        if !feature.name.starts_with(want) {
            problems.push(format!("{label}: the dialog edits {}", feature.name));
        }
        if doc.status(id) == FeatureStatus::Error {
            let m = doc
                .result(id)
                .map(|r| r.messages.join("; "))
                .unwrap_or_default();
            problems.push(format!("{label}: {} failed: {m}", feature.name));
            continue;
        }
        if let Some((b, _)) = doc
            .bodies()
            .iter()
            .find(|(_, b)| !b.is_mesh() && !cad_brep::validate::validate(b).is_empty())
        {
            problems.push(format!(
                "{label}: body {} invalid",
                cad_api::body_id_to_string(*b)
            ));
        }
        let t = texts(&mut s.h, &mut s.app);
        let title = format!("{} · {}", feature.kind_label(), feature.name);
        for want in [title.as_str(), "OK", "Cancel"] {
            if find_text(&t, want).is_none() {
                problems.push(format!("{label}: '{want}' not in the dialog"));
            }
        }
        // Type a new value into the first expression field.
        let typed_field = fields.iter().find_map(|f| typed(f).map(|v| (f.label, v)));
        if let Some((field, value)) = &typed_field {
            let before = feature_kind(&s.app, id);
            match find_text(&t, field) {
                None => problems.push(format!("{label}: field '{field}' not painted")),
                Some(r) => {
                    click(
                        &mut s.h,
                        &mut s.app,
                        egui::pos2(r.right() + 100.0, r.center().y),
                    );
                    key(&mut s.h, &mut s.app, egui::Key::A, egui::Modifiers::COMMAND);
                    s.h.app_frame_with(&mut s.app, vec![egui::Event::Text(value.clone())]);
                    // Enter applies the field (it loses focus).
                    key(
                        &mut s.h,
                        &mut s.app,
                        egui::Key::Enter,
                        egui::Modifiers::NONE,
                    );
                    if feature_kind(&s.app, id) == before {
                        problems.push(format!(
                            "{label}: typing {value} into '{field}' changed nothing"
                        ));
                    }
                }
            }
        }
        // OK.
        let t = texts(&mut s.h, &mut s.app);
        match find_text(&t, "OK") {
            Some(r) => click(&mut s.h, &mut s.app, r.center()),
            None => {
                problems.push(format!("{label}: no OK after typing"));
                continue;
            }
        }
        if s.app.dialog.is_some() {
            problems.push(format!("{label}: OK did not close the dialog"));
            continue;
        }
        let doc = &s.app.session.document;
        if doc.feature(id).is_none() {
            problems.push(format!("{label}: OK lost the feature"));
            continue;
        }
        if doc.status(id) == FeatureStatus::Error {
            problems.push(format!("{label}: the edited feature fails"));
        }
        // One undo takes the whole command back (creation and edits).
        s.app.run("document.undo", json!({})).unwrap();
        let mut after_undo = timeline(&s.app);
        let mut want_def = before_def.clone();
        // Plane picks add their construction plane first (not part of the
        // entry).
        if matches!(expect, Expect::Pick(p, _) if p != PlaneField::Mirror) {
            after_undo = serde_json::Value::Null;
            want_def = serde_json::Value::Null;
            let n = s.app.session.document.features().len();
            if n != n0 + 1 {
                problems.push(format!(
                    "{label}: one undo after OK leaves {} features of the command",
                    n as i64 - n0 as i64 - 1
                ));
            }
        }
        if after_undo != want_def {
            let n = s.app.session.document.features().len();
            problems.push(format!(
                "{label}: one undo after OK does not restore the design ({} features, {} before; undo depth {} → {})",
                n,
                n0,
                d0,
                s.app.session.document.undo_depth()
            ));
        }
        // ---- Cancel path ----
        let mut s = scene();
        let n0 = s.app.session.document.features().len();
        if open(&mut s, entry, what, expect).is_err() {
            continue;
        }
        let n_pick = s.app.session.document.features().len();
        let extra = usize::from(matches!(expect, Expect::Pick(p, _) if p != PlaneField::Mirror));
        let t = texts(&mut s.h, &mut s.app);
        match find_text(&t, "Cancel") {
            Some(r) => click(&mut s.h, &mut s.app, r.center()),
            None => {
                problems.push(format!("{label}: no Cancel"));
                continue;
            }
        }
        let n = s.app.session.document.features().len();
        if s.app.dialog.is_some() || n != n0 + extra {
            problems.push(format!(
                "{label}: Cancel left {} features ({} before, {} with the dialog)",
                n, n0, n_pick
            ));
        }
        if s.app.status != "Cancelled" {
            problems.push(format!("{label}: status after Cancel: {}", s.app.status));
        }
    }
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// Without the selection they need, the entries say what to select and
/// change nothing.
#[test]
fn modify_entries_without_a_selection_say_what_to_select() {
    let mut problems = Vec::new();
    let mut all = cases();
    // Silhouette Split has no case on the bracket (no sphere or lying
    // cylinder), but without a selection it too says what to select.
    all.push((&d::SILHOUETTE_SPLIT, "", Expect::Dialog("SilhouetteSplit")));
    for (entry, _, expect) in all {
        if matches!(expect, Expect::Window(_)) {
            continue;
        }
        let mut s = scene();
        s.app.session.selection.clear();
        let n0 = s.app.session.document.features().len();
        run_action(&mut s.app, entry.action);
        s.h.settle(&mut s.app, 2);
        let n = s.app.session.document.features().len();
        if n != n0 {
            problems.push(format!("{}: added {} features", entry.name, n - n0));
        }
        let said = s.app.status.to_lowercase();
        // Press Pull with nothing selected starts Extrude, which
        // asks for a profile.
        if !(said.contains("select") || said.contains("sketch") || said.contains("profile")) {
            problems.push(format!("{}: status '{}'", entry.name, s.app.status));
        }
        if matches!(s.app.dialog, Some(Dialog::FeatureEdit { .. })) {
            problems.push(format!("{}: opened a dialog", entry.name));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Q (Press Pull), M (Move/Copy), Delete and Ctrl+B (Compute All) in model
/// mode; Enter is OK in a feature dialog.
#[test]
fn modify_shortcuts_start_their_tools() {
    let mut s = scene();
    select(&mut s, "top");
    key(&mut s.h, &mut s.app, egui::Key::Q, egui::Modifiers::NONE);
    let Some(Dialog::FeatureEdit { id, .. }) = s.app.dialog.clone() else {
        panic!("Q with a face selected: no dialog ({})", s.app.status);
    };
    assert!(
        s.app
            .session
            .document
            .feature(id)
            .unwrap()
            .name
            .starts_with("OffsetFace")
    );
    // Enter with no field focused is OK.
    key(
        &mut s.h,
        &mut s.app,
        egui::Key::Enter,
        egui::Modifiers::NONE,
    );
    assert!(s.app.dialog.is_none(), "Enter closes the dialog with OK");
    assert!(
        s.app.session.document.feature(id).is_some(),
        "and keeps the feature"
    );
    // M with a body selected: Move/Copy.
    select(&mut s, "block");
    key(&mut s.h, &mut s.app, egui::Key::M, egui::Modifiers::NONE);
    let Some(Dialog::FeatureEdit { id, .. }) = s.app.dialog.clone() else {
        panic!("M: no dialog ({})", s.app.status);
    };
    assert!(
        s.app
            .session
            .document
            .feature(id)
            .unwrap()
            .name
            .starts_with("Move")
    );
    // Esc cancels it.
    key(
        &mut s.h,
        &mut s.app,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    assert!(s.app.dialog.is_none());
    assert!(
        s.app.session.document.feature(id).is_none(),
        "Esc removes the Move"
    );
    // Delete with two bodies selected: both go, one undo brings both back.
    select(&mut s, "bodies");
    let d0 = s.app.session.document.undo_depth();
    key(
        &mut s.h,
        &mut s.app,
        egui::Key::Delete,
        egui::Modifiers::NONE,
    );
    assert!(
        s.app.session.document.bodies().is_empty(),
        "{}",
        s.app.status
    );
    assert_eq!(s.app.session.document.undo_depth(), d0 + 1, "one undo step");
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(s.app.session.document.bodies().len(), 2);
    // Ctrl+B: Compute All, every feature of the timeline again (an
    // incremental regeneration would recompute none).
    let n = s.app.session.document.features().len();
    let d0 = s.app.session.document.undo_depth();
    key(&mut s.h, &mut s.app, egui::Key::B, egui::Modifiers::COMMAND);
    assert!(
        s.app
            .status
            .starts_with(&format!("Compute All: {n} features recomputed")),
        "{} ({n} features)",
        s.app.status
    );
    assert_eq!(s.app.session.document.undo_depth(), d0, "not an undo step");
    // F (the Fillet key) with an edge selected: Fillet; F6 fits. (The
    // plate is thicker since the Offset Face above: an edge of the block.)
    let kb = body(&s, s.k);
    let (_, e) = kb
        .edges
        .iter()
        .find(|(_, e)| {
            matches!(e.curve, Curve3::Line(_))
                && e.curve
                    .eval(e.interval.mid())
                    .distance(DVec3::new(100.0, 0.0, 5.0))
                    < 1e-6
        })
        .expect("the block's corner edge");
    s.app.session.selection.clear();
    s.app.session.selection.edges = vec![EdgeRef {
        body: s.k,
        name: e.name,
    }];
    key(&mut s.h, &mut s.app, egui::Key::F, egui::Modifiers::NONE);
    let Some(Dialog::FeatureEdit { id, .. }) = s.app.dialog.clone() else {
        panic!("F: no dialog ({})", s.app.status);
    };
    let name = s.app.session.document.feature(id).unwrap().name.clone();
    assert!(name.starts_with("Fillet"), "F started {name}");
    key(
        &mut s.h,
        &mut s.app,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    let n = s.app.session.document.features().len();
    key(&mut s.h, &mut s.app, egui::Key::F6, egui::Modifiers::NONE);
    assert!(s.app.dialog.is_none());
    assert_eq!(s.app.session.document.features().len(), n, "F6 only fits");
    assert_eq!(s.app.keymap.label("view.fit"), "F6");
}

/// Types `text` into the feature dialog's field `field` (click it, select
/// all, type, Enter applies it).
fn type_into(s: &mut Scene, field: &'static str, text: &str) {
    // A new window's first frame only measures it: settle past it.
    s.h.settle(&mut s.app, 3);
    let r = crate::ui::marked(&s.h.ctx, ("field", field))
        .unwrap_or_else(|| panic!("no field '{field}' in the dialog"));
    click(&mut s.h, &mut s.app, r.center());
    key(&mut s.h, &mut s.app, egui::Key::A, egui::Modifiers::COMMAND);
    s.h.app_frame_with(&mut s.app, vec![egui::Event::Text(text.into())]);
    key(
        &mut s.h,
        &mut s.app,
        egui::Key::Enter,
        egui::Modifiers::NONE,
    );
}

/// Clicks the widget marked `mark`.
fn click_mark(s: &mut Scene, mark: impl std::hash::Hash + std::fmt::Debug + Clone) {
    // A new window or popup's first frame only measures it.
    s.h.settle(&mut s.app, 3);
    let r = crate::ui::marked(&s.h.ctx, mark.clone())
        .unwrap_or_else(|| panic!("{mark:?} is not on screen"));
    click(&mut s.h, &mut s.app, r.center());
}

/// The open feature dialog's feature.
fn dialog_feature(s: &Scene) -> cad_doc::FeatureId {
    match &s.app.dialog {
        Some(Dialog::FeatureEdit { id, .. }) => *id,
        _ => panic!("no feature dialog ({})", s.app.status),
    }
}

/// OK closes the dialog, and one undo takes the whole command back.
fn ok_is_one_undo(s: &mut Scene, before: &serde_json::Value, what: &str) {
    s.h.settle(&mut s.app, 3);
    let t = texts(&mut s.h, &mut s.app);
    let ok = find_text(&t, "OK").unwrap_or_else(|| panic!("{what}: no OK"));
    click(&mut s.h, &mut s.app, ok.center());
    assert!(s.app.dialog.is_none(), "{what}: OK closes the dialog");
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(&timeline(&s.app), before, "{what}: one undo");
}

fn extents(s: &Scene, id: BodyId) -> cad_math::Aabb3 {
    let m = cad_brep::tessellate(&body(s, id), &cad_geom::TessTol::fine());
    let mut bb = cad_math::Aabb3::EMPTY;
    for f in &m.faces {
        for p in &f.positions {
            bb.add_point(*p);
        }
    }
    bb
}

/// The Move dialog edits the rotation axis and its point, the
/// Rectangular Pattern dialog its direction and the Circular Pattern
/// dialog its axis and axis point (fields these dialogs have), each
/// changing the model; OK is one undo step.
#[test]
fn move_and_pattern_dialogs_edit_their_axes_and_directions() {
    use cad_doc::{FeatureKind, TransformFeature as T};
    // Move: a quarter turn about X through the origin: the block at
    // x 100..110, y 0..10, z 0..10 goes to y −10..0.
    let mut s = scene();
    let before = timeline(&s.app);
    select(&mut s, "block");
    run_action(&mut s.app, d::MOVE_COPY.action);
    let id = dialog_feature(&s);
    type_into(&mut s, "angle", "90 deg");
    type_into(&mut s, "axis", "1, 0, 0");
    type_into(&mut s, "axis_origin", "0, 0, 0");
    let Some(FeatureKind::Transform(T::Move {
        axis, axis_origin, ..
    })) = s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not a Move");
    };
    assert!((axis - DVec3::X).length() < 1e-12, "{axis:?}");
    assert!(axis_origin.length() < 1e-12, "{axis_origin:?}");
    let bb = extents(&s, s.k);
    assert!(
        (bb.min.y + 10.0).abs() < 1e-6 && bb.max.y.abs() < 1e-6,
        "{bb:?}"
    );
    ok_is_one_undo(&mut s, &before, "Move");
    // Rectangular Pattern along Y.
    let mut s = scene();
    let before = timeline(&s.app);
    select(&mut s, "block");
    run_action(&mut s.app, d::RECT_PATTERN.action);
    let id = dialog_feature(&s);
    type_into(&mut s, "direction", "0, 1, 0");
    let Some(FeatureKind::Transform(T::PatternLinear { direction, .. })) =
        s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not a pattern");
    };
    assert!((direction - DVec3::Y).length() < 1e-12, "{direction:?}");
    let copies = &s.app.session.document.result(id).unwrap().created;
    assert!(!copies.is_empty());
    for (_, c) in copies {
        let bb = c.bbox();
        assert!(
            (bb.min.x - 100.0).abs() < 1e-6 && bb.min.y > 9.0,
            "a copy along Y: {bb:?}"
        );
    }
    ok_is_one_undo(&mut s, &before, "Rectangular Pattern");
    // Circular Pattern about a horizontal axis through (105, 5, 50).
    let mut s = scene();
    let before = timeline(&s.app);
    select(&mut s, "block");
    run_action(&mut s.app, d::CIRC_PATTERN.action);
    let id = dialog_feature(&s);
    type_into(&mut s, "axis", "1, 0, 0");
    type_into(&mut s, "axis_origin", "105, 5, 50");
    let Some(FeatureKind::Transform(T::PatternCircular {
        axis, axis_origin, ..
    })) = s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not a circular pattern");
    };
    assert!((axis - DVec3::X).length() < 1e-12, "{axis:?}");
    assert!((axis_origin - DVec3::new(105.0, 5.0, 50.0)).length() < 1e-12);
    // The copies turn about the axis: one of them is above z 50.
    let copies = &s.app.session.document.result(id).unwrap().created;
    assert!(
        copies.iter().any(|(_, c)| c.bbox().min.z > 50.0),
        "a copy over the axis"
    );
    ok_is_one_undo(&mut s, &before, "Circular Pattern");
    // A malformed vector is refused and shown in the dialog.
    let mut s = scene();
    select(&mut s, "block");
    run_action(&mut s.app, d::MOVE_COPY.action);
    type_into(&mut s, "axis", "1, 0");
    let Some(Dialog::FeatureEdit { error, .. }) = &s.app.dialog else {
        panic!("the dialog closed");
    };
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.contains("three numbers")),
        "{error:?}"
    );
}

/// The Combine dialog has the Target Body and Tool Bodies: ticking a
/// tool adds it, unticking takes it out, and the target can be another
/// body; the tools list leaves the target out. OK is one undo step.
#[test]
fn the_combine_dialog_edits_its_target_and_tools() {
    use cad_doc::FeatureKind;
    let mut s = scene();
    let j = created(
        &s.app
            .run(
                "model.box",
                json!({"corner": [100, 20, 0], "size": [10, 10, 10]}),
            )
            .unwrap(),
    );
    s.app.session.selection.clear();
    let before = timeline(&s.app);
    select(&mut s, "bodies");
    run_action(&mut s.app, d::COMBINE.action);
    let id = dialog_feature(&s);
    let combine = |s: &Scene| match s.app.session.document.feature(id).map(|f| f.kind.clone()) {
        Some(FeatureKind::Boolean(b)) => {
            (b.target.0, b.tools.iter().map(|t| t.0).collect::<Vec<_>>())
        }
        _ => panic!("not a Combine"),
    };
    assert_eq!(combine(&s), (s.b, vec![s.k]));
    use crate::tool_dialog::Item;
    // The Tool Bodies field, then the third box: two tools (the command
    // runs again, its feature the same).
    click_mark(&mut s, ("selector", "tools"));
    crate::tool_dialog::give(&mut s.app, vec![Item::Body(j)]).unwrap();
    assert_eq!(dialog_feature(&s), id);
    assert_eq!(combine(&s), (s.b, vec![s.k, j]));
    // The block again: the third box alone.
    crate::tool_dialog::give(&mut s.app, vec![Item::Body(s.k)]).unwrap();
    assert_eq!(combine(&s), (s.b, vec![j]));
    // The block as the target (the bracket is left as it was).
    click_mark(&mut s, ("selector", "target"));
    crate::tool_dialog::give(&mut s.app, vec![Item::Body(s.k)]).unwrap();
    assert_eq!(combine(&s), (s.k, vec![j]));
    assert_eq!(s.app.session.document.status(id), FeatureStatus::Ok);
    assert!(s.app.session.document.body(s.b).is_some());
    let v = cad_brep::mass_props(&cad_brep::tessellate(
        &body(&s, s.k),
        &cad_geom::TessTol::default(),
    ))
    .volume;
    assert!((v - 2000.0).abs() < 1e-6, "block and box joined: {v}");
    // The fields show what they hold.
    s.h.settle(&mut s.app, 2);
    let t = texts(&mut s.h, &mut s.app);
    let block = s.app.session.body_name(s.k);
    assert!(
        find_text(&t, &block).is_some(),
        "the target field names the block"
    );
    ok_is_one_undo(&mut s, &before, "Combine");
}

/// Draft of two side walls that meet at a corner drafts both (neither is
/// taken as the pull direction); the Pull Direction field is always there,
/// its Select picks a plane or face in the viewport, Enter during that
/// pick does not OK the dialog, Esc ends the pick and leaves the dialog.
#[test]
fn draft_of_two_perpendicular_walls_and_its_pull_direction() {
    use cad_doc::{FaceEditKind, FeatureKind, GeomRef};
    let mut s = scene();
    let before = timeline(&s.app);
    let walls = vec![side_face(&s, s.k, DVec3::X), side_face(&s, s.k, DVec3::Y)];
    s.app.session.selection.clear();
    s.app.session.selection.faces = walls;
    run_action(&mut s.app, d::DRAFT.action);
    let id = dialog_feature(&s);
    let draft = |s: &Scene| match s.app.session.document.feature(id).map(|f| f.kind.clone()) {
        Some(FeatureKind::FaceEdit(fe)) => match fe.kind {
            FaceEditKind::Draft { neutral, .. } => (fe.faces.len(), neutral),
            _ => panic!("not a Draft"),
        },
        _ => panic!("not a face edit"),
    };
    let (n, neutral) = draft(&s);
    assert_eq!(n, 2, "both walls are drafted");
    assert_eq!(neutral, GeomRef::Plane(PlaneRef::XY), "pulled along Z");
    // Each wall leans 3° from the vertical.
    let tilted = |s: &Scene, along: DVec3| {
        body(s, s.k).faces.iter().any(|(_, f)| match &f.surface {
            Surface::Plane(p) => {
                let n = if f.same_sense { p.frame.z } else { -p.frame.z };
                (n.dot(along) - 3f64.to_radians().cos()).abs() < 1e-9
                    && (n.z.abs() - 3f64.to_radians().sin()).abs() < 1e-9
            }
            _ => false,
        })
    };
    assert!(
        tilted(&s, DVec3::X) && tilted(&s, DVec3::Y),
        "both walls drafted"
    );
    s.h.settle(&mut s.app, 3);
    let t = texts(&mut s.h, &mut s.app);
    assert!(
        find_text(&t, "Pull Direction").is_some(),
        "the field is shown"
    );
    // Select: pick the block's bottom face as the pull direction.
    click_mark(&mut s, ("pick", "neutral"));
    assert_eq!(s.app.plane_pick, Some(PlanePick::DraftPull));
    assert!(s.app.status.contains("pull direction"), "{}", s.app.status);
    key(
        &mut s.h,
        &mut s.app,
        egui::Key::Enter,
        egui::Modifiers::NONE,
    );
    assert!(s.app.dialog.is_some(), "Enter during the pick is not OK");
    let bottom = face_z(&s, s.k, 0.0, -1.0);
    s.app.finish_plane_pick(
        PlanePick::DraftPull,
        PlaneRef::Face {
            body: cad_doc::BodyRef(bottom.body),
            name: bottom.name,
            hint: None,
        },
    );
    s.h.settle(&mut s.app, 2);
    let (_, neutral) = draft(&s);
    assert!(matches!(neutral, GeomRef::Face { .. }), "{neutral:?}");
    assert_eq!(s.app.session.document.status(id), FeatureStatus::Ok);
    assert!(tilted(&s, DVec3::X) && tilted(&s, DVec3::Y));
    // Esc ends a pick and keeps the dialog.
    click_mark(&mut s, ("pick", "neutral"));
    key(
        &mut s.h,
        &mut s.app,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    assert!(s.app.plane_pick.is_none() && s.app.dialog.is_some());
    // An origin plane from the list again.
    click_mark(&mut s, ("field", "neutral"));
    click_mark(&mut s, ("option", "neutral", "XY"));
    assert_eq!(draft(&s).1, GeomRef::Plane(PlaneRef::XY));
    ok_is_one_undo(&mut s, &before, "Draft");
}

/// Enter does not OK an Extrude while its profiles are being picked.
#[test]
fn enter_while_picking_profiles_is_not_ok() {
    let (mut h, mut app) = new_app(1.0);
    let sk = app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"]
        .as_u64()
        .expect("the sketch id");
    app.run(
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 20]}),
    )
    .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    app.session.selection.clear();
    app.session.selection.features = vec![cad_doc::FeatureId(sk as u32)];
    h.settle(&mut app, 2);
    app.start_extrude();
    h.settle(&mut app, 2);
    let Some(Dialog::FeatureEdit {
        picking_profiles, ..
    }) = &mut app.dialog
    else {
        panic!("no Extrude dialog: {}", app.status);
    };
    *picking_profiles = true;
    let ev = |pressed| egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    // Its one profile is picked: Enter is OK (DLG-06), the Profiles field
    // taking the clicks or not.
    h.app_frame_with(&mut app, vec![ev(true)]);
    h.app_frame_with(&mut app, vec![ev(false)]);
    assert!(app.dialog.is_none(), "Enter with the profile picked is OK");
    // Its profile cleared: the extrude waits, and Enter is not OK.
    app.session.selection.clear();
    app.session.selection.features = vec![cad_doc::FeatureId(sk as u32)];
    app.start_extrude();
    h.settle(&mut app, 2);
    let Some(mut d) = app.dialog.take() else {
        panic!("no Extrude dialog");
    };
    crate::tool_dialog::clear_feature_row(&mut app, &mut d, crate::tool_dialog::RowRef::Profiles);
    app.dialog = Some(d);
    h.app_frame_with(&mut app, vec![ev(true)]);
    h.app_frame_with(&mut app, vec![ev(false)]);
    assert!(
        app.dialog.is_some(),
        "Enter while the extrude waits for a profile"
    );
}

/// Physical Material, Appearance and Configurations operated through their
/// windows: a material changes the mass, a paint the look, each one undo
/// step and no timeline feature; configurations made, given values and
/// activated switch the bracket's thickness.
#[test]
fn material_appearance_and_configuration_windows_change_the_design() {
    use crate::ui::marked;
    let mut s = scene();
    let b = cad_api::body_id_to_string(s.b);
    let n0 = s.app.session.document.features().len();
    // Physical Material: Aluminum 6061.
    select(&mut s, "body");
    run_action(&mut s.app, d::MATERIAL.action);
    s.h.settle(&mut s.app, 3);
    let d0 = s.app.session.document.undo_depth();
    let r = marked(&s.h.ctx, ("material", "aluminum_6061".to_string())).expect("listed");
    click(&mut s.h, &mut s.app, r.center());
    assert_eq!(
        s.app.session.document.body_material(s.b).key,
        "aluminum_6061"
    );
    assert_eq!(s.app.session.document.undo_depth(), d0 + 1);
    assert_eq!(s.app.session.document.features().len(), n0);
    let info = s.app.run("body.info", json!({"body": b})).unwrap();
    let (mass, volume) = (
        info["mass_g"].as_f64().unwrap(),
        info["volume"].as_f64().unwrap(),
    );
    assert!((mass - volume * 2.7e-3).abs() < 1e-3 * mass, "{info}");
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(s.app.session.document.body_material(s.b).key, "steel");
    // Appearance: red paint.
    s.app.material_window = None;
    run_action(&mut s.app, d::APPEARANCE.action);
    s.h.settle(&mut s.app, 3);
    let d0 = s.app.session.document.undo_depth();
    let r = marked(&s.h.ctx, ("material", "paint_red".to_string())).expect("paints listed");
    click(&mut s.h, &mut s.app, r.center());
    assert_eq!(
        s.app.session.document.assigned_appearance(s.b),
        Some("paint_red")
    );
    assert_eq!(s.app.session.document.undo_depth(), d0 + 1);
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(s.app.session.document.assigned_appearance(s.b), None);
    s.app.material_window = None;
    // Configurations: Thin (t 6 mm) and Thick (t 15 mm), then Thin.
    run_action(&mut s.app, d::CONFIGURATIONS.action);
    s.h.settle(&mut s.app, 3);
    for name in ["Thin", "Thick"] {
        let d0 = s.app.session.document.undo_depth();
        click_mark(&mut s, "config_new_name");
        s.h.app_frame_with(&mut s.app, vec![egui::Event::Text(name.into())]);
        click_mark(&mut s, "config_new");
        assert_eq!(s.app.session.document.undo_depth(), d0 + 1, "{name} made");
    }
    for (name, t) in [("Thin", "6 mm"), ("Thick", "15 mm")] {
        let d0 = s.app.session.document.undo_depth();
        click_mark(&mut s, ("config_value", name.to_string(), "t".to_string()));
        key(&mut s.h, &mut s.app, egui::Key::A, egui::Modifiers::COMMAND);
        s.h.app_frame_with(&mut s.app, vec![egui::Event::Text(t.into())]);
        key(
            &mut s.h,
            &mut s.app,
            egui::Key::Enter,
            egui::Modifiers::NONE,
        );
        assert_eq!(s.app.session.document.undo_depth(), d0 + 1, "{name}: t set");
    }
    let list = s.app.run("config.list", json!({})).unwrap();
    let value = |name: &str| {
        list["configurations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .map(|c| c["parameters"]["t"].clone())
    };
    assert_eq!(value("Thin"), Some(json!("6 mm")), "{list}");
    assert_eq!(value("Thick"), Some(json!("15 mm")), "{list}");
    let vol = |s: &Scene| {
        cad_brep::mass_props(&cad_brep::tessellate(
            &body(s, s.b),
            &cad_geom::TessTol::fine(),
        ))
        .volume
    };
    let at = |t: f64| {
        use std::f64::consts::PI;
        80.0 * 50.0 * t + 2.0 * PI * 64.0 * (25.0 - t) - PI * 16.0 * 25.0
    };
    let v10 = vol(&s);
    assert!((v10 - at(10.0)).abs() < 2e-3 * v10);
    let d0 = s.app.session.document.undo_depth();
    click_mark(&mut s, ("config_activate", "Thin".to_string()));
    let v6 = vol(&s);
    assert!((v6 - at(6.0)).abs() < 2e-3 * v6, "{v6} vs {}", at(6.0));
    assert_eq!(s.app.session.document.undo_depth(), d0 + 1);
    s.app.run("document.undo", json!({})).unwrap();
    assert!((vol(&s) - v10).abs() < 1e-9 * v10, "one undo restores t");
}

/// The pinned MODIFY buttons are on the ribbon and clicking one runs its
/// tool.
#[test]
fn pinned_modify_buttons_run_their_tools() {
    for (label, what, want) in [
        ("Fillet", "edge", "Fillet"),
        ("Chamfer", "edge", "Chamfer"),
        ("Shell", "top", "Shell"),
        ("Press Pull", "top", "OffsetFace"),
        ("Combine", "bodies", "Combine"),
        ("Move/Copy", "block", "Move"),
    ] {
        let mut s = scene();
        select(&mut s, what);
        s.h.settle(&mut s.app, 1);
        let r = crate::ui::marked(&s.h.ctx, ("ribbon", label))
            .unwrap_or_else(|| panic!("{label} is not on the ribbon"));
        click(&mut s.h, &mut s.app, r.center());
        let Some(Dialog::FeatureEdit { id, .. }) = s.app.dialog.clone() else {
            panic!("{label}: no dialog ({})", s.app.status);
        };
        let name = s.app.session.document.feature(id).unwrap().name.clone();
        assert!(name.starts_with(want), "{label}: {name}");
    }
}

/// A Remove feature edited from the timeline has nothing to set (no
/// operation or keep-tools fields that would bring the body back).
#[test]
fn a_remove_feature_dialog_has_no_combine_fields() {
    let mut s = scene();
    select(&mut s, "block");
    run_action(&mut s.app, d::REMOVE.action);
    // Its dialog holds the block; OK removes it.
    let dlg = s.app.dialog.take().expect("the Remove dialog");
    dlg.ok(&mut s.app);
    let id = s.app.session.document.features().last().unwrap().id;
    let dlg = Dialog::feature_edit(&s.app.session, id, false);
    let Dialog::FeatureEdit { fields, .. } = dlg else {
        unreachable!()
    };
    assert!(
        fields.is_empty(),
        "{:?}",
        fields.iter().map(|f| f.key).collect::<Vec<_>>()
    );
    let title = s.app.session.document.feature(id).unwrap().kind_label();
    assert_eq!(title, "Remove");
    s.app.run("document.undo", json!({})).unwrap();
    // Combine's operation offers join, cut and intersect, not new.
    select(&mut s, "bodies");
    run_action(&mut s.app, d::COMBINE.action);
    let Some(Dialog::FeatureEdit { fields, .. }) = s.app.dialog.clone() else {
        panic!("no Combine dialog: {}", s.app.status);
    };
    let op = fields.iter().find(|f| f.key == "operation").unwrap();
    assert!(
        matches!(op.kind, FieldKind::Choice(o) if o == ["join", "cut", "intersect"]),
        "{:?}",
        op.kind
    );
}

/// Silhouette Split from the ribbon on a selected sphere: the dialog opens
/// with the camera's axis as the view direction and the sphere is split.
#[test]
fn silhouette_split_of_a_sphere_from_the_ribbon() {
    let (mut h, mut app) = new_app(1.0);
    let r = app
        .run("model.sphere", json!({"center": [0, 0, 0], "radius": 10}))
        .unwrap();
    let b = created(&r);
    let n0 = app.session.document.body(b).unwrap().faces.len();
    app.camera
        .set_standard_view(crate::camera::StandardView::Top);
    app.session.selection.clear();
    app.session.selection.bodies = vec![b];
    run_action(&mut app, d::SILHOUETTE_SPLIT.action);
    h.settle(&mut app, 2);
    let Some(Dialog::FeatureEdit { id, .. }) = app.dialog.clone() else {
        panic!("no dialog: {}", app.status);
    };
    assert_eq!(app.session.document.status(id), FeatureStatus::Ok);
    assert!(app.session.document.body(b).unwrap().faces.len() > n0);
}

/// Editing a feature later (double-click in the timeline): Cancel leaves
/// its definition as it was (G-11); OK after several changes is one undo
/// step back to before the edit.
#[test]
fn editing_a_feature_later_cancels_cleanly_and_ok_is_one_undo_step() {
    let mut s = scene();
    select(&mut s, "edge");
    run_action(&mut s.app, d::FILLET.action);
    let Some(Dialog::FeatureEdit { id, .. }) = s.app.dialog.clone() else {
        panic!("no Fillet dialog: {}", s.app.status);
    };
    key(
        &mut s.h,
        &mut s.app,
        egui::Key::Enter,
        egui::Modifiers::NONE,
    );
    assert!(s.app.dialog.is_none(), "Enter is OK");
    let before = feature_kind(&s.app, id);
    let depth = s.app.session.document.undo_depth();
    // Edit: two changes, then Cancel.
    s.app.dialog = Some(Dialog::feature_edit(&s.app.session, id, false));
    s.app
        .run(
            "feature.edit",
            json!({"id": id.0, "changes": {"radius": "2 mm"}}),
        )
        .unwrap();
    s.app
        .run(
            "feature.edit",
            json!({"id": id.0, "changes": {"radius": "3 mm"}}),
        )
        .unwrap();
    let t = texts(&mut s.h, &mut s.app);
    let cancel = find_text(&t, "Cancel").expect("Cancel in the edit dialog");
    click(&mut s.h, &mut s.app, cancel.center());
    assert_eq!(
        feature_kind(&s.app, id),
        before,
        "Cancel restores the feature"
    );
    assert_eq!(s.app.session.document.undo_depth(), depth);
    // Edit again, OK: one undo step takes both changes back.
    s.app.dialog = Some(Dialog::feature_edit(&s.app.session, id, false));
    for r in ["2 mm", "3 mm"] {
        s.app
            .run(
                "feature.edit",
                json!({"id": id.0, "changes": {"radius": r}}),
            )
            .unwrap();
    }
    let t = texts(&mut s.h, &mut s.app);
    let ok = find_text(&t, "OK").expect("OK in the edit dialog");
    click(&mut s.h, &mut s.app, ok.center());
    assert!(s.app.dialog.is_none());
    assert_eq!(s.app.session.document.undo_depth(), depth + 1, "one step");
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(feature_kind(&s.app, id), before);
}

/// UI time per frame (the egui pass of the whole application, no painting)
/// on a bracket patterned to 100 bodies, with the MODIFY windows and a
/// feature dialog open (ignored; the numbers are in the audit):
/// `cargo test -p cad-app modify_ui_frame_times -- --ignored --nocapture`
#[test]
#[ignore]
fn modify_ui_frame_times() {
    let mut s = scene();
    s.app
        .run(
            "model.pattern_linear",
            json!({"bodies": [cad_api::body_id_to_string(s.b)], "direction": [0, 1, 0],
                   "spacing": 60, "count": 100}),
        )
        .unwrap();
    s.app.session.selection.clear();
    // Let the background tessellation of the copies finish.
    for _ in 0..400 {
        s.h.settle(&mut s.app, 1);
        if !s.app.scene.busy() {
            break;
        }
    }
    let time = |s: &mut Scene, label: &str| {
        s.h.settle(&mut s.app, 3);
        let t = std::time::Instant::now();
        let n = 20;
        s.h.settle(&mut s.app, n);
        let ms = t.elapsed().as_secs_f64() * 1e3 / n as f64;
        eprintln!("{label:<48} {ms:>8.2} ms/frame");
    };
    time(&mut s, "100 bodies, nothing open");
    select(&mut s, "edge");
    run_action(&mut s.app, d::FILLET.action);
    time(&mut s, "Fillet dialog open");
    if let Some(dlg) = s.app.dialog.take() {
        dlg.cancel(&mut s.app);
    }
    select(&mut s, "body");
    run_action(&mut s.app, d::MATERIAL.action);
    time(&mut s, "Physical Material window open");
    s.app.material_window = None;
    run_action(&mut s.app, d::CONFIGURATIONS.action);
    time(&mut s, "Configurations window open");
    s.app.config_window = None;
    run_action(&mut s.app, d::PARAMETERS.action);
    time(&mut s, "Parameters dialog open");
}
