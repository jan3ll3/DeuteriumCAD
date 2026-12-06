//! Every entry of the FORM tab's CREATE, MODIFY, SYMMETRY and UTILITIES
//! menus driven in the headless application the way a user does it: a
//! selection that suits the tool, the ribbon entry, its dialog with the
//! picks filled in (or the tool running at once), Run; then the model
//! changed in one undo step, the status names the tool, undo puts it back
//! and redo brings it again (docs/audits/audit-form.md, the UI column).

use super::tests::{click_text, field, set_field};
use super::*;
use crate::headless::{Headless, new_app};
use crate::ui::{Action, run_action};
use crate::ui_design as d;
use std::collections::BTreeSet;

/// The command names of a menu's entries.
fn menu_names(menu: &'static [crate::ui::MenuEntry]) -> BTreeSet<&'static str> {
    d::menu_tools(menu)
        .iter()
        .map(|t| match t.action {
            Action::Command(n) => n,
            other => panic!("{} is not a command: {other:?}", t.name),
        })
        .collect()
}

/// The FORM entry that runs `name`.
fn entry(name: &str) -> &'static crate::ui::ToolEntry {
    [
        d::FORM_CREATE_MENU,
        d::FORM_MODIFY_MENU,
        d::FORM_SYMMETRY_MENU,
        d::FORM_UTILITIES_MENU,
    ]
    .into_iter()
    .flat_map(d::menu_tools)
    .find(|t| matches!(t.action, Action::Command(n) if n == name))
    .unwrap_or_else(|| panic!("no FORM entry runs {name}"))
}

/// The timeline as it stands (features and what they hold).
fn model(app: &CadApp) -> Vec<String> {
    app.session
        .document
        .features()
        .iter()
        .map(|f| format!("{} {:?}", f.name, f.kind))
        .collect()
}

/// The FORM environment with nothing made yet.
fn in_form() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    run_action(&mut app, d::CREATE_FORM.action);
    assert!(app.form.is_some());
    h.settle(&mut app, 1);
    (h, app)
}

/// Makes a shape with the command (not the ribbon: the dialogs are checked
/// on their own) and edits it.
fn shape(app: &mut CadApp, name: &str, args: Value) -> FeatureId {
    let r = app
        .run(name, args.clone())
        .unwrap_or_else(|e| panic!("{name} {args}: {e}"));
    after_command(app, name, &r);
    let id = FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
    set_feature(app, id);
    id
}

/// Picks these cage elements (and nothing else).
fn pick(app: &mut CadApp, elems: &[Elem]) {
    let st = app.form.as_mut().unwrap();
    st.selection = elems.iter().copied().collect();
    st.counts = None;
}

/// A picked edge (smaller vertex first, as the viewport picks it).
fn edge(a: u32, b: u32) -> Elem {
    Elem::Edge(a.min(b), a.max(b))
}

/// The vertex at `p` of the edited cage.
fn vertex_at(app: &CadApp, p: [f64; 3]) -> u32 {
    let (_, _, c) = cage(app).unwrap();
    c.positions
        .iter()
        .position(|q| (0..3).all(|k| (q[k] - p[k]).abs() < 1e-9))
        .unwrap_or_else(|| panic!("no vertex at {p:?}")) as u32
}

