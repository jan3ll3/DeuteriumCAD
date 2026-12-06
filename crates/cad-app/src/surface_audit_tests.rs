//! Audit of the SURFACE tab in the real application, headless
//! (`docs/audits/audit-surface.md`): every CREATE and MODIFY entry of the
//! tab on a scene of surface bodies, with the selection it needs: the
//! entry opens its feature dialog with the right fields, the feature
//! works and leaves valid bodies, Cancel leaves nothing, OK then one undo
//! removes it, and without a usable selection the status line says what
//! to select.

use crate::app::CadApp;
use crate::dialogs::Dialog;
use crate::headless::{Headless, new_app};
use crate::ui::{ToolEntry, run_action};
use crate::ui_design as d;
use cad_api::{EdgeRef, parse_body_id};
use cad_doc::{BodyId, FeatureId, FeatureStatus};
use cad_math::DVec3;
use serde_json::{Value, json};
use std::f64::consts::PI;

struct Scene {
    h: Headless,
    app: CadApp,
    /// A 10 × 6 sheet on XY with a hole of radius 1 at (5, 3).
    plate: BodyId,
    /// An open tube: a 10 × 6 rectangle at x 20..30 extruded 4.
    tube: BodyId,
    /// A 5 mm box at (40, 0, 0).
    bx: BodyId,
    /// A box over the plate's first 3 mm.
    cutter: BodyId,
    /// An unused sketch of open lines (y -20..-15).
    open: u32,
    /// The plate's sketch.
    plate_sketch: u32,
    /// Loft sections: circles r 3 and r 2, 10 apart, at (60, 0).
    c0: u32,
    c1: u32,
    /// Sweep: a circle r 1 at the origin and a path up Z.
    profile: u32,
    path: u32,
}

fn body(r: &Value) -> BodyId {
    parse_body_id(&r["feature"]["created"][0]).unwrap()
}

fn sketch_with(app: &mut CadApp, plane: Value, cmds: &[(&str, Value)]) -> u32 {
    let sk = app.run("sketch.create", json!({"plane": plane})).unwrap()["sketch"]
        .as_u64()
        .unwrap() as u32;
    for (name, args) in cmds {
        app.run(name, args.clone()).unwrap();
    }
    app.run("sketch.finish", json!({})).unwrap();
    sk
}

fn scene() -> Scene {
    let (mut h, mut app) = new_app(1.0);
    let plate_sketch = sketch_with(
        &mut app,
        json!("XY"),
        &[
            (
                "sketch.rectangle",
                json!({"corner1": [0, 0], "corner2": [10, 6]}),
            ),
            ("sketch.circle", json!({"center": [5, 3], "radius": 1})),
        ],
    );
    let plate = body(
        &app.run(
            "surface.patch",
            json!({"sketch": plate_sketch, "profiles": [[0.5, 0.5]]}),
        )
        .unwrap(),
    );
    let ts = sketch_with(
        &mut app,
        json!("XY"),
        &[(
            "sketch.rectangle",
            json!({"corner1": [20, 0], "corner2": [30, 6]}),
        )],
    );
    let tube = body(
        &app.run("surface.extrude", json!({"sketch": ts, "distance": 4}))
            .unwrap(),
    );
    let bx = body(
        &app.run(
            "model.box",
            json!({"corner": [40, 0, 0], "size": [5, 5, 5]}),
        )
        .unwrap(),
    );
    let cutter = body(
        &app.run(
            "model.box",
            json!({"corner": [0, -1, -1], "size": [3, 8, 2]}),
        )
        .unwrap(),
    );
    let open = sketch_with(
        &mut app,
        json!("XY"),
        &[(
            "sketch.polyline",
            json!({"points": [[0, -20], [10, -20], [10, -15]]}),
        )],
    );
    let c0 = sketch_with(
        &mut app,
        json!("XY"),
        &[("sketch.circle", json!({"center": [60, 0], "radius": 3}))],
    );
    let pl = app
        .run("model.plane_offset", json!({"base": "XY", "distance": 10}))
        .unwrap()["feature"]["id"]
        .as_u64()
        .unwrap();
    let c1 = sketch_with(
        &mut app,
        json!(pl.to_string()),
        &[("sketch.circle", json!({"center": [60, 0], "radius": 2}))],
    );
    let profile = sketch_with(
        &mut app,
        json!("XY"),
        &[("sketch.circle", json!({"center": [0, 0], "radius": 1}))],
    );
    let path = sketch_with(
        &mut app,
        json!("YZ"),
        &[("sketch.line", json!({"start": [0, 0], "end": [0, 20]}))],
    );
    app.session.selection.clear();
    h.settle(&mut app, 3);
    for f in app.session.document.features() {
        assert_ne!(
            app.session.document.status(f.id),
            FeatureStatus::Error,
            "scene: {}",
            f.name
        );
    }
    Scene {
        h,
        app,
        plate,
        tube,
        bx,
        cutter,
        open,
        plate_sketch,
        c0,
        c1,
        profile,
        path,
    }
}

