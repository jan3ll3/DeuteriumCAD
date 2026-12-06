//! Audit of every DESIGN ribbon entry: each runs on a small scene (a box,
//! a cylinder, an unused sketch) with nothing, a body, a face or an edge
//! selected, and must respond (a dialog, a mode, a status line or a
//! change to the model), never panic, leave valid bodies and features
//! without errors, undo in one step and cancel cleanly.
//!
//! `cargo test -p cad-app design_audit -- --nocapture` prints the table
//! and writes it to `target/design_audit.md`.

use crate::app::CadApp;
use crate::dialogs::Dialog;
use crate::headless::{Headless, new_app};
use crate::ui::{Action, MenuEntry, ToolEntry, availability, run_action};
use crate::ui_design as d;
use cad_api::{EdgeRef, FaceRef};
use cad_doc::{BodyId, FeatureStatus};
use cad_math::DVec3;
use serde_json::json;
use std::collections::BTreeSet;

/// Every entry of a menu, families and groups flattened.
fn entries(menu: &'static [MenuEntry]) -> Vec<&'static ToolEntry> {
    let mut out = Vec::new();
    for e in menu {
        match e {
            MenuEntry::Item(t) => out.push(*t),
            MenuEntry::Inline(f) | MenuEntry::Family(f) => out.extend(f.variants.iter()),
            MenuEntry::Group(_, _, items) => out.extend(items.iter()),
            MenuEntry::Separator => {}
        }
    }
    out
}

/// The DESIGN tabs' menus with their names.
fn menus() -> Vec<(&'static str, &'static [MenuEntry])> {
    vec![
        ("SOLID > CREATE", d::SOLID_CREATE_MENU),
        ("SOLID > MODIFY", d::SOLID_MODIFY_MENU),
        ("SURFACE > CREATE", d::SURFACE_CREATE_MENU),
        ("SURFACE > MODIFY", d::SURFACE_MODIFY_MENU),
        ("ASSEMBLE", d::ASSEMBLE_MENU),
        ("CONSTRUCT", d::CONSTRUCT_MENU),
        ("INSPECT", d::INSPECT_MENU),
        ("INSERT", d::INSERT_MENU),
        ("SELECT", d::SELECT_MENU),
        ("FORM > CREATE", d::FORM_CREATE_MENU),
        ("FORM > MODIFY", d::FORM_MODIFY_MENU),
        ("FORM > SYMMETRY", d::FORM_SYMMETRY_MENU),
        ("FORM > UTILITIES", d::FORM_UTILITIES_MENU),
        ("UTILITIES > MAKE", d::MAKE_MENU),
        ("UTILITIES > ADD-INS", d::ADDINS_MENU),
        ("UTILITIES > UTILITY", d::UTILITY_MENU),
        ("SIMULATION > STUDY", d::STUDY_MENU),
        ("SIMULATION > RESULTS", d::RESULTS_MENU),
    ]
}

/// What is selected when an entry runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sel {
    Nothing,
    Body,
    Face,
    Edge,
    Sketch,
}

pub struct Scene {
    pub h: Headless,
    pub app: CadApp,
    pub bx: BodyId,
    pub sketch: u64,
}

/// A box 30 × 20 × 10 at the origin, a cylinder r 5 h 12 at (50, 10, 0)
/// and an unused sketch on XY with a rectangle and a circle beside them.
pub fn scene() -> Scene {
    let (mut h, mut app) = new_app(1.0);
    let r = app
        .run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [30, 20, 10]}),
        )
        .unwrap();
    let bx = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    app.run(
        "model.cylinder",
        json!({"base": [50, 10, 0], "axis": [0, 0, 1], "radius": 5, "height": 12}),
    )
    .unwrap();
    let sk = app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"]
        .as_u64()
        .unwrap();
    app.run(
        "sketch.rectangle",
        json!({"corner1": [0, -40], "corner2": [20, -25]}),
    )
    .unwrap();
    app.run("sketch.circle", json!({"center": [40, -32], "radius": 6}))
        .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    app.session.selection.clear();
    h.settle(&mut app, 3);
    Scene {
        h,
        app,
        bx,
        sketch: sk,
    }
}