/// Drives the FORM entry for `name` with the picks as they are: its dialog
/// must open with `expect` filled in (no dialog when `expect` is `None`: the
/// tool runs at once), `set` fills the rest, Run. Then the model changed
/// in one undo step (`check` looks at what it did), the status names the
/// tool, undo puts the model back and redo brings the change again; it is
/// undone again for the next entry.
fn drive(
    h: &mut Headless,
    app: &mut CadApp,
    name: &str,
    expect: Option<&[(&str, String)]>,
    set: &[(&str, &str)],
    check: &dyn Fn(&CadApp),
) {
    let title = cad_api::find_command(name).unwrap().title;
    let depth = app.session.document.undo_depth();
    let before = model(app);
    run_action(app, entry(name).action);
    match expect {
        Some(expect) => {
            assert!(
                matches!(app.dialog, Some(Dialog::CommandForm { .. })),
                "{name} opened no dialog: {}",
                app.status
            );
            for (k, v) in expect {
                assert_eq!(&field(app, k), v, "{name}: field {k}");
            }
            for (k, v) in set {
                set_field(app, k, v);
            }
            h.settle(app, 2);
            click_text(h, app, "OK");
            if let Some(Dialog::CommandForm { error, .. }) = &app.dialog {
                panic!("{name}: the dialog stayed open: {error:?}");
            }
        }
        None => assert!(
            app.dialog.is_none(),
            "{name} opened a dialog; it should run at once"
        ),
    }
    assert_eq!(
        app.session.document.undo_depth(),
        depth + 1,
        "{name}: one undo step ({})",
        app.status
    );
    let after = model(app);
    assert_ne!(after, before, "{name} changed nothing ({})", app.status);
    check(app);
    assert!(
        app.status.starts_with(title),
        "{name}: the status says {:?}",
        app.status
    );
    app.run("document.undo", json!({})).unwrap();
    assert_eq!(model(app), before, "{name}: undo");
    app.run("document.redo", json!({})).unwrap();
    assert_eq!(model(app), after, "{name}: redo");
    app.run("document.undo", json!({})).unwrap();
    assert_eq!(app.session.document.undo_depth(), depth);
    h.settle(app, 1);
}

#[test]
fn every_form_create_entry_adds_its_shape_to_the_edited_form() {
    let (mut h, mut app) = new_app(1.0);
    // Sketches for the curve tools, made before entering FORM: an open
    // polyline, a line beside the y axis to revolve, a path for the sweep
    // and a second section above the first for the loft.
    let sketch = |app: &mut CadApp, plane: Value, lines: &[[[f64; 2]; 2]]| {
        let id = app.run("sketch.create", json!({"plane": plane})).unwrap()["sketch"]
            .as_u64()
            .unwrap() as u32;
        for [a, b] in lines {
            app.run("sketch.line", json!({"start": a, "end": b}))
                .unwrap();
        }
        app.run("sketch.finish", json!({})).unwrap();
        FeatureId(id)
    };
    let sk = sketch(
        &mut app,
        json!("XY"),
        &[[[0.0, 0.0], [20.0, 0.0]], [[20.0, 0.0], [20.0, 10.0]]],
    );
    let rv = sketch(&mut app, json!("XY"), &[[[10.0, 0.0], [10.0, 10.0]]]);
    let path = sketch(&mut app, json!("YZ"), &[[[0.0, 0.0], [0.0, 30.0]]]);
    let top = app
        .run("model.plane_offset", json!({"base": "XY", "distance": 15}))
        .unwrap()["feature"]["id"]
        .clone();
    let sk2 = sketch(
        &mut app,
        top,
        &[[[0.0, 0.0], [20.0, 5.0]], [[20.0, 5.0], [25.0, 10.0]]],
    );
    run_action(&mut app, d::CREATE_FORM.action);
    h.settle(&mut app, 1);
    let f = shape(&mut app, "form.box", json!({"size": [20, 20, 20]}));
    let form = f.0.to_string();
    let mut covered = BTreeSet::new();
    for name in menu_names(d::FORM_CREATE_MENU) {
        // The sketches the tool takes, selected in the browser.
        let sketches: Vec<FeatureId> = match name {
            "form.pipe" | "form.extrude" => vec![sk],
            "form.revolve" => vec![rv],
            "form.sweep" => vec![sk, path],
            "form.loft" => vec![sk, sk2],
            _ => vec![],
        };
        app.session.selection.clear();
        app.session.selection.features = sketches.clone();
        let mut expect = vec![("form", form.clone()), ("new", String::new())];
        let mut set: Vec<(&str, &str)> = vec![];
        match name {
            "form.pipe" | "form.extrude" | "form.revolve" => {
                expect.push(("sketch", sketches[0].0.to_string()));
            }
            "form.sweep" => {
                expect.push(("sketch", sk.0.to_string()));
                expect.push(("path", path.0.to_string()));
            }
            "form.loft" => expect.push(("sections", format!("{}, {}", sk.0, sk2.0))),
            "form.face" => set.push(("points", "40, 0, 0; 50, 0, 0; 50, 10, 0; 40, 10, 0")),
            _ => {}
        }
        let cages_before = match &app.session.document.feature(f).unwrap().kind {
            FeatureKind::Form(fm) => fm.cages.len(),
            _ => unreachable!(),
        };
        // Into the edited form: one more body there, no new feature.
        let features = app.session.document.features().len();
        drive(&mut h, &mut app, name, Some(&expect), &set, &|app| {
            let FeatureKind::Form(fm) = &app.session.document.feature(f).unwrap().kind else {
                unreachable!()
            };
            assert_eq!(fm.cages.len(), cages_before + 1, "{name}");
            assert_eq!(app.session.document.features().len(), features, "{name}");
            assert_eq!(app.form.as_ref().unwrap().feature, Some(f));
        });
        // Redone once inside `drive` and undone again: the form has its
        // cages as before.
        let FeatureKind::Form(fm) = &app.session.document.feature(f).unwrap().kind else {
            unreachable!()
        };
        assert_eq!(fm.cages.len(), cages_before, "{name}");
        covered.insert(name);
    }
    assert_eq!(covered, menu_names(d::FORM_CREATE_MENU));
    // Each shape went into the edited form: run Box once more and look.
    run_action(&mut app, d::FORM_BOX.action);
    set_field(&mut app, "center", "60, 0, 0");
    h.settle(&mut app, 2);
    click_text(&mut h, &mut app, "OK");
    let FeatureKind::Form(fm) = &app.session.document.feature(f).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(fm.cages.len(), 2);
    assert_eq!(app.form.as_ref().unwrap().body, 1, "the new body is edited");
}