/// The name of the edge of `b` whose midpoint is nearest `p`.
fn edge(app: &CadApp, b: BodyId, p: DVec3) -> EdgeRef {
    let body = app.session.document.body(b).unwrap();
    let (_, e) = body
        .edges
        .iter()
        .min_by(|(_, x), (_, y)| {
            let m = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(p);
            m(x).total_cmp(&m(y))
        })
        .unwrap();
    EdgeRef {
        body: b,
        name: e.name,
    }
}

fn props(app: &CadApp, b: BodyId) -> (bool, f64, f64) {
    let body = app.session.document.body(b).unwrap();
    assert!(cad_brep::validate::validate(body).is_empty());
    let mp = cad_brep::mass_props(&cad_brep::tessellate(body, &Default::default()));
    (body.is_sheet(), mp.area, mp.volume)
}

/// Every body of the document with its kind, area and volume.
fn bodies(app: &CadApp) -> Vec<(BodyId, bool, f64, f64)> {
    let mut out: Vec<(BodyId, bool, f64, f64)> = app
        .session
        .document
        .bodies()
        .keys()
        .map(|b| {
            let (sheet, a, v) = props(app, *b);
            (*b, sheet, a, v)
        })
        .collect();
    out.sort_by_key(|(b, ..)| *b);
    out
}

fn same(a: &[(BodyId, bool, f64, f64)], b: &[(BodyId, bool, f64, f64)]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.0 == y.0 && x.1 == y.1 && (x.2 - y.2).abs() < 1e-6 && (x.3 - y.3).abs() < 1e-6
        })
}

/// What an entry must do with a selection.
struct Case {
    entry: &'static ToolEntry,
    select: fn(&mut Scene),
    /// Dialog field keys, in order.
    fields: &'static [&'static str],
    /// The result: checked with the dialog open.
    check: fn(&Scene, FeatureId),
}

fn select_bodies(s: &mut Scene, b: &[BodyId]) {
    s.app.session.selection.clear();
    s.app.session.selection.bodies = b.to_vec();
}

fn select_sketches(s: &mut Scene, f: &[u32]) {
    s.app.session.selection.clear();
    s.app.session.selection.features = f.iter().map(|f| FeatureId(*f)).collect();
}

fn created(s: &Scene, id: FeatureId) -> Vec<BodyId> {
    s.app
        .session
        .document
        .result(id)
        .map(|r| r.created.iter().map(|(b, _)| *b).collect())
        .unwrap_or_default()
}

