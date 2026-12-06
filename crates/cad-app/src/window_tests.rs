//! Headless tests of the tool-like windows (`crate::dock`,
//! `docs/behaviour/design-workspace.md` 10.4): each opens at the top
//! right of the viewport, clear of the ribbon, the browser and the view
//! buttons; two or more stand in a column without covering each other; Esc
//! closes the one opened last, as its Cancel does; and what they paint is in
//! the fonts the application draws with.

use crate::app::{CadApp, VIEWPORT_MARGIN};
use crate::dialogs::{Dialog, run_named};
use crate::dock::Slot;
use crate::headless::{Headless, new_app};
use crate::ui_design::{AppAction, run_app};
use egui::{Id, Rect};
use serde_json::json;

/// Tolerance for rectangle comparisons, in points.
const EPS: f32 = 0.6;

/// A key pressed and released, then a frame to settle.
fn key(h: &mut Headless, app: &mut CadApp, k: egui::Key) {
    let ev = |pressed| egui::Event::Key {
        key: k,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    h.app_frame_with(app, vec![ev(true)]);
    h.app_frame_with(app, vec![ev(false)]);
    h.settle(app, 2);
}

/// Where window `id` stands now.
fn rect(h: &Headless, id: &str) -> Rect {
    h.ctx
        .memory(|m| m.area_rect(Id::new(id)))
        .unwrap_or_else(|| panic!("{id} was never shown"))
}

/// Is window `id` on screen (shown last frame)?
fn shown(h: &Headless, id: &str) -> bool {
    h.ctx.memory(|m| {
        m.areas()
            .visible_last_frame(&egui::LayerId::new(egui::Order::Middle, Id::new(id)))
    })
}

/// A 40 × 30 × 10 box, so the windows that list bodies have one.
fn with_a_body(app: &mut CadApp) {
    app.run(
        "model.box",
        json!({"corner": [0, 0, 0], "size": [40, 30, 10]}),
    )
    .unwrap();
    app.session.selection.clear();
}

/// The window at the top right of the viewport: inside it (so clear of the
/// ribbon above, the browser at the left and the timeline below), its right
/// edge on the viewport's margin, under the view buttons.
fn assert_top_right(app: &CadApp, r: Rect, what: &str) {
    let (vp, gizmo) = (app.viewport_rect, app.view_gizmo_rect);
    assert!(
        vp.contains_rect(r),
        "{what}: {r:?} not inside the viewport {vp:?}"
    );
    assert!(
        (r.right() - (vp.right() - VIEWPORT_MARGIN)).abs() < EPS,
        "{what}: {r:?} not at the viewport's right edge {vp:?}"
    );
    assert!(
        r.top() >= gizmo.bottom() + VIEWPORT_MARGIN - EPS && !r.intersects(gizmo),
        "{what}: {r:?} over the view buttons {gizmo:?}"
    );
}

/// A window of the dock: how it opens, its egui id and whether it is open.
struct Win {
    name: &'static str,
    id: &'static str,
    open: fn(&mut CadApp),
    is_open: fn(&CadApp) -> bool,
}

fn windows() -> Vec<Win> {
    vec![
        Win {
            name: "Static Stress",
            id: "sim_dialog",
            open: |a| crate::sim_ui::open(a, crate::sim_ui::Study::Static),
            is_open: |a| a.sim_dialog.is_some(),
        },
        Win {
            name: "Generative Design",
            id: "sim_dialog",
            open: |a| crate::sim_ui::open(a, crate::sim_ui::Study::Generative),
            is_open: |a| a.sim_dialog.is_some(),
        },
        Win {
            name: "Render",
            id: "render_window",
            open: |a| run_app(a, AppAction::Render),
            is_open: |a| a.render_window.is_some(),
        },
        Win {
            name: "Scripts and Add-Ins",
            id: "script_window",
            open: |a| run_named(a, "script.run"),
            is_open: |a| a.script_window.is_some(),
        },
        Win {
            name: "Change Parameters",
            id: "parameters",
            open: |a| run_named(a, "app.parameters"),
            is_open: |a| matches!(a.dialog, Some(Dialog::Parameters { .. })),
        },
        Win {
            name: "Selection Priority",
            id: "selection_priority",
            open: |a| run_app(a, AppAction::SelectionPriority),
            is_open: |a| a.model_select.show_priority,
        },
        Win {
            name: "Selection Filters",
            id: "selection_filters",
            open: |a| run_app(a, AppAction::SelectionFilters),
            is_open: |a| a.model_select.show_filters,
        },
        Win {
            name: "Physical Material",
            id: "material_window",
            open: |a| run_app(a, AppAction::PhysicalMaterial),
            is_open: |a| a.material_window.is_some(),
        },
        Win {
            name: "Appearance",
            id: "material_window",
            open: |a| run_app(a, AppAction::Appearance),
            is_open: |a| a.material_window.is_some(),
        },
        Win {
            name: "Feature Statistics",
            id: "feature_stats",
            open: |a| run_app(a, AppAction::FeatureStats),
            is_open: |a| a.show_feature_stats,
        },
        Win {
            name: "Configurations",
            id: "configurations",
            open: |a| run_app(a, AppAction::Configurations),
            is_open: |a| a.config_window.is_some(),
        },
        Win {
            name: "Dependencies",
            id: "dependencies",
            open: |a| a.dependencies_of = Some(a.session.document.features()[0].id),
            is_open: |a| a.dependencies_of.is_some(),
        },
        Win {
            name: "Keyboard Shortcuts",
            id: "keyboard_shortcuts",
            open: |a| a.dialog = Some(Dialog::Shortcuts),
            is_open: |a| matches!(a.dialog, Some(Dialog::Shortcuts)),
        },
        Win {
            name: "Rename",
            id: "rename",
            open: |a| {
                let f = a.session.document.features()[0].id;
                a.dialog = Some(Dialog::Rename {
                    feature: Some(f),
                    body: None,
                    text: "Box1".into(),
                });
            },
            is_open: |a| matches!(a.dialog, Some(Dialog::Rename { .. })),
        },
        Win {
            name: "Edit Form",
            id: "edit_form",
            open: |a| a.edit_form = Some(Default::default()),
            is_open: |a| a.edit_form.is_some(),
        },
        Win {
            name: "Measure",
            id: "measure_window",
            open: |a| run_app(a, AppAction::Measure),
            is_open: |a| a.measure.is_some(),
        },
        Win {
            name: "Zebra Analysis",
            id: "analysis_dialog",
            open: |a| run_named(a, "inspect.zebra"),
            is_open: |a| a.analysis_dialog.is_some(),
        },
        Win {
            name: "Interference Results",
            id: "interference_results",
            open: |a| {
                a.interference = Some(json!({"interferences": [], "failed": [], "bodies": []}))
            },
            is_open: |a| a.interference.is_some(),
        },
        Win {
            name: "a command form (Optimize Parameters)",
            id: "command_form",
            open: |a| run_named(a, "optimize.parameters"),
            is_open: |a| matches!(a.dialog, Some(Dialog::CommandForm { .. })),
        },
        Win {
            name: "a tool dialog (Fillet, waiting)",
            id: "feature_dialog",
            open: |a| run_named(a, "model.fillet"),
            is_open: |a| a.dialog.is_some(),
        },
    ]
}

/// Every tool-like window opens at the top right of the viewport, under
/// the view buttons, clear of the ribbon and the browser (they opened at the
/// screen's top left over both), and Esc closes it, through the real key.
#[test]
fn every_tool_window_opens_top_right_of_the_viewport_and_esc_closes_it() {
    for w in windows() {
        let (mut h, mut app) = new_app(1.0);
        with_a_body(&mut app);
        (w.open)(&mut app);
        h.settle(&mut app, 4);
        assert!((w.is_open)(&app), "{} did not open: {}", w.name, app.status);
        assert!(shown(&h, w.id), "{} is not on screen", w.name);
        assert_top_right(&app, rect(&h, w.id), w.name);
        // Esc closes it (a text box with the keyboard gives it up first, and
        // a study's field taking viewport picks stops taking them).
        key(&mut h, &mut app, egui::Key::Escape);
        if (w.is_open)(&app) && (h.ctx.memory(|m| m.focused().is_some()) || w.id == "sim_dialog") {
            key(&mut h, &mut app, egui::Key::Escape);
        }
        assert!(!(w.is_open)(&app), "Esc left {} open", w.name);
        assert!(!shown(&h, w.id), "{} still on screen after Esc", w.name);
    }
}

/// A command form whose fields are empty keeps its first field focused; Esc
/// there still closes it (it used to take the focus back every frame).
#[test]
fn esc_closes_a_command_form_whose_first_field_has_the_keyboard() {
    let (mut h, mut app) = new_app(1.0);
    run_named(&mut app, "optimize.parameters");
    h.settle(&mut app, 3);
    assert!(
        h.ctx.memory(|m| m.focused().is_some()),
        "the first field has the keyboard"
    );
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.dialog.is_none(), "{:?}", app.dialog);
}