#[test]
fn every_form_modify_entry_runs_on_the_picks() {
    let (mut h, mut app) = in_form();
    // A target slab for Pull and Match, outside the form.
    app.run(
        "model.box",
        json!({"corner": [-30, -30, 30], "size": [60, 60, 2]}),
    )
    .unwrap();
    let slab = *app.session.document.bodies().keys().next().unwrap();
    // The forms the tools work on: a box, a strip of three faces, a sheet
    // cut in two along its middle, a box with a face missing and a tube
    // with a gap.
    let bx = shape(&mut app, "form.box", json!({"size": [20, 20, 20]}));
    let strip = shape(
        &mut app,
        "form.plane",
        json!({"length": 30, "width": 10, "faces_x": 3, "faces_y": 1, "center": [0, 60, 0], "new": true}),
    );
    let halves = shape(
        &mut app,
        "form.plane",
        json!({"faces_x": 2, "faces_y": 1, "center": [0, -60, 0], "new": true}),
    );
    let (_, _, c) = cage(&app).unwrap();
    let mid: Vec<u32> = (0..c.positions.len() as u32)
        .filter(|v| c.positions[*v as usize][0].abs() < 1e-9)
        .collect();
    app.run(
        "form.unweld",
        json!({"form": halves.0, "edges": [[mid[0], mid[1]]]}),
    )
    .unwrap();
    let holed = shape(
        &mut app,
        "form.box",
        json!({"size": [20, 20, 20], "center": [60, 0, 0], "new": true}),
    );
    app.run("form.delete", json!({"form": holed.0, "faces": [0]}))
        .unwrap();
    let tube = shape(
        &mut app,
        "form.cylinder",
        json!({"diameter": 10, "height": 30, "faces_height": 3, "center": [-60, 0, 0], "new": true}),
    );
    let (_, _, c) = cage(&app).unwrap();
    let gap: Vec<u32> = (0..c.quads.len() as u32)
        .filter(|q| {
            c.quads[*q as usize]
                .iter()
                .all(|v| (9.0..21.0).contains(&c.positions[*v as usize][2]))
        })
        .collect();
    assert_eq!(gap.len(), 8);
    app.run("form.delete", json!({"form": tube.0, "faces": gap}))
        .unwrap();
    let mut covered = BTreeSet::new();
    for name in menu_names(d::FORM_MODIFY_MENU) {
        let form = match name {
            "form.weld" => strip,
            "form.merge_edge" | "form.unweld" => halves,
            "form.thicken" => strip,
            "form.fill_hole" => holed,
            "form.bridge" => tube,
            _ => bx,
        };
        set_feature(&mut app, form);
        app.session.selection.clear();
        let (_, _, c) = cage(&app).unwrap();
        let q0 = c.quads[0];
        let e0 = edge(q0[0], q0[1]);
        let e0s = format!("{}-{}", q0[0].min(q0[1]), q0[0].max(q0[1]));
        let ids = |f: &FeatureId| f.0.to_string();
        let base = vec![("form", ids(&form)), ("body", "0".to_string())];
        match name {
            "form.edit" => {
                // The Edit Form window: a move of the picked corner, Apply.
                let v = vertex_at(&app, [10.0, -10.0, 10.0]);
                pick(&mut app, &[Elem::Vertex(v)]);
                let depth = app.session.document.undo_depth();
                let before = cage(&app).unwrap().2;
                run_action(&mut app, entry(name).action);
                app.edit_form.as_mut().expect("the window").translate = [0.0, 0.0, 3.0];
                h.settle(&mut app, 2);
                click_text(&mut h, &mut app, "Apply");
                let after = cage(&app).unwrap().2;
                assert_eq!(after.positions[v as usize], [10.0, -10.0, 13.0]);
                assert_eq!(app.session.document.undo_depth(), depth + 1);
                assert!(app.status.starts_with("Edit Form"), "{}", app.status);
                app.run("document.undo", json!({})).unwrap();
                assert_eq!(cage(&app).unwrap().2, before);
                app.edit_form = None;
            }
            "form.insert_edge" | "form.insert_point" | "form.bevel" | "form.slide" => {
                pick(&mut app, &[e0]);
                let mut expect = base.clone();
                expect.push(("edges", e0s.clone()));
                drive(&mut h, &mut app, name, Some(&expect), &[], &|_| {});
            }
            "form.subdivide" => {
                pick(&mut app, &[]);
                let mut expect = base.clone();
                expect.push(("faces", String::new()));
                drive(
                    &mut h,
                    &mut app,
                    name,
                    Some(&expect),
                    &[("levels", "1")],
                    &|app| {
                        assert_eq!(cage(app).unwrap().2.quads.len(), 96, "every face in four");
                    },
                );
            }
            "form.merge_edge" => {
                // The two halves meet along the cut: Merge Edge with no picks
                // welds the open-edge vertices within its tolerance.
                pick(&mut app, &[]);
                let mut expect = base.clone();
                expect.push(("vertices", String::new()));
                drive(
                    &mut h,
                    &mut app,
                    name,
                    Some(&expect),
                    &[("tolerance", "0.01")],
                    &|app| assert_eq!(cage(app).unwrap().2.positions.len(), 6, "joined"),
                );
            }
            "form.weld" => {
                // The first two vertices of the strip, to the second.
                pick(&mut app, &[Elem::Vertex(0), Elem::Vertex(1)]);
                let mut expect = base.clone();
                expect.push(("vertices", "0, 1".into()));
                drive(
                    &mut h,
                    &mut app,
                    name,
                    Some(&expect),
                    &[("mode", "to_second")],
                    &|app| {
                        let c = cage(app).unwrap().2;
                        assert_eq!(c.quads.len(), 2, "the end face collapsed");
                        let onto =
                            |p: &[f64; 3]| (p[0] + 5.0).abs() < 1e-9 && (p[1] - 55.0).abs() < 1e-9;
                        assert!(c.positions.iter().any(onto), "onto the second");
                    },
                );
            }
            "form.bridge" => {
                // A vertex on each opening (and a face picked too: Bridge's
                // `faces` is how many faces go across, not face numbers).
                let a = ring_vertex(&app, 10.0);
                let b = ring_vertex(&app, 20.0);
                pick(&mut app, &[Elem::Vertex(a), Elem::Vertex(b), Elem::Face(0)]);
                let mut expect = base.clone();
                expect.push(("vertices", format!("{}, {}", a.min(b), a.max(b))));
                expect.push(("faces", String::new()));
                drive(
                    &mut h,
                    &mut app,
                    name,
                    Some(&expect),
                    &[("faces", "2")],
                    &|app| {
                        // Two rows of eight faces across the gap.
                        assert_eq!(cage(app).unwrap().2.quads.len(), 16 + 16);
                    },
                );
            }
            "form.pull" | "form.match" => {
                let v = vertex_at(&app, [10.0, -10.0, 10.0]);
                pick(&mut app, &[Elem::Vertex(v)]);
                app.session.selection.bodies = vec![slab];
                let mut expect = base.clone();
                expect.push(("vertices", v.to_string()));
                expect.push(("target", cad_api::body_id_to_string(slab)));
                drive(&mut h, &mut app, name, Some(&expect), &[], &|_| {});
            }
            "form.flatten" | "form.interpolate" => {
                // Three corners of the top and one of the bottom: not flat.
                let vs = [
                    vertex_at(&app, [10.0, -10.0, 10.0]),
                    vertex_at(&app, [10.0, 10.0, 10.0]),
                    vertex_at(&app, [-10.0, 10.0, 10.0]),
                    vertex_at(&app, [-10.0, -10.0, -10.0]),
                ];
                pick(&mut app, &vs.map(Elem::Vertex));
                let mut sorted = vs.to_vec();
                sorted.sort_unstable();
                let list = sorted
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut expect = base.clone();
                expect.push(("vertices", list));
                drive(&mut h, &mut app, name, Some(&expect), &[], &|_| {});
            }
            "form.thicken" => {
                pick(&mut app, &[]);
                drive(
                    &mut h,
                    &mut app,
                    name,
                    Some(&base),
                    &[("thickness", "1.5")],
                    &|app| {
                        let (id, _, _) = cage(app).unwrap();
                        let b = app.session.document.result(id).unwrap().created[0].0;
                        assert!(!app.session.document.body(b).unwrap().is_sheet(), "a solid");
                    },
                );
            }
            "form.fill_hole" => {
                pick(&mut app, &[]);
                drive(&mut h, &mut app, name, None, &[], &|_| {});
            }
            "form.erase_fill" => {
                // The middle of the top face: a vertex inside the form.
                let v = vertex_at(&app, [0.0, 0.0, 10.0]);
                pick(&mut app, &[Elem::Vertex(v)]);
                drive(&mut h, &mut app, name, None, &[], &|_| {});
            }
            "form.unweld" => {
                // The halves are welded again first (the undo of Merge Edge
                // left them apart): cut along the shared edge once more.
                app.run(
                    "form.merge_edge",
                    json!({"form": halves.0, "tolerance": 0.01}),
                )
                .unwrap();
                let (_, _, c) = cage(&app).unwrap();
                let mid: Vec<u32> = (0..c.positions.len() as u32)
                    .filter(|v| c.positions[*v as usize][0].abs() < 1e-9)
                    .collect();
                assert_eq!(mid.len(), 2);
                pick(&mut app, &[edge(mid[0], mid[1])]);
                drive(&mut h, &mut app, name, None, &[], &|_| {});
            }
            "form.crease" | "form.delete" => {
                pick(
                    &mut app,
                    &[if name == "form.delete" {
                        Elem::Face(0)
                    } else {
                        e0
                    }],
                );
                drive(&mut h, &mut app, name, None, &[], &|_| {});
            }
            "form.uncrease" => {
                app.run(
                    "form.crease",
                    json!({"form": bx.0, "edges": [[q0[0], q0[1]]]}),
                )
                .unwrap();
                pick(&mut app, &[e0]);
                drive(&mut h, &mut app, name, None, &[], &|_| {});
            }
            "form.freeze" => {
                pick(&mut app, &[Elem::Vertex(0)]);
                drive(&mut h, &mut app, name, None, &[], &|_| {});
            }
            "form.unfreeze" => {
                app.run("form.freeze", json!({"form": bx.0, "vertices": [0]}))
                    .unwrap();
                pick(&mut app, &[Elem::Vertex(0)]);
                drive(&mut h, &mut app, name, None, &[], &|_| {});
            }
            other => panic!("{other}: no step for it"),
        }
        covered.insert(name);
    }
    assert_eq!(covered, menu_names(d::FORM_MODIFY_MENU));
}