pub fn select(s: &mut Scene, sel: Sel) {
    let app = &mut s.app;
    app.session.selection.clear();
    let body = app.session.document.body(s.bx).unwrap().clone();
    match sel {
        Sel::Nothing => {}
        Sel::Body => app.session.selection.bodies = vec![s.bx],
        Sel::Face => {
            let (_, f) = body
                .faces
                .iter()
                .find(|(_, f)| f.surface.distance(DVec3::new(15.0, 10.0, 10.0)) < 1e-9)
                .unwrap();
            app.session.selection.faces = vec![FaceRef {
                body: s.bx,
                name: f.name,
            }];
        }
        Sel::Edge => {
            let p = DVec3::new(15.0, 0.0, 10.0);
            let (_, e) = body
                .edges
                .iter()
                .min_by(|(_, a), (_, b)| {
                    let m = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(p);
                    m(a).total_cmp(&m(b))
                })
                .unwrap();
            app.session.selection.edges = vec![EdgeRef {
                body: s.bx,
                name: e.name,
            }];
        }
        Sel::Sketch => app.session.selection.features = vec![cad_doc::FeatureId(s.sketch as u32)],
    }
}

fn texts(s: &mut Scene) -> BTreeSet<String> {
    s.h.app_texts_with(&mut s.app, vec![])
        .into_iter()
        .map(|t| t.text)
        .filter(|t| !t.trim().is_empty())
        .collect()
}

/// The outcome of one entry in one selection state.
#[derive(Clone, Debug)]
pub struct Row {
    pub menu: &'static str,
    pub name: &'static str,
    pub sel: Sel,
    pub verdict: String,
    pub detail: String,
}

/// Runs one entry and judges it.
pub fn audit(menu: &'static str, t: &'static ToolEntry, sel: Sel) -> Row {
    let row = |verdict: &str, detail: String| Row {
        menu,
        name: t.name,
        sel,
        verdict: verdict.to_string(),
        detail,
    };
    let (ok, note) = availability(t.action);
    if !ok {
        return row("unavailable", note.unwrap_or("").to_string());
    }
    let mut s = scene();
    select(&mut s, sel);
    let before = texts(&mut s);
    let doc_before = (
        s.app.session.document.features().len(),
        s.app.session.document.undo_depth(),
    );
    let action = t.action;
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_action(&mut s.app, action);
        s.h.settle(&mut s.app, 2);
    }));
    if let Err(p) = ran {
        let msg = p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|x| x.to_string()))
            .unwrap_or_default();
        return row("PANIC", msg);
    }
    let after = texts(&mut s);
    let doc = &s.app.session.document;
    let doc_after = (doc.features().len(), doc.undo_depth());
    let new_texts: Vec<&String> = after.difference(&before).collect();
    let status = s.app.status.clone();
    // Errors in features the entry added.
    let mut problems = Vec::new();
    for f in doc.features().iter().skip(doc_before.0) {
        if doc.status(f.id) == FeatureStatus::Error {
            let m = doc
                .result(f.id)
                .map(|r| r.messages.join("; "))
                .unwrap_or_default();
            problems.push(format!("{} failed: {m}", f.name));
        }
    }
    for (id, b) in doc.bodies() {
        let issues = cad_brep::validate::validate(b);
        if !issues.is_empty() && !b.is_mesh() {
            problems.push(format!(
                "body {} invalid: {} issues",
                cad_api::body_id_to_string(*id),
                issues.len()
            ));
        }
    }
    if !problems.is_empty() {
        return row("BROKEN", problems.join(" | "));
    }
    // The command layer's wording is for agents, not people.
    let api_words = ["invalid parameter", "pass '", "given in '", "'body/name'"];
    let shown: Vec<&String> = new_texts
        .iter()
        .copied()
        .chain(std::iter::once(&status))
        .filter(|t| api_words.iter().any(|w| t.contains(w)))
        .collect();
    if let Some(t) = shown.first() {
        return row("WORDING", t.to_string());
    }
    // A dialog for a feature the entry did not make (its Cancel would
    // delete someone else's work).
    if let Some(Dialog::FeatureEdit {
        id, created: true, ..
    }) = &s.app.dialog
    {
        let pos = doc.features().iter().position(|f| f.id == *id).unwrap_or(0);
        if pos < doc_before.0 {
            return row(
                "FOREIGN",
                format!(
                    "the dialog edits {} as if just made",
                    doc.features()[pos].name
                ),
            );
        }
    }
    // A feature dialog that created the feature must cancel back.
    if let Some(Dialog::FeatureEdit { created: true, .. }) = &s.app.dialog {
        let dlg = s.app.dialog.take().unwrap();
        dlg.cancel(&mut s.app);
        let n = s.app.session.document.features().len();
        if n != doc_before.0 {
            return row(
                "CANCEL",
                format!("{} features left after Cancel", n - doc_before.0),
            );
        }
        return row("ok", format!("dialog; {status}"));
    }
    if doc_after.1 > doc_before.1 {
        // Changed the model directly: one undo restores it.
        s.app.run("document.undo", json!({})).ok();
        let n = s.app.session.document.features().len();
        if n != doc_before.0 {
            return row(
                "UNDO",
                format!(
                    "one undo leaves {} of its features",
                    n as i64 - doc_before.0 as i64
                ),
            );
        }
        return row("ok", format!("model changed; {status}"));
    }
    if new_texts.is_empty() && doc_after == doc_before {
        return row("SILENT", format!("status: {status}"));
    }
    let shown: Vec<String> = new_texts.iter().take(4).map(|t| t.to_string()).collect();
    row("ok", format!("{} | {}", status, shown.join(" / ")))
}