/// Motion Study and Drive Joints (a command form) need a joint: they too
/// open top right and close on Esc (Motion Study putting the design back).
#[test]
fn motion_study_and_drive_joints_open_top_right_and_close_on_esc() {
    let (mut h, mut app) = new_app(1.0);
    let new_box = |app: &mut CadApp, corner: [f64; 3], size: [f64; 3]| {
        let r = app
            .run("model.box", json!({"corner": corner, "size": size}))
            .unwrap();
        cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap()
    };
    let base = new_box(&mut app, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]);
    let block = new_box(&mut app, [100.0, 0.0, 0.0], [10.0, 4.0, 2.0]);
    for b in [base, block] {
        app.run(
            "component.create",
            json!({"bodies": [cad_api::body_id_to_string(b)]}),
        )
        .unwrap();
    }
    let top = |app: &CadApp, b, up: bool| {
        let body = app.session.document.body(b).unwrap();
        let (_, f) = body
            .faces
            .iter()
            .max_by(|x, y| {
                let z = |f: cad_brep::FaceId| {
                    let n = body.face_normal_at(f, cad_math::Vec2::ZERO).z;
                    if up { n } else { -n }
                };
                z(x.0).total_cmp(&z(y.0))
            })
            .unwrap();
        format!(
            "{}/{}",
            cad_api::body_id_to_string(b),
            cad_api::name_to_string(f.name)
        )
    };
    let (a, b) = (top(&app, block, false), top(&app, base, true));
    let j = app
        .run(
            "assemble.joint",
            json!({"origin": {"face": a}, "target": {"face": b}, "type": "revolute"}),
        )
        .unwrap();
    assert!(j["feature"]["id"].is_u64(), "{j}");
    let before = app.session.document.body(block).unwrap().bbox();
    run_app(&mut app, AppAction::MotionStudy);
    h.settle(&mut app, 4);
    assert!(app.motion_study.is_some(), "{}", app.status);
    assert_top_right(&app, rect(&h, "motion_study"), "Motion Study");
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.motion_study.is_none());
    let after = app.session.document.body(block).unwrap().bbox();
    assert!(
        (after.min - before.min).length() < 1e-9,
        "the design is put back"
    );
    run_named(&mut app, "assemble.drive");
    h.settle(&mut app, 4);
    assert!(
        matches!(app.dialog, Some(Dialog::CommandForm { .. })),
        "{}",
        app.status
    );
    assert_top_right(&app, rect(&h, "command_form"), "Drive Joints");
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.dialog.is_none());
}