/// The vertex of the edited tube's ring at height `z` on the side toward
/// +x (the tube stands on (-60, 0, 0)).
fn ring_vertex(app: &CadApp, z: f64) -> u32 {
    let (_, _, c) = cage(app).unwrap();
    (0..c.positions.len() as u32)
        .find(|v| {
            let p = c.positions[*v as usize];
            (p[2] - z).abs() < 1e-9 && p[1].abs() < 1e-9 && p[0] > -60.0
        })
        .unwrap_or_else(|| panic!("no ring vertex at z = {z}"))
}

#[test]
fn every_form_symmetry_entry_sets_or_clears_the_symmetry() {
    let (mut h, mut app) = in_form();
    let bx = shape(&mut app, "form.box", json!({"size": [20, 20, 20]}));
    // Beside the YZ plane, and in one quarter about z: for the duplicates.
    let half = shape(
        &mut app,
        "form.plane",
        json!({"length": 20, "width": 10, "center": [15, 0, 30], "new": true}),
    );
    let quarter = shape(
        &mut app,
        "form.plane",
        json!({"length": 10, "width": 10, "faces_x": 1, "faces_y": 1, "center": [10, 10, 60], "new": true}),
    );
    let symmetry = |app: &CadApp, f: FeatureId| match &app.session.document.feature(f).unwrap().kind
    {
        FeatureKind::Form(fm) => fm.cages[0].symmetry.clone(),
        _ => unreachable!(),
    };
    let mut covered = BTreeSet::new();
    for name in menu_names(d::FORM_SYMMETRY_MENU) {
        let form = match name {
            "form.mirror_duplicate" => half,
            "form.circular_duplicate" => quarter,
            _ => bx,
        };
        set_feature(&mut app, form);
        pick(&mut app, &[]);
        let base = vec![("form", form.0.to_string()), ("body", "0".to_string())];
        match name {
            "form.mirror_internal" | "form.mirror_duplicate" => {
                let mut expect = base.clone();
                expect.push(("plane", "YZ".into()));
                drive(&mut h, &mut app, name, Some(&expect), &[], &|app| {
                    assert!(matches!(
                        cage(app).unwrap().2.symmetry,
                        Some(cad_doc::FormSymmetry::Mirror { .. })
                    ));
                });
            }
            "form.circular_internal" | "form.circular_duplicate" => {
                drive(
                    &mut h,
                    &mut app,
                    name,
                    Some(&base),
                    &[("count", "4")],
                    &|app| {
                        let c = cage(app).unwrap().2;
                        match &c.symmetry {
                            Some(cad_doc::FormSymmetry::Circular { count, .. }) => {
                                assert_eq!(*count, 4)
                            }
                            other => panic!("{other:?}"),
                        }
                    },
                );
            }
            "form.clear_symmetry" | "form.isolate_symmetry" => {
                app.run("form.mirror_internal", json!({"form": bx.0}))
                    .unwrap();
                assert!(symmetry(&app, bx).is_some());
                drive(&mut h, &mut app, name, None, &[], &|app| {
                    assert!(cage(app).unwrap().2.symmetry.is_none());
                });
                // The mirror made for it goes again.
                app.run("document.undo", json!({})).unwrap();
                assert!(symmetry(&app, bx).is_none());
            }
            other => panic!("{other}: no step for it"),
        }
        covered.insert(name);
    }
    assert_eq!(covered, menu_names(d::FORM_SYMMETRY_MENU));
    // Isolate says what it did (the whole body's symmetry).
    run_action(&mut app, entry("form.isolate_symmetry").action);
    assert!(
        app.status.contains("symmetry removed from this body"),
        "{}",
        app.status
    );
    assert!(symmetry(&app, bx).is_none());
}