/// Every entry, nothing selected first; those that do not respond
/// usefully are tried again with a body, a face, an edge and a sketch.
pub fn audit_all() -> Vec<Row> {
    let mut rows = Vec::new();
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    for (menu, items) in menus() {
        for t in entries(items) {
            if !seen.insert(t.name) || matches!(t.action, Action::Unavailable) {
                if matches!(t.action, Action::Unavailable) && seen.contains(t.name) {
                    rows.push(audit(menu, t, Sel::Nothing));
                }
                continue;
            }
            let first = audit(menu, t, Sel::Nothing);
            let retry = first.verdict == "SILENT" || first.detail.to_lowercase().contains("select");
            rows.push(first);
            if retry {
                for sel in [Sel::Body, Sel::Face, Sel::Edge, Sel::Sketch] {
                    rows.push(audit(menu, t, sel));
                }
            }
        }
    }
    rows
}

#[test]
fn design_audit() {
    let rows = audit_all();
    let mut md =
        String::from("| Menu | Entry | Selection | Verdict | Detail |\n|---|---|---|---|---|\n");
    for r in &rows {
        md.push_str(&format!(
            "| {} | {} | {:?} | {} | {} |\n",
            r.menu,
            r.name,
            r.sel,
            r.verdict,
            r.detail.replace('|', "/").replace('\n', " ")
        ));
    }
    eprintln!("{md}");
    let _ = std::fs::write(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/design_audit.md"),
        &md,
    );
    let bad: Vec<&Row> = rows
        .iter()
        .filter(|r| !matches!(r.verdict.as_str(), "ok" | "unavailable"))
        .collect();
    assert!(
        bad.is_empty(),
        "{} entries misbehave:\n{}",
        bad.len(),
        bad.iter()
            .map(|r| format!(
                "{} > {} [{:?}]: {} {}",
                r.menu, r.name, r.sel, r.verdict, r.detail
            ))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// A different value for a dialog field: numbers grow by a fifth (counts
/// by one), choices move to the next option, flags flip. `None` for
/// fields not worth changing blindly (operation, direction, mesh body).
fn changed_value(f: &crate::dialogs::Field) -> Option<serde_json::Value> {
    use crate::dialogs::FieldKind as K;
    let grow = |v: &str| -> String {
        let t = v.trim();
        match t.parse::<f64>() {
            Ok(n) if n.fract() == 0.0 && n.abs() < 50.0 && n != 0.0 => format!("{}", n + 1.0),
            Ok(n) if n != 0.0 => format!("{}", n * 1.2),
            Ok(_) => "1".into(),
            Err(_) => format!("({t}) * 1.2"),
        }
    };
    Some(match f.kind {
        K::Expr => json!(grow(&f.value)),
        K::Number(_) => json!(grow(&f.value).parse::<f64>().ok()?),
        K::Size3 => json!(f.value.split(',').map(grow).collect::<Vec<_>>()),
        K::Vec2 | K::Vec3 => {
            let mut v: Vec<f64> = f
                .value
                .split(',')
                .filter_map(|t| t.trim().parse().ok())
                .collect();
            *v.first_mut()? += 1.0;
            json!(v)
        }
        K::Bool => json!(!f.flag),
        K::Choice(options) => {
            let i = options.iter().position(|o| *o == f.value).unwrap_or(0);
            json!(options[(i + 1) % options.len()])
        }
        K::Direction
        | K::Operation
        | K::MeshBody
        | K::Text
        | K::Body
        | K::Bodies
        | K::PullDirection => return None,
    })
}

/// Every field of every feature dialog the ribbon opens: changing it
/// through `feature.edit` (as the dialog does) must change the feature,
/// keep it working and leave valid bodies.
#[test]
fn dialog_fields_audit() {
    let mut problems: Vec<String> = Vec::new();
    let mut checked = 0;
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    for (menu, items) in menus() {
        for t in entries(items) {
            if !seen.insert(t.name) || !availability(t.action).0 {
                continue;
            }
            for sel in [Sel::Nothing, Sel::Body, Sel::Face, Sel::Edge, Sel::Sketch] {
                let mut s = scene();
                select(&mut s, sel);
                run_action(&mut s.app, t.action);
                s.h.settle(&mut s.app, 2);
                let Some(Dialog::FeatureEdit { id, fields, .. }) = s.app.dialog.clone() else {
                    continue;
                };
                for f in &fields {
                    let Some(v) = changed_value(f) else {
                        continue;
                    };
                    checked += 1;
                    let doc = &s.app.session.document;
                    let before = serde_json::to_value(&doc.feature(id).unwrap().kind).unwrap();
                    let depth = doc.undo_depth();
                    let mut changes = serde_json::Map::new();
                    changes.insert(f.key.to_string(), v.clone());
                    let r = s
                        .app
                        .run("feature.edit", json!({"id": id.0, "changes": changes}));
                    let doc = &s.app.session.document;
                    let after = serde_json::to_value(&doc.feature(id).unwrap().kind).unwrap();
                    let what = format!("{menu} > {} [{sel:?}] field '{}' = {v}", t.name, f.key);
                    if let Err(e) = r {
                        problems.push(format!("{what}: refused: {e}"));
                    } else if after == before {
                        problems.push(format!("{what}: ignored (the feature did not change)"));
                    } else if doc.status(id) == FeatureStatus::Error {
                        let m = doc
                            .result(id)
                            .map(|r| r.messages.join("; "))
                            .unwrap_or_default();
                        // A documented limit of the direct blend construction (checklist
                        // 2.2): with Chord Length or a distance-angle chamfer, a corner
                        // where only two blends meet (a face's four edges) is not built
                        // yet, and the feature says so instead of guessing.
                        let documented_limit =
                            matches!((t.name, f.key), ("Fillet", "chord") | ("Chamfer", "angle"))
                                && m.starts_with("unsupported:");
                        if !documented_limit {
                            problems.push(format!("{what}: the feature fails: {m}"));
                        }
                    } else if let Some((b, _)) = doc
                        .bodies()
                        .iter()
                        .find(|(_, b)| !b.is_mesh() && !cad_brep::validate::validate(b).is_empty())
                    {
                        problems.push(format!(
                            "{what}: body {} invalid",
                            cad_api::body_id_to_string(*b)
                        ));
                    }
                    s.app.session.document.rollback_to(depth);
                    s.app.session.regenerate();
                }
                break;
            }
        }
    }
    eprintln!("checked {checked} fields");
    assert!(
        problems.is_empty(),
        "{} dialog fields misbehave:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// Every SKETCH > CREATE and MODIFY entry in an active sketch with a line,
/// a rectangle and a circle: picking it starts its tool (or says why not)
/// without changing the sketch, and Esc leaves the tool.
#[test]
fn sketch_tools_audit() {
    let mut problems: Vec<String> = Vec::new();
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    for (menu, items) in [
        ("SKETCH > CREATE", crate::ui::CREATE_MENU),
        ("SKETCH > MODIFY", crate::ui::MODIFY_MENU),
    ] {
        for t in entries(items) {
            if !seen.insert(t.name) || !availability(t.action).0 {
                continue;
            }
            let (mut h, mut app) = new_app(1.0);
            crate::headless::enter_sketch(&mut h, &mut app);
            app.run("sketch.line", json!({"start": [0, 0], "end": [20, 5]}))
                .unwrap();
            app.run(
                "sketch.rectangle",
                json!({"corner1": [30, 0], "corner2": [50, 15]}),
            )
            .unwrap();
            app.run("sketch.circle", json!({"center": [-20, 10], "radius": 6}))
                .unwrap();
            app.session.selection.clear();
            h.settle(&mut app, 2);
            let sketch = app.session.active_sketch.expect("a sketch is active");
            let def = |app: &CadApp| {
                serde_json::to_value(&app.session.document.feature(sketch).unwrap().kind).unwrap()
            };
            let before = def(&app);
            let status_before = app.status.clone();
            let tool_before = app.sketch.tool;
            let action = t.action;
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_action(&mut app, action);
                h.settle(&mut app, 2);
            }));
            let what = format!("{menu} > {}", t.name);
            if ran.is_err() {
                problems.push(format!("{what}: panic"));
                continue;
            }
            if def(&app) != before {
                problems.push(format!("{what}: picking it changed the sketch"));
            }
            if app.sketch.tool == tool_before && app.status == status_before && app.dialog.is_none()
            {
                problems.push(format!("{what}: nothing happened"));
            }
            let esc = |pressed| egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            h.app_frame_with(&mut app, vec![esc(true)]);
            h.app_frame_with(&mut app, vec![esc(false)]);
            h.settle(&mut app, 1);
            if def(&app) != before {
                problems.push(format!("{what}: Esc changed the sketch"));
            }
            if app.session.active_sketch != Some(sketch) && app.sketch.tool != tool_before {
                problems.push(format!(
                    "{what}: Esc left the sketch with the tool still on"
                ));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} sketch tools misbehave:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// Does the application show a dialog or a tool window (Measure, an
/// analysis, the material library, a panel) that the entry opened?
fn opened(app: &CadApp) -> bool {
    app.dialog.is_some()
        || app.measure.is_some()
        || app.analysis_dialog.is_some()
        || app.material_window.is_some()
        || app.interference.is_some()
        || app.insert.is_some()
        || app.config_window.is_some()
        || app.script_window.is_some()
        || app.sim_dialog.is_some()
        || app.render_window.is_some()
        || app.motion_study.is_some()
        || app.edit_form.is_some()
        || app.model_select.show_priority
        || app.model_select.show_filters
}

/// The entries with no dialog of the tool-dialog contract (DLG-01), and
/// why: modes, toggles, file choosers, actions on the selection with no
/// input to choose, the FORM tools on the cage picks.
const NO_DIALOG: &[(&str, &str)] = &[
    (
        "Create Sketch",
        "a plane pick: the status bar asks for the plane, Esc cancels",
    ),
    ("Create Form", "enters the FORM environment"),
    ("Insert Derive", "a file chooser"),
    ("Derive", "a file chooser"),
    (
        "Drive Joints",
        "needs a joint that moves (the status bar says so); then its form opens",
    ),
    (
        "Motion Link",
        "needs two joints that move; then its form opens",
    ),
    (
        "Motion Study",
        "needs a joint that moves; then its window opens",
    ),
    ("Insert Mesh", "a file chooser"),
    ("Insert SVG", "a file chooser, then its own dialog"),
    ("Insert DXF", "a file chooser, then its own dialog"),
    ("Import", "a file chooser"),
    ("Compute All", "no input: it recomputes the timeline"),
    ("Validate", "no input: it checks every body"),
    (
        "Mesh Info",
        "an info query on the mesh body, in the status bar",
    ),
    ("Invert Selection", "acts on the selection at once"),
    ("Window Selection", "a selection mode"),
    ("Freeform Selection", "a selection mode"),
    ("Paint Selection", "a selection mode"),
    ("Display Component Colors", "a display toggle"),
    ("Display Mesh Face Groups", "a display toggle"),
    ("Feature Statistics", "a window toggle"),
    ("Enable All Contact", "a toggle"),
    (
        "Enable Contact Sets",
        "a toggle of the selected components' contact",
    ),
    ("Agent", "a note in the status bar"),
    ("Clear Results", "removes the simulation results"),
];

/// DLG-01: every entry of the Design ribbon with an input opens its dialog
/// at once with nothing selected (or a tool window that holds its input),
/// and so do the keyboard shortcuts of tools and the tools of the
/// right-click marking menu. An entry that opens nothing must be listed in
/// [`NO_DIALOG`] with the reason.
#[test]
fn every_entry_with_inputs_opens_its_dialog_at_once() {
    let mut problems: Vec<String> = Vec::new();
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    let mut menus_all: Vec<(&'static str, &'static [MenuEntry])> = menus();
    menus_all.extend([
        ("MESH > CREATE", d::MESH_CREATE_MENU),
        ("MESH > PREPARE", d::MESH_PREPARE_MENU),
        ("MESH > MODIFY", d::MESH_MODIFY_MENU),
        ("MESH > INSPECT", d::MESH_INSPECT_MENU),
    ]);
    let mut checked = 0;
    for (menu, items) in menus_all {
        // The FORM tools act on the cage picks of the Edit Form
        // environment (their command forms open there).
        if menu.starts_with("FORM") || menu.starts_with("SIMULATION") {
            continue;
        }
        for t in entries(items) {
            if !seen.insert(t.name) || !availability(t.action).0 {
                continue;
            }
            if NO_DIALOG.iter().any(|(n, _)| *n == t.name) {
                continue;
            }
            let mut s = scene();
            select(&mut s, Sel::Nothing);
            run_action(&mut s.app, t.action);
            s.h.settle(&mut s.app, 2);
            checked += 1;
            if !opened(&s.app) {
                problems.push(format!(
                    "{menu} > {}: opened no dialog ({})",
                    t.name, s.app.status
                ));
            }
        }
    }
    // The keys of the tools.
    for (id, _) in crate::keymap::DEFAULTS {
        let tool = crate::tool_dialog::table::spec(id).is_some()
            || matches!(
                *id,
                "model.extrude" | "model.press_pull" | "inspect.measure" | "app:Appearance"
            );
        if !tool {
            continue;
        }
        let mut s = scene();
        select(&mut s, Sel::Nothing);
        let ctx = s.h.ctx.clone();
        s.app.run_binding(&ctx, id);
        s.h.settle(&mut s.app, 2);
        checked += 1;
        if !opened(&s.app) {
            problems.push(format!("key of {id}: opened no dialog ({})", s.app.status));
        }
    }
    // The tools of the right-click marking menu.
    let s0 = scene();
    let wedges = crate::marking_menu::items(&s0.app, crate::marking_menu::Ring::First);
    for (i, item) in wedges.iter().enumerate() {
        use crate::marking_menu::Item;
        let tool = match item {
            Item::Command(name, _) => crate::tool_dialog::table::spec(name).is_some(),
            Item::PressPull | Item::Move => true,
            _ => false,
        };
        if !tool {
            continue;
        }
        let mut s = scene();
        select(&mut s, Sel::Nothing);
        let ctx = s.h.ctx.clone();
        crate::marking_menu::run_wedge(&mut s.app, &ctx, egui::pos2(400.0, 400.0), i);
        s.h.settle(&mut s.app, 2);
        checked += 1;
        if !opened(&s.app) {
            problems.push(format!(
                "right-click {}: opened no dialog ({})",
                item.label(),
                s.app.status
            ));
        }
    }
    eprintln!("{checked} entries, keys and wedges checked");
    assert!(
        problems.is_empty(),
        "{} entries open no dialog:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// Split Body from the ribbon: select the body, pick the tool (its dialog
/// opens with the body in its first field), pick the plane in the Splitting
/// Tool field; the body is cut in two and the feature's dialog opens.
#[test]
fn split_body_from_the_ribbon() {
    let (mut h, mut app) = new_app(1.0);
    let r = app
        .run(
            "model.box",
            json!({"corner": [-10, 0, 0], "size": [20, 10, 10]}),
        )
        .unwrap();
    let b = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    app.session.selection.clear();
    app.session.selection.bodies = vec![b];
    run_action(&mut app, d::SPLIT_BODY.action);
    h.settle(&mut app, 1);
    let Some(Dialog::Pending(p)) = &app.dialog else {
        panic!("no Split Body dialog: {}", app.status);
    };
    assert_eq!(p.inputs[0].held, vec![crate::tool_dialog::Item::Body(b)]);
    assert_eq!(
        p.active,
        Some(1),
        "the Splitting Tool field takes the clicks"
    );
    assert!(app.status.contains("splitting plane"), "{}", app.status);
    crate::tool_dialog::give(
        &mut app,
        vec![crate::tool_dialog::Item::Plane(cad_doc::PlaneRef::YZ)],
    )
    .unwrap();
    h.settle(&mut app, 1);
    let doc = &app.session.document;
    assert_eq!(doc.bodies().len(), 2, "{}", app.status);
    for body in doc.bodies().values() {
        let v = cad_brep::mass_props(&cad_brep::tessellate(body, &Default::default())).volume;
        assert!((v - 1000.0).abs() < 1e-6, "{v}");
    }
    assert!(matches!(
        app.dialog,
        Some(Dialog::FeatureEdit { created: true, .. })
    ));
}

/// Split Body through a selected straight edge: no plane pick, the dialog
/// opens with Offset and Angle, and the angle turns the cut about the edge.
#[test]
fn split_body_through_a_selected_edge_at_an_angle() {
    let (mut h, mut app) = new_app(1.0);
    let r = app
        .run(
            "model.box",
            json!({"corner": [-10, 0, 0], "size": [20, 10, 10]}),
        )
        .unwrap();
    let b = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    // A small block above whose vertical edge stands on x = 0, y = 5.
    let r = app
        .run(
            "model.box",
            json!({"corner": [0, 5, 20], "size": [1, 1, 1]}),
        )
        .unwrap();
    let k = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    let block = app.session.document.body(k).unwrap();
    let edge = block
        .edges
        .iter()
        .find(|(_, e)| {
            let p = e.curve.eval(e.interval.mid());
            matches!(e.curve, cad_geom::Curve3::Line(_))
                && p.x.abs() < 1e-9
                && (p.y - 5.0).abs() < 1e-9
        })
        .unwrap()
        .1
        .name;
    app.session.selection.clear();
    app.session.selection.bodies = vec![b];
    app.session.selection.edges = vec![EdgeRef {
        body: k,
        name: edge,
    }];
    run_action(&mut app, d::SPLIT_BODY.action);
    h.settle(&mut app, 1);
    assert_eq!(app.plane_pick, None, "{}", app.status);
    let Some(Dialog::FeatureEdit { id, fields, .. }) = app.dialog.clone() else {
        panic!("no Split Body dialog: {}", app.status);
    };
    let keys: Vec<&str> = fields.iter().map(|f| f.key).collect();
    assert!(
        keys.contains(&"offset") && keys.contains(&"angle"),
        "{keys:?}"
    );
    let volumes = |app: &CadApp| -> Vec<f64> {
        let mut v: Vec<f64> = app
            .session
            .document
            .bodies()
            .iter()
            .filter(|(id, _)| **id != k)
            .map(|(_, body)| {
                cad_brep::mass_props(&cad_brep::tessellate(body, &Default::default())).volume
            })
            .collect();
        v.sort_by(f64::total_cmp);
        v
    };
    // Through x = 0 or y = 5 at 0° and 90°: halves either way.
    for angle in ["0 deg", "90 deg"] {
        app.run(
            "feature.edit",
            json!({"id": id.0, "changes": {"angle": angle}}),
        )
        .unwrap();
        let v = volumes(&app);
        assert_eq!(v.len(), 2, "{angle}: {v:?}");
        for x in v {
            assert!((x - 1000.0).abs() < 1e-6, "{angle}: {x}");
        }
    }
}

#[test]
fn trim_a_surface_with_a_picked_plane_from_the_ribbon() {
    let (mut h, mut app) = new_app(1.0);
    // A 20 × 10 sheet across the YZ plane.
    let sk = app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"].clone();
    app.run(
        "sketch.rectangle",
        json!({"corner1": [-10.0, 0.0], "corner2": [10.0, 10.0]}),
    )
    .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    let r = app.run("surface.patch", json!({"sketch": sk})).unwrap();
    let b = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    app.session.selection.clear();
    app.session.selection.bodies = vec![b];
    run_action(&mut app, d::TRIM.action);
    h.settle(&mut app, 1);
    assert!(
        matches!(&app.dialog, Some(Dialog::Pending(p)) if p.active == Some(1)),
        "the Trimming Tool field waits: {}",
        app.status
    );
    crate::tool_dialog::give(
        &mut app,
        vec![crate::tool_dialog::Item::Plane(cad_doc::PlaneRef::YZ)],
    )
    .unwrap();
    h.settle(&mut app, 1);
    let body = app.session.document.body(b).unwrap();
    let area = cad_brep::mass_props(&cad_brep::tessellate(body, &Default::default())).area;
    assert!((area - 100.0).abs() < 1e-6, "{area}: {}", app.status);
    assert!(matches!(
        app.dialog,
        Some(Dialog::FeatureEdit { created: true, .. })
    ));
    // Untrim says why it cannot run on this sheet.
    app.session.selection.clear();
    app.session.selection.bodies = vec![b];
    run_action(&mut app, d::UNTRIM.action);
    assert!(app.status.contains("no holes"), "{}", app.status);
}