/// Two or more windows at once stand in columns, the first at the top
/// right, none covering another; Esc closes the newest first, each as its
/// Cancel does (the tool dialog last: Cancelled, nothing made).
#[test]
fn windows_open_together_stand_in_a_column_and_esc_closes_the_newest() {
    let (mut h, mut app) = new_app(1.0);
    with_a_body(&mut app);
    let features = app.session.document.features().len();
    run_named(&mut app, "model.fillet");
    h.settle(&mut app, 2);
    run_named(&mut app, "script.run");
    h.settle(&mut app, 2);
    run_app(&mut app, AppAction::Measure);
    h.settle(&mut app, 4);
    assert_eq!(
        app.dock.slots(),
        vec![Slot::Dialog, Slot::Scripts, Slot::Measure]
    );
    let ids = ["feature_dialog", "script_window", "measure_window"];
    let rects: Vec<Rect> = ids.iter().map(|id| rect(&h, id)).collect();
    assert_top_right(&app, rects[0], "the tool dialog");
    for (i, r) in rects.iter().enumerate() {
        assert!(app.viewport_rect.contains_rect(*r), "{}: {r:?}", ids[i]);
        for (j, o) in rects.iter().enumerate().skip(i + 1) {
            assert!(
                !r.intersects(*o),
                "{} {r:?} covers {} {o:?}",
                ids[i],
                ids[j]
            );
        }
    }
    // Esc: Measure, then Scripts, then the Fillet dialog.
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.measure.is_none() && app.script_window.is_some() && app.dialog.is_some());
    // The others stay where they were.
    assert!((rect(&h, "script_window").top() - rects[1].top()).abs() < EPS);
    assert!((rect(&h, "feature_dialog").top() - rects[0].top()).abs() < EPS);
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.script_window.is_none() && app.dialog.is_some());
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.dialog.is_none());
    assert_eq!(app.status, "Cancelled");
    assert_eq!(app.session.document.features().len(), features);
    // Nothing open: Esc clears the selection, as before.
    app.session.selection.bodies = app.session.document.bodies().keys().copied().collect();
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.session.selection.bodies.is_empty());
}