fn near(a: f64, b: f64, rel: f64) -> bool {
    (a - b).abs() <= rel * b.abs()
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            entry: &d::SURFACE_EXTRUDE,
            select: |s| {
                let o = s.open;
                select_sketches(s, &[o])
            },
            fields: &["distance", "direction"],
            check: |s, id| {
                let c = created(s, id);
                assert_eq!(c.len(), 1);
                let (sheet, a, _) = props(&s.app, c[0]);
                assert!(sheet && near(a, 150.0, 1e-9), "{a}");
            },
        },
        Case {
            entry: &d::SURFACE_REVOLVE,
            select: |s| {
                let o = s.open;
                select_sketches(s, &[o])
            },
            fields: &["angle", "axis_origin", "axis_dir"],
            check: |s, id| {
                let (sheet, a, _) = props(&s.app, created(s, id)[0]);
                // About the sketch's Y axis: a disc of r 10 and a cylinder
                // band r 10 × 5.
                assert!(
                    sheet && near(a, PI * 100.0 + 2.0 * PI * 10.0 * 5.0, 5e-3),
                    "{a}"
                );
            },
        },
        Case {
            entry: &d::SURFACE_SWEEP,
            select: |s| {
                let (p, q) = (s.profile, s.path);
                select_sketches(s, &[p, q])
            },
            fields: &["orientation", "twist", "scale"],
            check: |s, id| {
                let (sheet, a, _) = props(&s.app, created(s, id)[0]);
                assert!(sheet && near(a, 2.0 * PI * 20.0, 5e-3), "{a}");
            },
        },
        Case {
            entry: &d::SURFACE_LOFT,
            select: |s| {
                let (a, b) = (s.c0, s.c1);
                select_sketches(s, &[a, b])
            },
            fields: &["solid"],
            check: |s, id| {
                let (sheet, a, _) = props(&s.app, created(s, id)[0]);
                // A frustum's side: π (r1 + r2) slant.
                let slant = (100.0f64 + 1.0).sqrt();
                assert!(sheet && near(a, PI * 5.0 * slant, 5e-3), "{a}");
            },
        },
        Case {
            entry: &d::RULED,
            select: |s| {
                let e = edge(&s.app, s.plate, DVec3::new(5.0, 0.0, 0.0));
                s.app.session.selection.clear();
                s.app.session.selection.edges = vec![e];
            },
            fields: &["distance", "type"],
            check: |s, id| {
                let (sheet, a, _) = props(&s.app, created(s, id)[0]);
                assert!(sheet && near(a, 50.0, 1e-9), "{a}");
            },
        },
        Case {
            entry: &d::PATCH,
            select: |s| {
                let p = s.plate_sketch;
                select_sketches(s, &[p])
            },
            fields: &[],
            check: |s, id| {
                // Both profiles: the holed plate and the disc in its hole.
                let c = created(s, id);
                assert_eq!(c.len(), 2);
                let total: f64 = c.iter().map(|b| props(&s.app, *b).1).sum();
                assert!(near(total, 60.0, 1e-3), "{total}");
            },
        },
        Case {
            entry: &d::SURFACE_OFFSET,
            select: |s| {
                let p = s.plate;
                select_bodies(s, &[p])
            },
            fields: &["distance"],
            check: |s, id| {
                // 2 mm up (the body's bounding box pads circles, so the
                // vertices tell).
                let b = created(s, id)[0];
                let body = s.app.session.document.body(b).unwrap();
                assert!(
                    body.vertices
                        .iter()
                        .all(|(_, v)| (v.point.z - 2.0).abs() < 1e-9)
                );
            },
        },
        Case {
            entry: &d::FILL,
            select: |s| {
                let t = s.tube;
                select_bodies(s, &[t])
            },
            fields: &[],
            check: |s, _| {
                let (sheet, _, v) = props(&s.app, s.tube);
                assert!(!sheet && near(v, 240.0, 1e-9), "{v}");
            },
        },
        Case {
            entry: &d::SURFACE_THICKEN,
            select: |s| {
                let p = s.plate;
                select_bodies(s, &[p])
            },
            fields: &["thickness", "symmetric"],
            check: |s, id| {
                let (sheet, _, v) = props(&s.app, created(s, id)[0]);
                assert!(!sheet && near(v, 60.0 - PI, 2e-3), "{v}");
                assert!(s.app.session.document.body(s.plate).is_none());
            },
        },
        Case {
            entry: &d::TRIM,
            select: |s| {
                let (p, c) = (s.plate, s.cutter);
                select_bodies(s, &[p, c])
            },
            fields: &["flip"],
            check: |s, _| {
                let (sheet, a, _) = props(&s.app, s.plate);
                assert!(sheet && near(a, 18.0, 1e-9), "{a}");
            },
        },
        Case {
            entry: &d::EXTEND,
            select: |s| {
                let e = edge(&s.app, s.plate, DVec3::new(10.0, 3.0, 0.0));
                s.app.session.selection.clear();
                s.app.session.selection.edges = vec![e];
            },
            fields: &["distance", "type"],
            check: |s, _| {
                let (sheet, a, _) = props(&s.app, s.plate);
                assert!(sheet && near(a, 60.0 - PI + 30.0, 2e-3), "{a}");
            },
        },
        Case {
            entry: &d::STITCH,
            select: |s| {
                // A strip on the plate's front edge to stitch back on.
                let e = edge(&s.app, s.plate, DVec3::new(5.0, 0.0, 0.0));
                let r = s
                    .app
                    .run(
                        "surface.ruled",
                        json!({"edges": [format!("{}/{}", cad_api::body_id_to_string(e.body), cad_api::name_to_string(e.name))], "distance": 2, "type": "tangent"}),
                    )
                    .unwrap();
                let strip = body(&r);
                let p = s.plate;
                select_bodies(s, &[p, strip]);
            },
            fields: &["tolerance"],
            check: |s, _| {
                let (sheet, a, _) = props(&s.app, s.plate);
                assert!(sheet && near(a, 60.0 - PI + 20.0, 2e-3), "{a}");
                assert_eq!(s.app.session.document.bodies().len(), 4);
            },
        },
        Case {
            entry: &d::UNSTITCH,
            select: |s| {
                let b = s.bx;
                select_bodies(s, &[b])
            },
            fields: &[],
            check: |s, id| {
                let c = created(s, id);
                assert_eq!(c.len(), 6);
                assert!(c.iter().all(|b| props(&s.app, *b).0));
            },
        },
        Case {
            entry: &d::REVERSE_NORMAL,
            select: |s| {
                let p = s.plate;
                select_bodies(s, &[p])
            },
            fields: &[],
            check: |s, _| {
                let body = s.app.session.document.body(s.plate).unwrap();
                let (_, f) = body.faces.iter().next().unwrap();
                assert!(!f.same_sense);
            },
        },
        Case {
            entry: &d::UNTRIM,
            select: |s| {
                let p = s.plate;
                select_bodies(s, &[p])
            },
            fields: &[],
            check: |s, _| {
                let (sheet, a, _) = props(&s.app, s.plate);
                assert!(sheet && near(a, 60.0, 1e-9), "{a}");
            },
        },
    ]
}

/// Runs the entry (with the case's selection made): the dialog of a new
/// feature.
fn open(s: &mut Scene, c: &Case) -> (FeatureId, Vec<&'static str>) {
    s.h.settle(&mut s.app, 1);
    run_action(&mut s.app, c.entry.action);
    s.h.settle(&mut s.app, 2);
    let Some(Dialog::FeatureEdit {
        id,
        fields,
        created: true,
        ..
    }) = s.app.dialog.clone()
    else {
        panic!(
            "{}: no feature dialog; status: {}",
            c.entry.name, s.app.status
        );
    };
    (id, fields.iter().map(|f| f.key).collect())
}