#[test]
fn every_form_utilities_entry_works_from_the_ribbon() {
    let (mut h, mut app) = in_form();
    let bx = shape(&mut app, "form.box", json!({"size": [20, 20, 20]}));
    let mut covered = BTreeSet::new();
    for name in menu_names(d::FORM_UTILITIES_MENU) {
        set_feature(&mut app, bx);
        pick(&mut app, &[]);
        app.session.selection.clear();
        match name {
            "form.display_mode" => {
                // A display setting: no undo step, the next mode.
                let depth = app.session.document.undo_depth();
                run_action(&mut app, entry(name).action);
                assert_eq!(app.form.as_ref().unwrap().display, FormDisplay::Smooth);
                assert!(app.status.contains("Smooth Display"), "{}", app.status);
                assert_eq!(app.session.document.undo_depth(), depth);
            }
            "form.performance" => {
                let depth = app.session.document.undo_depth();
                run_action(&mut app, entry(name).action);
                assert!(app.form.as_ref().unwrap().fast);
                assert!(app.status.contains("Better Performance"), "{}", app.status);
                run_action(&mut app, entry(name).action);
                assert!(!app.form.as_ref().unwrap().fast);
                assert_eq!(app.session.document.undo_depth(), depth);
            }
            "form.repair" => {
                // A face turned the wrong way: the form no longer
                // regenerates until Repair turns it back.
                app.session
                    .document
                    .edit_feature(bx, |f| {
                        if let FeatureKind::Form(fm) = &mut f.kind {
                            let q = fm.cages[0].quads[0];
                            fm.cages[0].quads[0] = [q[0], q[3], q[2], q[1]];
                        }
                    })
                    .unwrap();
                app.session.regenerate();
                assert_eq!(
                    app.session.document.status(bx),
                    cad_doc::FeatureStatus::Error
                );
                drive(&mut h, &mut app, name, None, &[], &|_| {});
                app.run("document.redo", json!({})).unwrap();
                assert_eq!(app.session.document.status(bx), cad_doc::FeatureStatus::Ok);
                app.run("document.undo", json!({})).unwrap();
                app.run("document.undo", json!({})).unwrap();
            }
            "form.make_uniform" => {
                app.run(
                    "form.edit",
                    json!({"form": bx.0, "vertices": [0], "translate": [4, 3, 0]}),
                )
                .unwrap();
                let base = vec![("form", bx.0.to_string()), ("body", "0".to_string())];
                drive(
                    &mut h,
                    &mut app,
                    name,
                    Some(&base),
                    &[("iterations", "3")],
                    &|_| {},
                );
            }
            "form.convert" => {
                // The edited form into a Base Feature.
                let n = app.session.document.features().len();
                drive(&mut h, &mut app, name, None, &[], &|app| {
                    // The Base Feature, and a Remove of the form's body.
                    let doc = &app.session.document;
                    assert_eq!(doc.features().len(), n + 2);
                    assert!(app.status.contains("Base Feature"), "{}", app.status);
                });
                // A closed mesh body selected: a new form made from it.
                let stl = crate::mesh_view_tests::cube_stl();
                let r = app
                    .run("io.import", json!({"path": stl.to_string_lossy()}))
                    .unwrap();
                let mesh = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
                app.session.selection.bodies = vec![mesh];
                let n = app.session.document.features().len();
                run_action(&mut app, entry(name).action);
                assert!(app.status.contains("the mesh is a form"), "{}", app.status);
                assert_eq!(app.session.document.features().len(), n + 1);
                let edited = app.form.as_ref().unwrap().feature.unwrap();
                assert_ne!(edited, bx, "the new form is the one edited");
                assert!(cage(&app).unwrap().2.quads.len() >= 6);
                let _ = std::fs::remove_file(stl);
            }
            other => panic!("{other}: no step for it"),
        }
        covered.insert(name);
    }
    assert_eq!(covered, menu_names(d::FORM_UTILITIES_MENU));
}