/// When the column reaches the bottom of the viewport the next window
/// starts a column of its own to the left; still nothing overlaps.
#[test]
fn a_full_column_continues_to_its_left() {
    // Wide enough for a third column, so nothing has to overlap.
    let (mut h, mut app) = crate::headless::app(egui::vec2(1920.0, 1080.0), 1.0);
    with_a_body(&mut app);
    let opened: [(&str, fn(&mut CadApp)); 5] = [
        ("script_window", |a| run_named(a, "script.run")),
        ("feature_stats", |a| run_app(a, AppAction::FeatureStats)),
        ("configurations", |a| run_app(a, AppAction::Configurations)),
        ("selection_priority", |a| {
            run_app(a, AppAction::SelectionPriority)
        }),
        ("selection_filters", |a| {
            run_app(a, AppAction::SelectionFilters)
        }),
    ];
    for (_, open) in opened {
        open(&mut app);
        h.settle(&mut app, 3);
    }
    h.settle(&mut app, 3);
    let rects: Vec<(&str, Rect)> = opened.iter().map(|(id, _)| (*id, rect(&h, id))).collect();
    let right = app.viewport_rect.right() - VIEWPORT_MARGIN;
    assert!(
        rects.iter().any(|(_, r)| r.right() < right - 100.0),
        "a second column: {rects:?}"
    );
    for (i, (a, r)) in rects.iter().enumerate() {
        assert!(
            app.viewport_rect.contains_rect(*r),
            "{a}: {r:?} {:?}",
            app.viewport_rect
        );
        for (b, o) in rects.iter().skip(i + 1) {
            assert!(!r.intersects(*o), "{a} {r:?} covers {b} {o:?}");
        }
    }
}