#[test]
fn every_surface_entry_opens_its_dialog_works_cancels_and_undoes() {
    for c in cases() {
        let what = c.entry.name;
        // Open, check, Cancel.
        let mut s = scene();
        (c.select)(&mut s);
        let before = bodies(&s.app);
        let n = s.app.session.document.features().len();
        let (id, keys) = open(&mut s, &c);
        // The names of the bodies it made come last, when it made any.
        let (names, keys): (Vec<&str>, Vec<&str>) = keys
            .into_iter()
            .partition(|k| matches!(*k, "body_name" | "split_name"));
        assert_eq!(keys, c.fields, "{what}: dialog fields");
        let made = cad_api::result_bodies(&s.app.session.document, id);
        assert_eq!(names.is_empty(), made.is_empty(), "{what}: body names");
        let doc = &s.app.session.document;
        assert_eq!(doc.features().len(), n + 1, "{what}");
        assert_ne!(
            doc.status(id),
            FeatureStatus::Error,
            "{what}: {:?}",
            doc.result(id).map(|r| r.messages.clone())
        );
        (c.check)(&s, id);
        // The dialog is on screen with the feature's name.
        let name = doc.feature(id).unwrap().name.clone();
        let texts = s.h.app_texts_with(&mut s.app, vec![]);
        assert!(
            texts.iter().any(|t| t.text.contains(&name)),
            "{what}: the dialog shows {name}"
        );
        let dlg = s.app.dialog.take().unwrap();
        dlg.cancel(&mut s.app);
        s.h.settle(&mut s.app, 1);
        assert_eq!(s.app.session.document.features().len(), n, "{what}: Cancel");
        assert!(same(&bodies(&s.app), &before), "{what}: Cancel restores");
        assert_eq!(s.app.status, "Cancelled");

        // Open again, OK, then one undo takes it away.
        let mut s = scene();
        (c.select)(&mut s);
        let before = bodies(&s.app);
        let n = s.app.session.document.features().len();
        let (id, _) = open(&mut s, &c);
        s.app.dialog.take().unwrap().ok(&mut s.app);
        s.h.settle(&mut s.app, 1);
        assert!(
            s.app.session.document.feature(id).is_some(),
            "{what}: OK keeps it"
        );
        s.app.run("document.undo", json!({})).unwrap();
        s.h.settle(&mut s.app, 1);
        assert_eq!(s.app.session.document.features().len(), n, "{what}: undo");
        assert!(same(&bodies(&s.app), &before), "{what}: undo restores");
        s.app.run("document.redo", json!({})).unwrap();
        (c.check)(&s, id);
    }
}

/// Without the selection an entry needs, its dialog opens waiting for it,
/// the status bar says what to select (and why a selection was left out),
/// and nothing changes.
#[test]
fn surface_entries_say_what_to_select() {
    let rows: Vec<(&'static ToolEntry, fn(&mut Scene), &str)> = vec![
        (
            &d::SURFACE_SWEEP,
            |s| s.app.session.selection.clear(),
            "Sweep: select the profile sketch",
        ),
        (
            &d::SURFACE_OFFSET,
            |s| s.app.session.selection.clear(),
            "select the faces to offset",
        ),
        (
            &d::SURFACE_THICKEN,
            |s| {
                let b = s.bx;
                select_bodies(s, &[b])
            },
            "select surface bodies",
        ),
        (
            &d::SURFACE_THICKEN,
            |s| s.app.session.selection.clear(),
            "select surface bodies",
        ),
        (
            &d::STITCH,
            |s| {
                let p = s.plate;
                select_bodies(s, &[p])
            },
            "two or more surface bodies",
        ),
        (
            &d::REVERSE_NORMAL,
            |s| {
                let b = s.bx;
                select_bodies(s, &[b])
            },
            "select surface bodies",
        ),
        (
            &d::RULED,
            |s| s.app.session.selection.clear(),
            "select the edges",
        ),
        (
            &d::EXTEND,
            |s| {
                let e = edge(&s.app, s.bx, DVec3::new(42.5, 0.0, 0.0));
                s.app.session.selection.clear();
                s.app.session.selection.edges = vec![e];
            },
            "select open edges of a surface body",
        ),
        (
            &d::TRIM,
            |s| s.app.session.selection.clear(),
            "select the surface to trim",
        ),
        (
            &d::TRIM,
            |s| {
                let (p, t) = (s.plate, s.tube);
                select_bodies(s, &[p, t])
            },
            "the tool must be a solid body",
        ),
        (
            &d::UNTRIM,
            |s| {
                let t = s.tube;
                select_bodies(s, &[t])
            },
            "no holes",
        ),
        (
            &d::FILL,
            |s| {
                let b = s.bx;
                select_bodies(s, &[b])
            },
            "select surface bodies",
        ),
        (
            &d::UNSTITCH,
            |s| s.app.session.selection.clear(),
            "select the bodies to unstitch",
        ),
    ];
    for (entry, select, words) in rows {
        let mut s = scene();
        select(&mut s);
        let n = s.app.session.document.features().len();
        let depth = s.app.session.document.undo_depth();
        run_action(&mut s.app, entry.action);
        s.h.settle(&mut s.app, 2);
        assert!(
            s.app.status.contains(words),
            "{}: status '{}' should say '{words}'",
            entry.name,
            s.app.status
        );
        assert!(
            matches!(s.app.dialog, Some(Dialog::Pending(_))),
            "{}: its dialog waits",
            entry.name
        );
        assert_eq!(s.app.session.document.features().len(), n, "{}", entry.name);
        assert_eq!(s.app.session.document.undo_depth(), depth, "{}", entry.name);
    }
}

/// Every field of every SURFACE dialog changes its feature through
/// `feature.edit`, as the dialog does, and the feature keeps working.
#[test]
fn every_surface_dialog_field_edits_its_feature() {
    let mut problems = Vec::new();
    for c in cases() {
        let mut s = scene();
        (c.select)(&mut s);
        let (id, _) = open(&mut s, &c);
        let Some(Dialog::FeatureEdit { fields, .. }) = s.app.dialog.clone() else {
            unreachable!()
        };
        for f in fields {
            use crate::dialogs::FieldKind as K;
            let v = match f.kind {
                K::Expr => json!(format!("({}) * 0.8", f.value)),
                K::Bool => json!(!f.flag),
                K::Choice(options) => {
                    let i = options.iter().position(|o| *o == f.value).unwrap_or(0);
                    json!(options[(i + 1) % options.len()])
                }
                K::Direction => json!("symmetric"),
                K::Vec2 if f.key == "axis_dir" => json!([0.0, -1.0]),
                K::Vec2 => json!([-1.0, 0.0]),
                _ => continue,
            };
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
            let what = format!("{} field '{}' = {v}", c.entry.name, f.key);
            if let Err(e) = r {
                problems.push(format!("{what}: refused: {e}"));
            } else if after == before {
                problems.push(format!("{what}: ignored"));
            } else if doc.status(id) == FeatureStatus::Error {
                problems.push(format!(
                    "{what}: fails: {:?}",
                    doc.result(id).map(|r| r.messages.clone())
                ));
            } else if doc
                .bodies()
                .values()
                .any(|b| !cad_brep::validate::validate(b).is_empty())
            {
                problems.push(format!("{what}: a body is invalid"));
            }
            s.app.session.document.rollback_to(depth);
            s.app.session.regenerate();
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The SURFACE tab shows its pinned tools in the specified order, and the
/// MODIFY menu has no doubled separator.
#[test]
fn the_surface_tab_layout_follows_the_spec() {
    let pinned: Vec<&str> = d::SURFACE_CREATE_PINNED.iter().map(|t| t.name).collect();
    assert_eq!(
        pinned,
        [
            "Create Sketch",
            "Extrude",
            "Revolve",
            "Sweep",
            "Loft",
            "Patch",
            "Offset"
        ]
    );
    let pinned: Vec<&str> = d::SURFACE_MODIFY_PINNED.iter().map(|t| t.name).collect();
    assert_eq!(
        pinned,
        ["Trim", "Extend", "Stitch", "Unstitch", "Reverse Normal"]
    );
    for menu in [d::SURFACE_CREATE_MENU, d::SURFACE_MODIFY_MENU] {
        let seps: Vec<bool> = menu
            .iter()
            .map(|e| matches!(e, crate::ui::MenuEntry::Separator))
            .collect();
        assert!(
            !seps.windows(2).any(|w| w[0] && w[1]),
            "two separators in a row"
        );
    }
    // Every SURFACE entry DeuteriumCAD has is enabled.
    for t in [
        &d::SURFACE_EXTRUDE,
        &d::SURFACE_REVOLVE,
        &d::SURFACE_SWEEP,
        &d::SURFACE_LOFT,
        &d::RULED,
        &d::PATCH,
        &d::SURFACE_OFFSET,
        &d::FILL,
        &d::SURFACE_THICKEN,
        &d::TRIM,
        &d::EXTEND,
        &d::STITCH,
        &d::UNSTITCH,
        &d::REVERSE_NORMAL,
        &d::UNTRIM,
    ] {
        assert_eq!(
            crate::ui::availability(t.action),
            (true, None),
            "{}",
            t.name
        );
    }
}

/// The browser marks surface bodies with their own icon;
/// solids have none.
#[test]
fn the_browser_marks_surface_bodies() {
    let mut s = scene();
    s.h.settle(&mut s.app, 2);
    let key = |b: BodyId| {
        (
            "surface_icon",
            format!("body:{}", cad_api::body_id_to_string(b)),
        )
    };
    for b in [s.plate, s.tube] {
        assert!(crate::ui::marked(&s.h.ctx, key(b)).is_some(), "{b:?}");
    }
    for b in [s.bx, s.cutter] {
        assert!(crate::ui::marked(&s.h.ctx, key(b)).is_none(), "{b:?}");
    }
}

/// A dialog's edits used to be undo steps of their own: Thicken, two
/// changes in its dialog and OK took three undos to take away. OK makes
/// the feature and its edits one step; redo brings back the edited one.
#[test]
fn ok_makes_a_surface_feature_and_its_dialog_edits_one_undo_step() {
    let mut s = scene();
    let p = s.plate;
    select_bodies(&mut s, &[p]);
    let n = s.app.session.document.features().len();
    let depth = s.app.session.document.undo_depth();
    let (id, _) = open(
        &mut s,
        &cases()
            .into_iter()
            .find(|c| c.entry.name == "Thicken")
            .unwrap(),
    );
    for t in ["2 mm", "3 mm"] {
        s.app
            .run(
                "feature.edit",
                json!({"id": id.0, "changes": {"thickness": t}}),
            )
            .unwrap();
    }
    s.app.dialog.take().unwrap().ok(&mut s.app);
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(s.app.session.document.features().len(), n);
    assert!(
        s.app.session.document.body(p).is_some(),
        "the sheet is back"
    );
    s.app.run("document.redo", json!({})).unwrap();
    let (sheet, _, v) = props(&s.app, created(&s, id)[0]);
    assert!(!sheet && near(v, (60.0 - PI) * 3.0, 2e-3), "{v}");
}

/// Untrim with a face of the sheet selected (not the body) used to fail
/// with "select faces first": the ribbon passed the body while the command
/// looked at the selected faces.
#[test]
fn untrim_from_the_ribbon_with_a_face_of_the_sheet_selected() {
    let mut s = scene();
    let name = {
        let body = s.app.session.document.body(s.plate).unwrap();
        body.faces.iter().next().unwrap().1.name
    };
    s.app.session.selection.clear();
    s.app.session.selection.faces = vec![cad_api::FaceRef {
        body: s.plate,
        name,
    }];
    run_action(&mut s.app, d::UNTRIM.action);
    s.h.settle(&mut s.app, 2);
    assert!(
        matches!(
            s.app.dialog,
            Some(Dialog::FeatureEdit { created: true, .. })
        ),
        "{}",
        s.app.status
    );
    let (sheet, a, _) = props(&s.app, s.plate);
    assert!(sheet && near(a, 60.0, 1e-9), "{a}");
}

/// The desktop with a large freeform surface: the frame that shows a new
/// loft (its tessellation for the viewport included) and the frames after
/// it, and the SURFACE ribbon itself. Printed for the audit (`cargo test -p
/// cad-app surface_ui_timings -- --ignored --nocapture`).
#[test]
#[ignore = "timing run for the audit; prints numbers"]
fn surface_ui_timings() {
    let (mut h, mut app) = new_app(1.0);
    let mut sections = Vec::new();
    for j in 0..8 {
        let plane = if j == 0 {
            json!("XY")
        } else {
            let id = app
                .run(
                    "model.plane_offset",
                    json!({"base": "XY", "distance": 10 * j}),
                )
                .unwrap()["feature"]["id"]
                .as_u64()
                .unwrap();
            json!(id.to_string())
        };
        let pts: Vec<[f64; 2]> = (0..33)
            .map(|i| {
                let x = -20.0 + 40.0 * i as f64 / 32.0;
                [x, 2.0 * (x * 0.3 + j as f64).sin()]
            })
            .collect();
        sections.push(sketch_with(
            &mut app,
            plane,
            &[("sketch.spline", json!({"points": pts}))],
        ));
    }
    h.settle(&mut app, 3);
    let time = |what: &str, f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        eprintln!("{what:<52} {:>9.2} ms", t.elapsed().as_secs_f64() * 1e3);
    };
    let mut loft = None;
    time(
        "surface.loft through 8 spline sections (command)",
        &mut || {
            loft = Some(
                app.run("surface.loft", json!({"sections": sections}))
                    .unwrap(),
            );
        },
    );
    time(
        "the next frame (tessellation for the viewport)",
        &mut || h.settle(&mut app, 1),
    );
    time("10 more frames", &mut || h.settle(&mut app, 10));
    let sheet = body(loft.as_ref().unwrap());
    app.session.selection.clear();
    app.session.selection.bodies = vec![sheet];
    time(
        "Thicken from the ribbon (dialog open, 1 frame)",
        &mut || {
            run_action(&mut app, d::SURFACE_THICKEN.action);
            h.settle(&mut app, 1);
        },
    );
    time("10 frames with the Thicken dialog", &mut || {
        h.settle(&mut app, 10)
    });
    if let Some(dlg) = app.dialog.take() {
        dlg.cancel(&mut app);
    }
    let tab = crate::ui::marked(&h.ctx, ("ribbon_tab", "SURFACE")).map(|r| r.center());
    if let Some(p) = tab {
        h.app_frame_with(&mut app, vec![crate::headless::pointer_move(p.x, p.y)]);
        h.app_frame_with(
            &mut app,
            vec![crate::headless::pointer_button(p.x, p.y, true)],
        );
        h.app_frame_with(
            &mut app,
            vec![crate::headless::pointer_button(p.x, p.y, false)],
        );
    }
    time("10 frames on the SURFACE tab", &mut || {
        h.settle(&mut app, 10)
    });
}

/// Every entry of the SURFACE menus, flattened.
fn menu_entries(menu: &'static [crate::ui::MenuEntry]) -> Vec<&'static ToolEntry> {
    use crate::ui::MenuEntry as M;
    let mut out = Vec::new();
    for e in menu {
        match e {
            M::Item(t) => out.push(*t),
            M::Inline(f) | M::Family(f) => out.extend(f.variants.iter()),
            M::Group(_, _, items) => out.extend(items.iter()),
            M::Separator => {}
        }
    }
    out
}

/// The entries the SURFACE tab shares with SOLID (Press Pull, Fillet,
/// Combine, Split Face, Pattern, Mirror, …), run on a surface body, on a
/// face of it and on one of its open edges: none panics, every body stays
/// valid, and each responds (a dialog, a mode, a status line or a change).
/// A feature that cannot work on a sheet keeps its error message (the
/// table printed with `--nocapture` lists them).
#[test]
fn shared_entries_respond_on_surface_bodies() {
    let own: Vec<&str> = cases().iter().map(|c| c.entry.name).collect();
    let mut seen: Vec<&str> = Vec::new();
    let mut problems = Vec::new();
    let mut table = String::new();
    for menu in [d::SURFACE_CREATE_MENU, d::SURFACE_MODIFY_MENU] {
        for t in menu_entries(menu) {
            if own.contains(&t.name)
                || seen.contains(&t.name)
                || !crate::ui::availability(t.action).0
            {
                continue;
            }
            seen.push(t.name);
            for sel in ["body", "face", "edge"] {
                let mut s = scene();
                let p = s.plate;
                match sel {
                    "body" => select_bodies(&mut s, &[p]),
                    "face" => {
                        let name = {
                            let b = s.app.session.document.body(p).unwrap();
                            b.faces.iter().next().unwrap().1.name
                        };
                        s.app.session.selection.clear();
                        s.app.session.selection.faces = vec![cad_api::FaceRef { body: p, name }];
                    }
                    _ => {
                        let e = edge(&s.app, p, DVec3::new(10.0, 3.0, 0.0));
                        s.app.session.selection.clear();
                        s.app.session.selection.edges = vec![e];
                    }
                }
                let n = s.app.session.document.features().len();
                let depth = s.app.session.document.undo_depth();
                let status = s.app.status.clone();
                let painted = |s: &mut Scene| -> std::collections::BTreeSet<String> {
                    s.h.app_texts_with(&mut s.app, vec![])
                        .into_iter()
                        .map(|t| t.text)
                        .collect()
                };
                let texts_before = painted(&mut s);
                let action = t.action;
                let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run_action(&mut s.app, action);
                    s.h.settle(&mut s.app, 2);
                }));
                let what = format!("{} [{sel}]", t.name);
                if ran.is_err() {
                    problems.push(format!("{what}: panic"));
                    continue;
                }
                // A window it opened (materials, configurations) counts.
                let opened = painted(&mut s).difference(&texts_before).count() > 0;
                let doc = &s.app.session.document;
                if let Some((b, _)) = doc
                    .bodies()
                    .iter()
                    .find(|(_, b)| !b.is_mesh() && !cad_brep::validate::validate(b).is_empty())
                {
                    problems.push(format!(
                        "{what}: body {} invalid",
                        cad_api::body_id_to_string(*b)
                    ));
                }
                let errors: Vec<String> = doc
                    .features()
                    .iter()
                    .skip(n)
                    .filter(|f| doc.status(f.id) == FeatureStatus::Error)
                    .map(|f| {
                        doc.result(f.id)
                            .map(|r| r.messages.join("; "))
                            .unwrap_or_default()
                    })
                    .collect();
                let responded = s.app.dialog.is_some()
                    || s.app.status != status
                    || doc.undo_depth() != depth
                    || s.app.plane_pick.is_some()
                    || opened;
                if !responded {
                    problems.push(format!("{what}: nothing happened"));
                }
                // Fillet, Chamfer, Press Pull and Offset Face used to leave
                // failed features on open edges and surface faces; they
                // say why up front now. (Boundary Fill opens its dialog
                // with the reason: one sheet encloses nothing.)
                if !errors.is_empty() && t.name != "Boundary Fill" {
                    problems.push(format!("{what}: a failed feature: {}", errors.join("; ")));
                }
                table.push_str(&format!(
                    "| {} | {sel} | {} | {} |\n",
                    t.name,
                    if s.app.dialog.is_some() {
                        "dialog"
                    } else if s.app.plane_pick.is_some() {
                        "pick"
                    } else {
                        "status"
                    },
                    if errors.is_empty() {
                        s.app.status.replace('|', "/")
                    } else {
                        format!("feature error: {}", errors.join("; ").replace('|', "/"))
                    }
                ));
            }
        }
    }
    eprintln!("| Entry | Selection | Response | Detail |\n|---|---|---|---|\n{table}");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// SF-23: Fillet and Chamfer on an open edge of a surface, and Offset
/// Face and Press Pull on a face of one, add nothing and the status bar
/// says why: the reason is the command's own (agents get the same), shown
/// with the tool's title.
#[test]
fn shared_tools_on_a_surface_say_why_in_the_status_bar() {
    let mut s = scene();
    let p = s.plate;
    let e = edge(&s.app, p, DVec3::new(10.0, 3.0, 0.0));
    let face = {
        let b = s.app.session.document.body(p).unwrap();
        b.faces.iter().next().unwrap().1.name
    };
    for (entry, on_face, want) in [
        (&d::FILLET, false, "Fillet: pick edges between two faces"),
        (&d::CHAMFER, false, "Chamfer: pick edges between two faces"),
        (
            &d::PRESS_PULL,
            false,
            "Fillet: pick edges between two faces",
        ),
        (
            &d::OFFSET_FACE,
            true,
            "Offset Face: the face is on a surface body",
        ),
        (
            &d::PRESS_PULL,
            true,
            "Press Pull: the face is on a surface body",
        ),
    ] {
        s.app.session.selection.clear();
        if on_face {
            s.app.session.selection.faces = vec![cad_api::FaceRef {
                body: p,
                name: face,
            }];
        } else {
            s.app.session.selection.edges = vec![e];
        }
        let n = s.app.session.document.features().len();
        let depth = s.app.session.document.undo_depth();
        run_action(&mut s.app, entry.action);
        s.h.settle(&mut s.app, 2);
        let what = format!(
            "{} on the {}",
            entry.name,
            if on_face { "face" } else { "edge" }
        );
        assert!(s.app.status.starts_with(want), "{what}: {}", s.app.status);
        assert!(
            !matches!(s.app.dialog, Some(Dialog::FeatureEdit { .. })),
            "{what}: a feature was made"
        );
        assert_eq!(s.app.session.document.features().len(), n, "{what}");
        assert_eq!(s.app.session.document.undo_depth(), depth, "{what}");
    }
}

/// Starting another tool while a feature dialog is open used to drop the
/// dialog unconfirmed: its feature and each of its edits stayed separate
/// undo steps. The open dialog is confirmed first (as OK), so the first
/// feature with its edits is one step and the new tool's another.
#[test]
fn another_tool_confirms_the_open_dialog_as_one_undo_step() {
    let mut s = scene();
    let (p, tube) = (s.plate, s.tube);
    select_bodies(&mut s, &[p]);
    let n = s.app.session.document.features().len();
    let depth = s.app.session.document.undo_depth();
    let thicken = cases()
        .into_iter()
        .find(|c| c.entry.name == "Thicken")
        .unwrap();
    let (id, _) = open(&mut s, &thicken);
    for t in ["2 mm", "3 mm"] {
        s.app
            .run(
                "feature.edit",
                json!({"id": id.0, "changes": {"thickness": t}}),
            )
            .unwrap();
    }
    // Offset of the tube, from the ribbon, with the Thicken dialog open.
    select_bodies(&mut s, &[tube]);
    run_action(&mut s.app, d::SURFACE_OFFSET.action);
    s.h.settle(&mut s.app, 2);
    let Some(Dialog::FeatureEdit {
        id: offset,
        created: true,
        ..
    }) = s.app.dialog.clone()
    else {
        panic!("no Offset dialog: {}", s.app.status);
    };
    assert_ne!(offset, id);
    s.app.dialog.take().unwrap().ok(&mut s.app);
    assert_eq!(s.app.session.document.undo_depth(), depth + 2);
    // One undo takes the offset away, the next the thicken with its edits.
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(s.app.session.document.features().len(), n + 1);
    let (sheet, _, v) = props(&s.app, created(&s, id)[0]);
    assert!(!sheet && near(v, (60.0 - PI) * 3.0, 2e-3), "{v}");
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(s.app.session.document.features().len(), n);
    assert!(
        s.app.session.document.body(p).is_some(),
        "the sheet is back"
    );
}

/// A dialog's list of loft sections typed with a token that is no sketch
/// id ("3, x") used to drop the token silently, lofting fewer sections:
/// the token goes to the command, which says what is wrong.
#[test]
fn a_mistyped_section_list_is_reported_not_shortened() {
    let spec = cad_api::find_command("surface.loft").unwrap();
    let args = crate::dialogs::form_args(spec, &[("Sections".into(), "3, x".into())]);
    assert_eq!(args["sections"], json!([3, "x"]));
    let mut s = scene();
    let e = s.app.run("surface.loft", args).unwrap_err().to_string();
    assert!(e.contains("\"x\""), "{e}");
    let ok = crate::dialogs::form_args(spec, &[("Sections".into(), format!("{}, {}", s.c0, s.c1))]);
    assert_eq!(ok["sections"], json!([s.c0, s.c1]));
}