/// A sketch dialog (here the Rectangular Pattern) stands in the column
/// too; Esc with it opened last goes to the sketch tool as before, and the
/// next Esc closes the window opened before it.
#[test]
fn esc_on_a_sketch_dialog_goes_to_its_tool() {
    let (mut h, mut app) = new_app(1.0);
    crate::headless::enter_sketch(&mut h, &mut app);
    app.run("sketch.circle", json!({"center": [40, 40], "radius": 5}))
        .unwrap();
    run_named(&mut app, "script.run");
    h.settle(&mut app, 2);
    app.session.selection.sketch_entities = app
        .sketch_ref()
        .unwrap()
        .entities
        .keys()
        .copied()
        .filter(|e| !app.sketch_ref().unwrap().is_reference(*e))
        .collect();
    app.sketch
        .set_tool(crate::sketch_mode::SketchTool::RectangularPattern);
    h.settle(&mut app, 4);
    assert!(app.sketch.modify.pattern.is_some(), "the pattern dialog");
    let (scripts, pattern) = (rect(&h, "script_window"), rect(&h, "sketch_pattern_dialog"));
    assert!(!scripts.intersects(pattern), "{scripts:?} {pattern:?}");
    // Under it, or in the next column when there is no room below.
    assert!(scripts.bottom() <= pattern.top() || pattern.right() <= scripts.left());
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.sketch.modify.pattern.is_none(), "the tool took the Esc");
    assert!(app.script_window.is_some());
    assert!(app.session.active_sketch.is_some(), "still in the sketch");
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.script_window.is_none());
    assert!(app.session.active_sketch.is_some());
}

/// The centred windows stay centred and Esc closes them too: Preferences
/// (it did not) and Document settings.
#[test]
fn esc_closes_the_centred_windows() {
    let (mut h, mut app) = new_app(1.0);
    run_app(&mut app, AppAction::Preferences);
    h.settle(&mut app, 3);
    assert!(matches!(app.dialog, Some(Dialog::Preferences { .. })));
    key(&mut h, &mut app, egui::Key::Escape);
    assert!(app.dialog.is_none(), "{:?}", app.dialog);
    run_named(&mut app, "document.settings");
    h.settle(&mut app, 3);
    assert!(shown(&h, "document_settings"));
    key(&mut h, &mut app, egui::Key::Escape);
    h.settle(&mut app, 2);
    assert!(!shown(&h, "document_settings"));
}

// ---------------------------------------------------------------------
// Glyphs
// ---------------------------------------------------------------------

/// Is `c` in the fonts egui draws text with? The application installs no
/// fonts of its own (`main` and the headless harness both run on egui's
/// defaults): proportional text is Ubuntu Light with Noto Emoji and the
/// emoji icon font behind it; monospace puts Hack in front of the same.
fn covered(c: char) -> bool {
    use skrifa::MetadataProvider;
    if c.is_ascii() {
        return true;
    }
    [
        epaint_default_fonts::UBUNTU_LIGHT,
        epaint_default_fonts::NOTO_EMOJI_REGULAR,
        epaint_default_fonts::EMOJI_ICON,
    ]
    .iter()
    .any(|data| skrifa::FontRef::new(data).is_ok_and(|f| f.charmap().map(c).is_some()))
}

/// The characters of the string and character literals of `src` (comments
/// and the test module at its end left out), escapes decoded.
fn literal_chars(src: &str) -> Vec<char> {
    let src = src.split("#[cfg(test)]\nmod tests").next().unwrap_or(src);
    let cs: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        match cs[i] {
            '/' if cs.get(i + 1) == Some(&'/') => {
                while i < cs.len() && cs[i] != '\n' {
                    i += 1;
                }
            }
            '"' => {
                i += 1;
                while i < cs.len() && cs[i] != '"' {
                    if cs[i] == '\\' {
                        if cs.get(i + 1) == Some(&'u') {
                            let end = (i..cs.len()).find(|&k| cs[k] == '}').unwrap_or(i);
                            let hex: String = cs[i + 3..end].iter().collect();
                            if let Some(c) =
                                u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                            {
                                out.push(c);
                            }
                            i = end;
                        } else {
                            i += 1;
                        }
                    } else {
                        out.push(cs[i]);
                    }
                    i += 1;
                }
            }
            '\'' if cs.get(i + 2) == Some(&'\'') && !cs[i + 1].is_ascii() => {
                out.push(cs[i + 1]);
                i += 2;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Every character the application's strings hold is in the fonts: none
/// is drawn as an empty box (✕ ✎ ✓ ✗ → ● ↑ ↓ were, in Parameters,
/// Scripts, the sketch Pattern and dimension boxes, the Configurations
/// window and the command search).
#[test]
fn every_character_in_the_ui_strings_is_in_the_fonts() {
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, char)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() {
                if name != "tests" {
                    walk(&p, out);
                }
            } else if name.ends_with(".rs") && !name.contains("test") {
                let src = std::fs::read_to_string(&p).unwrap();
                for c in literal_chars(&src) {
                    if !covered(c) {
                        out.push((p.display().to_string(), c));
                    }
                }
            }
        }
    }
    let mut missing = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut missing,
    );
    assert!(
        missing.is_empty(),
        "drawn as boxes: {:?}",
        missing
            .iter()
            .map(|(f, c)| format!("{c} (U+{:04X}) in {f}", *c as u32))
            .collect::<Vec<_>>()
    );
}

/// What the Parameters, Scripts, sketch Pattern and Configurations windows
/// paint, rows and results included, is in the fonts.
#[test]
fn the_windows_paint_no_missing_glyphs() {
    let check = |h: &mut Headless, app: &mut CadApp, what: &str| {
        h.settle(app, 3);
        for t in h.app_texts_with(app, vec![]) {
            for c in t.text.chars() {
                assert!(
                    covered(c),
                    "{what}: {c} (U+{:04X}) in {:?}",
                    c as u32,
                    t.text
                );
            }
        }
    };
    let (mut h, mut app) = new_app(1.0);
    app.run("parameter.set", json!({"name": "W", "expression": "40 mm"}))
        .unwrap();
    run_named(&mut app, "app.parameters");
    check(&mut h, &mut app, "Parameters");
    app.dialog = None;
    // A script with a good step and a bad one.
    run_named(&mut app, "script.run");
    app.script_window.as_mut().unwrap().text =
        "model.box {\"corner\": [0, 0, 0], \"size\": [4, 4, 4]}\nmodel.cylinder {}\n".into();
    crate::script_ui::run(&mut app);
    let out = app.script_window.as_ref().unwrap().output.join("\n");
    assert!(out.contains("Box") && out.contains("step 2"), "{out}");
    check(&mut h, &mut app, "Scripts");
    app.script_window = None;
    run_app(&mut app, AppAction::Configurations);
    app.run("config.create", json!({"name": "Small"})).ok();
    check(&mut h, &mut app, "Configurations");
    app.config_window = None;
    run_app(&mut app, AppAction::FeatureStats);
    check(&mut h, &mut app, "Feature Statistics");
    app.show_feature_stats = false;
    crate::headless::enter_sketch(&mut h, &mut app);
    app.run("sketch.circle", json!({"center": [40, 40], "radius": 5}))
        .unwrap();
    app.sketch
        .set_tool(crate::sketch_mode::SketchTool::RectangularPattern);
    check(&mut h, &mut app, "Rectangular Pattern");
}

/// Pictures of the column (a tool dialog, Scripts and Measure) and of the
/// Parameters window, when `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_docked_windows() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let (mut h, mut app) = new_app(1.0);
    with_a_body(&mut app);
    run_named(&mut app, "model.fillet");
    h.settle(&mut app, 2);
    run_named(&mut app, "script.run");
    crate::script_ui::run(&mut app);
    h.settle(&mut app, 2);
    run_app(&mut app, AppAction::Measure);
    h.settle(&mut app, 30);
    h.app_frame(&mut app)
        .save_png(&dir.join("docked-column.png"), 1);
    let (mut h, mut app) = new_app(1.0);
    app.run("parameter.set", json!({"name": "W", "expression": "40 mm"}))
        .unwrap();
    run_named(&mut app, "app.parameters");
    h.settle(&mut app, 30);
    h.app_frame(&mut app)
        .save_png(&dir.join("docked-parameters.png"), 1);
}
