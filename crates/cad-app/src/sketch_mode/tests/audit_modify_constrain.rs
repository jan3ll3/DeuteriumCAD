//! Audit of the sketch MODIFY tools, Mirror and the sketch patterns, the
//! CONSTRAINTS panel, the Dimension tool and AutoConstrain through the
//! headless application (`docs/audits/audit-sketch-modify-constrain.md`).
//!
//! Each entry is started the way the user starts it (its menu or ribbon
//! entry), cancelled half way (nothing changes, no undo step), then run to
//! the end: one undo step, `Ctrl+Z` puts the sketch back exactly, `Ctrl+Y`
//! brings the edit back, the sketch still solves and the tool says what it
//! did when it fails. `cargo test -p cad-app audit_modify -- --nocapture`
//! prints the frame times of the tools on a large sketch.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::ui::{self, Action, MenuEntry, ToolEntry, run_action};
use cad_math::Vec2;
use cad_sketch::constraint_tools::ConstraintTool;
use cad_sketch::{ConstraintId, ConstraintKind, Entity, EntityId, SolveStatus};
use egui::{Event, Key};
use serde_json::{Value, json};
use std::time::Instant;

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> EntityId {
    let r = h
        .app
        .run(
            "sketch.line",
            json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
        )
        .unwrap();
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn circle(h: &mut Harness, c: (f64, f64), r: f64) -> EntityId {
    let res = h
        .app
        .run("sketch.circle", json!({"center": [c.0, c.1], "radius": r}))
        .unwrap();
    EntityId(res["entities"][0].as_u64().unwrap() as u32)
}

fn point(h: &mut Harness, at: (f64, f64)) -> EntityId {
    let r = h
        .app
        .run("sketch.point", json!({"at": [at.0, at.1]}))
        .unwrap();
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn select(h: &mut Harness, ids: &[EntityId]) {
    let ids: Vec<u32> = ids.iter().map(|e| e.0).collect();
    h.app.run("select.set", json!({ "entities": ids })).unwrap();
    h.frame(vec![]);
}

/// The sketch feature's definition.
fn def(h: &Harness) -> Value {
    serde_json::to_value(&h.app.session.document.feature(h.sketch).unwrap().kind).unwrap()
}

fn solves(h: &Harness) -> bool {
    h.app
        .session
        .document
        .solved_sketch(h.sketch)
        .is_some_and(|s| s.solve.status == SolveStatus::Ok)
}

fn notice(h: &Harness) -> String {
    h.app
        .sketch
        .notice
        .as_ref()
        .map(|(t, _)| t.clone())
        .unwrap_or_default()
}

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

/// The menu entry called `name` in the sketch's CREATE or MODIFY menu.
fn entry(name: &str) -> &'static ToolEntry {
    entries(ui::MODIFY_MENU)
        .into_iter()
        .chain(entries(ui::CREATE_MENU))
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no menu entry {name}"))
}

/// Starts a tool the way its menu row does.
fn start(h: &mut Harness, name: &str) {
    let e = entry(name);
    assert!(ui::availability(e.action).0, "{name} is available");
    run_action(&mut h.app, e.action);
    h.frame(vec![]);
}

/// A background every case shares: a dimensioned slot and holes, so the
/// tools run in a sketch with other geometry and constraints.
fn background(h: &mut Harness) {
    h.app
        .run(
            "sketch.slot",
            json!({"start": [-90, -70], "end": [-60, -70], "width": 10}),
        )
        .unwrap();
    for k in 0..4 {
        let c = circle(h, (-90.0 + 10.0 * k as f64, 70.0), 3.0);
        h.app
            .run(
                "sketch.constrain",
                json!({"kind": "diameter", "entities": [c.0], "value": 6}),
            )
            .unwrap();
    }
}

/// One tool of the audit: the geometry it works on, what a user does to
/// start it and get half way (then `Esc`), and to finish it.
struct Case {
    name: &'static str,
    setup: fn(&mut Harness) -> Vec<EntityId>,
    /// Starts the tool and makes the first pick(s).
    begin: fn(&mut Harness, &[EntityId]),
    /// Starts the tool and runs it to the end.
    finish: fn(&mut Harness, &[EntityId]),
    /// What the finished edit must have done (`base`: the counts before).
    check: fn(&Harness, &[EntityId], &Counts) -> Result<(), String>,
}

/// How many curves of each kind a sketch has.
#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    lines: usize,
    arcs: usize,
}

impl Counts {
    fn of(h: &Harness) -> Self {
        Self {
            lines: lines(h),
            arcs: arcs(h),
        }
    }
}

fn corner(h: &mut Harness) -> Vec<EntityId> {
    vec![
        line(h, (20.0, 20.0), (100.0, 20.0)),
        line(h, (20.0, 20.0), (20.0, 100.0)),
    ]
}

fn crossing(h: &mut Harness) -> Vec<EntityId> {
    vec![
        line(h, (0.0, 40.0), (100.0, 40.0)),
        line(h, (30.0, 0.0), (30.0, 80.0)),
        line(h, (70.0, 0.0), (70.0, 80.0)),
    ]
}

fn arcs(h: &Harness) -> usize {
    h.sk()
        .entities
        .values()
        .filter(|e| matches!(e, Entity::Arc { .. }))
        .count()
}

/// The lines that are not construction geometry (an equal distance
/// chamfer adds construction legs as well as its cut).
fn lines(h: &Harness) -> usize {
    h.lines()
        .iter()
        .filter(|(id, _, _)| !h.sk().is_construction(*id))
        .count()
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "Fillet",
            setup: corner,
            begin: |h, _| {
                start(h, "Fillet");
                h.click(v(70.0, 20.0));
            },
            finish: |h, _| {
                start(h, "Fillet");
                h.click(v(70.0, 20.0));
                h.click(v(20.0, 70.0));
                h.type_digits("8");
                h.key(Key::Enter);
            },
            check: |h, _, base| {
                (arcs(h) == base.arcs + 1).then_some(()).ok_or(format!(
                    "{} arcs, {} before",
                    arcs(h),
                    base.arcs
                ))
            },
        },
        Case {
            name: "Equal Distance Chamfer",
            setup: corner,
            begin: |h, _| {
                start(h, "Equal Distance Chamfer");
                h.click(v(70.0, 20.0));
            },
            finish: |h, _| {
                start(h, "Equal Distance Chamfer");
                h.click(v(70.0, 20.0));
                h.click(v(20.0, 70.0));
                h.type_digits("6");
                h.key(Key::Enter);
            },
            check: |h, _, base| {
                (lines(h) == base.lines + 1).then_some(()).ok_or(format!(
                    "{} lines, {} before",
                    lines(h),
                    base.lines
                ))
            },
        },
        Case {
            name: "Two Distance Chamfer",
            setup: corner,
            begin: |h, _| {
                start(h, "Two Distance Chamfer");
                h.click(v(70.0, 20.0));
            },
            finish: |h, _| {
                start(h, "Two Distance Chamfer");
                h.click(v(70.0, 20.0));
                h.click(v(20.0, 70.0));
                h.type_digits("6");
                h.key(Key::Tab);
                h.type_digits("9");
                h.key(Key::Enter);
            },
            check: |h, _, base| {
                (lines(h) == base.lines + 1).then_some(()).ok_or(format!(
                    "{} lines, {} before",
                    lines(h),
                    base.lines
                ))
            },
        },
        Case {
            name: "Distance And Angle Chamfer",
            setup: corner,
            begin: |h, _| {
                start(h, "Distance And Angle Chamfer");
                h.click(v(70.0, 20.0));
            },
            finish: |h, _| {
                start(h, "Distance And Angle Chamfer");
                h.click(v(70.0, 20.0));
                h.click(v(20.0, 70.0));
                h.key(Key::Enter);
            },
            check: |h, _, base| {
                (lines(h) == base.lines + 1).then_some(()).ok_or(format!(
                    "{} lines, {} before",
                    lines(h),
                    base.lines
                ))
            },
        },
        Case {
            name: "Trim",
            setup: crossing,
            begin: |h, _| {
                start(h, "Trim");
                h.move_to(v(50.0, 40.0));
            },
            finish: |h, _| {
                start(h, "Trim");
                h.click(v(50.0, 40.0));
            },
            check: |h, _, _| {
                let at_40 = h
                    .lines()
                    .iter()
                    .filter(|(_, a, b)| (a.y - 40.0).abs() < 1e-9 && (b.y - 40.0).abs() < 1e-9)
                    .count();
                (at_40 == 2).then_some(()).ok_or(format!("{at_40} pieces"))
            },
        },
        Case {
            name: "Extend",
            setup: |h| {
                vec![
                    line(h, (0.0, 40.0), (50.0, 40.0)),
                    line(h, (90.0, 0.0), (90.0, 80.0)),
                ]
            },
            begin: |h, _| {
                start(h, "Extend");
                h.move_to(v(48.0, 40.0));
            },
            finish: |h, _| {
                start(h, "Extend");
                h.click(v(48.0, 40.0));
            },
            check: |h, ids, _| {
                let (_, e) = h.sk().endpoints(ids[0]).unwrap();
                let x = h.sk().point(e).unwrap().x;
                ((x - 90.0).abs() < 1e-6)
                    .then_some(())
                    .ok_or(format!("end at {x}"))
            },
        },
        Case {
            name: "Break",
            setup: crossing,
            begin: |h, _| {
                start(h, "Break");
                h.move_to(v(50.0, 40.0));
            },
            finish: |h, _| {
                start(h, "Break");
                h.click(v(50.0, 40.0));
            },
            check: |h, _, base| {
                (lines(h) == base.lines + 1).then_some(()).ok_or(format!(
                    "{} lines, {} before",
                    lines(h),
                    base.lines
                ))
            },
        },
        Case {
            name: "Sketch Scale",
            setup: |h| vec![line(h, (20.0, 20.0), (60.0, 20.0))],
            begin: |h, ids| {
                select(h, ids);
                start(h, "Sketch Scale");
                h.click(v(20.0, 20.0));
            },
            finish: |h, ids| {
                select(h, ids);
                start(h, "Sketch Scale");
                h.click(v(20.0, 20.0));
                h.type_digits("2");
                h.key(Key::Enter);
            },
            check: |h, ids, _| {
                let (_, e) = h.sk().endpoints(ids[0]).unwrap();
                let x = h.sk().point(e).unwrap().x;
                ((x - 100.0).abs() < 1e-6)
                    .then_some(())
                    .ok_or(format!("end at {x}"))
            },
        },
        Case {
            name: "Offset",
            setup: |h| {
                let r = h
                    .app
                    .run(
                        "sketch.rectangle",
                        json!({"corner1": [20.0, 20.0], "corner2": [80.0, 60.0]}),
                    )
                    .unwrap();
                r["entities"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| EntityId(e.as_u64().unwrap() as u32))
                    .collect()
            },
            begin: |h, _| {
                start(h, "Offset");
                h.click(v(50.0, 20.0));
            },
            finish: |h, _| {
                start(h, "Offset");
                h.click(v(50.0, 20.0));
                h.click(v(50.0, 5.0));
            },
            check: |h, _, base| {
                let offset = h
                    .kinds()
                    .iter()
                    .any(|k| matches!(k, ConstraintKind::Offset(..)));
                (lines(h) == base.lines + 4 && arcs(h) == base.arcs + 4 && offset)
                    .then_some(())
                    .ok_or(format!("{} lines {} arcs", lines(h), arcs(h)))
            },
        },
        Case {
            name: "Blend Curve",
            setup: |h| {
                vec![
                    line(h, (0.0, 20.0), (30.0, 20.0)),
                    line(h, (50.0, 40.0), (80.0, 40.0)),
                ]
            },
            begin: |h, _| {
                start(h, "Blend Curve");
                h.click(v(28.0, 20.0));
            },
            finish: |h, _| {
                start(h, "Blend Curve");
                h.click(v(28.0, 20.0));
                h.click(v(52.0, 40.0));
            },
            check: |h, _, _| {
                let splines = h
                    .sk()
                    .entities
                    .values()
                    .filter(|e| matches!(e, Entity::Spline { .. }))
                    .count();
                (splines == 1)
                    .then_some(())
                    .ok_or(format!("{splines} splines"))
            },
        },
        Case {
            name: "Move/Copy",
            setup: |h| vec![line(h, (0.0, 30.0), (0.0, 50.0))],
            begin: |h, ids| {
                select(h, ids);
                start(h, "Move/Copy");
                h.move_to(v(-40.0, -40.0));
                h.type_digits("10");
            },
            finish: |h, ids| {
                select(h, ids);
                start(h, "Move/Copy");
                h.move_to(v(-40.0, -40.0));
                h.type_digits("25");
                h.key(Key::Enter);
            },
            check: |h, ids, _| {
                let (s, _) = h.sk().endpoints(ids[0]).unwrap();
                let x = h.sk().point(s).unwrap().x;
                ((x - 25.0).abs() < 1e-6)
                    .then_some(())
                    .ok_or(format!("start at {x}"))
            },
        },
        Case {
            name: "Mirror",
            setup: |h| {
                vec![
                    line(h, (40.0, 20.0), (60.0, 60.0)),
                    line(h, (100.0, 0.0), (100.0, 100.0)),
                ]
            },
            begin: |h, ids| {
                select(h, &ids[..1]);
                start(h, "Mirror");
                h.move_to(v(100.0, 40.0));
            },
            finish: |h, ids| {
                select(h, &ids[..1]);
                start(h, "Mirror");
                h.click(v(100.0, 40.0));
            },
            check: |h, _, base| {
                (lines(h) == base.lines + 1).then_some(()).ok_or(format!(
                    "{} lines, {} before",
                    lines(h),
                    base.lines
                ))
            },
        },
        Case {
            name: "Rectangular Pattern",
            setup: |h| vec![circle(h, (40.0, 40.0), 5.0)],
            begin: |h, ids| {
                select(h, ids);
                start(h, "Rectangular Pattern");
            },
            finish: |h, ids| {
                select(h, ids);
                start(h, "Rectangular Pattern");
                assert!(crate::sketch_mode::modify::accept(&mut h.app));
                h.frame(vec![]);
            },
            check: |h, _, _| {
                let circles = h
                    .sk()
                    .entities
                    .values()
                    .filter(|e| matches!(e, Entity::Circle { .. }))
                    .count();
                (circles == 4 + 3)
                    .then_some(())
                    .ok_or(format!("{circles} circles"))
            },
        },
        Case {
            name: "Circular Pattern",
            setup: |h| vec![circle(h, (60.0, 40.0), 5.0)],
            begin: |h, ids| {
                select(h, ids);
                start(h, "Circular Pattern");
                h.click(v(20.0, 40.0));
            },
            finish: |h, ids| {
                select(h, ids);
                start(h, "Circular Pattern");
                h.click(v(20.0, 40.0));
                assert!(crate::sketch_mode::modify::accept(&mut h.app));
                h.frame(vec![]);
            },
            check: |h, _, _| {
                let circles = h
                    .sk()
                    .entities
                    .values()
                    .filter(|e| matches!(e, Entity::Circle { .. }))
                    .count();
                (circles > 5)
                    .then_some(())
                    .ok_or(format!("{circles} circles"))
            },
        },
    ]
}

#[test]
fn audit_modify_tools_through_the_ui() {
    let mut problems = Vec::new();
    for case in cases() {
        let name = case.name;
        // Half way, then Esc: nothing changes and no undo step is left.
        let mut h = Harness::new();
        background(&mut h);
        let ids = (case.setup)(&mut h);
        h.frame(vec![]);
        let before = def(&h);
        let depth = h.undo_depth();
        (case.begin)(&mut h, &ids);
        h.key(Key::Escape);
        h.key(Key::Escape);
        if h.app.sketch.tool != SketchTool::Select {
            problems.push(format!("{name}: Esc left {:?} active", h.app.sketch.tool));
        }
        if def(&h) != before {
            problems.push(format!("{name}: cancelled half way, the sketch changed"));
        }
        if h.undo_depth() != depth {
            problems.push(format!(
                "{name}: cancelled half way, {} undo steps",
                h.undo_depth() - depth
            ));
        }
        if h.app.session.document.can_redo() {
            problems.push(format!("{name}: cancelled half way, something to redo"));
        }
        // To the end: one undo step that undoes and redoes exactly.
        let mut h = Harness::new();
        background(&mut h);
        let ids = (case.setup)(&mut h);
        h.frame(vec![]);
        let before = def(&h);
        let depth = h.undo_depth();
        let base = Counts::of(&h);
        (case.finish)(&mut h, &ids);
        h.frame(vec![]);
        if let Err(e) = (case.check)(&h, &ids, &base) {
            problems.push(format!("{name}: {e} (notice: {})", notice(&h)));
            continue;
        }
        if h.undo_depth() != depth + 1 {
            problems.push(format!(
                "{name}: {} undo steps",
                h.undo_depth() as i64 - depth as i64
            ));
        }
        if !solves(&h) {
            problems.push(format!("{name}: the sketch no longer solves"));
        }
        let after = def(&h);
        h.key(Key::Escape);
        h.key(Key::Escape);
        h.ctrl(Key::Z);
        if def(&h) != before {
            problems.push(format!("{name}: Ctrl+Z did not restore the sketch"));
        }
        h.ctrl(Key::Y);
        if def(&h) != after {
            problems.push(format!("{name}: Ctrl+Y did not bring the edit back"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Clicks a button of the sketch ribbon (the panels are laid out first).
fn ribbon(h: &mut Harness, name: &str) {
    if !h.panels {
        h.panels = true;
        h.frame(vec![]);
        h.frame(vec![]);
    }
    let r =
        ui::marked(&h.ctx, ("ribbon", name)).unwrap_or_else(|| panic!("no ribbon button {name:?}"));
    h.click_px(r.center());
}

/// Where a point is in the solved sketch.
fn at(h: &Harness, p: EntityId) -> Vec2 {
    h.sk().point(p).unwrap()
}

/// The end points of a line in the solved sketch.
fn seg(h: &Harness, l: EntityId) -> (Vec2, Vec2) {
    let (a, b) = h.sk().endpoints(l).unwrap();
    (at(h, a), at(h, b))
}

/// The unit direction of a line, start to end.
fn unit(h: &Harness, l: EntityId) -> Vec2 {
    let (a, b) = seg(h, l);
    (b - a).normalize()
}

fn length(h: &Harness, l: EntityId) -> f64 {
    let (a, b) = seg(h, l);
    a.distance(b)
}

fn centre(h: &Harness, c: EntityId) -> Vec2 {
    at(h, h.sk().center_of(c).unwrap())
}

fn radius(h: &Harness, c: EntityId) -> f64 {
    h.sk().radius(c).unwrap()
}

/// The distance from `p` to the carrier (the infinite line) of `l`.
fn off_line(h: &Harness, p: Vec2, l: EntityId) -> f64 {
    let (a, _) = seg(h, l);
    unit(h, l).perp_dot(p - a).abs()
}

/// The mirror image of `p` about the carrier of `axis`.
fn mirror(h: &Harness, axis: EntityId, p: Vec2) -> Vec2 {
    let (o, _) = seg(h, axis);
    let d = unit(h, axis);
    let w = p - o;
    o + d * (2.0 * w.dot(d)) - w
}

/// The constraints of the solved sketch with their ids.
fn constraint_list(h: &Harness) -> Vec<(ConstraintId, ConstraintKind)> {
    h.sk()
        .constraints
        .iter()
        .map(|(id, c)| (*id, c.kind.clone()))
        .collect()
}

/// The geometry of the CONSTRAINTS panel audit.
struct Scene {
    l1: EntityId,
    l2: EntityId,
    c1: EntityId,
    c2: EntityId,
    p: EntityId,
    q: EntityId,
    axis: EntityId,
    spline: EntityId,
}

/// Lines, circles, points, an axis and a control point spline that starts
/// where `l1` ends, on the shared background.
fn scene(h: &mut Harness) -> Scene {
    background(h);
    let l1 = line(h, (0.0, 0.0), (40.0, 4.0));
    let l2 = line(h, (0.0, 20.0), (38.0, 26.0));
    let c1 = circle(h, (70.0, 30.0), 6.0);
    let c2 = circle(h, (72.0, 31.0), 10.0);
    let p = point(h, (20.0, 60.0));
    let axis = line(h, (50.0, -20.0), (50.0, 90.0));
    let q = point(h, (75.0, 61.0));
    let spline = h
        .app
        .run(
            "sketch.spline",
            json!({"points": [[40, 4], [55, 20], [60, -10]], "mode": "control_point"}),
        )
        .unwrap();
    let spline = EntityId(spline["entities"][0].as_u64().unwrap() as u32);
    let (_, l1_end) = h.sk().endpoints(l1).unwrap();
    // Curvature needs the curves to meet end to end.
    let first = match &h.sk().entities[&spline] {
        Entity::Spline { points, .. } => points[0],
        _ => unreachable!(),
    };
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "coincident", "entities": [l1_end.0, first.0]}),
        )
        .unwrap();
    h.frame(vec![]);
    Scene {
        l1,
        l2,
        c1,
        c2,
        p,
        q,
        axis,
        spline,
    }
}

/// Is `err` within the tolerance of the panel audit (`1e-9`)?
fn within(what: &str, err: f64) -> Result<(), String> {
    if err < 1e-9 {
        Ok(())
    } else {
        Err(format!("{what} is off by {err:e}"))
    }
}

/// Does the solved geometry hold what `tool` asked of the picks of
/// [`panel_picks`]? (Fix is checked by dragging the circle.)
fn relation(h: &Harness, tool: ConstraintTool, s: &Scene) -> Result<(), String> {
    use ConstraintTool as T;
    match tool {
        T::HorizontalVertical => {
            let (a, b) = seg(h, s.l1);
            within("the height of the two ends", (a.y - b.y).abs())
        }
        T::Coincident => within(
            "the point's distance to the line",
            off_line(h, at(h, s.p), s.l2),
        ),
        T::Tangent => within(
            "the line's distance to the centre minus the radius",
            (off_line(h, centre(h, s.c2), s.l2) - radius(h, s.c2)).abs(),
        ),
        T::Equal => within("the length", (length(h, s.l1) - length(h, s.l2)).abs()),
        T::Parallel => within(
            "the cross product of the directions",
            unit(h, s.l1).perp_dot(unit(h, s.l2)).abs(),
        ),
        T::Perpendicular => within(
            "the dot product of the directions",
            unit(h, s.l1).dot(unit(h, s.axis)).abs(),
        ),
        T::Fix => Ok(()),
        T::Midpoint => {
            let (a, b) = seg(h, s.l2);
            within(
                "the point's distance to the middle",
                at(h, s.p).distance((a + b) * 0.5),
            )
        }
        T::Concentric => within(
            "the distance of the centres",
            centre(h, s.c1).distance(centre(h, s.c2)),
        ),
        T::Collinear => {
            let (a, b) = seg(h, s.l2);
            within(
                "the second line's distance to the first's carrier",
                off_line(h, a, s.l1).max(off_line(h, b, s.l1)),
            )
        }
        T::Symmetry => within(
            "the second point's distance to the mirror image of the first",
            mirror(h, s.axis, at(h, s.p)).distance(at(h, s.q)),
        ),
        T::Curvature => {
            let (_, end) = seg(h, s.l1);
            let g = h.sk().curve(s.spline).ok_or("the spline has no curve")?;
            let cad_geom::Curve2::BSpline(n) = &g.curve else {
                return Err("the spline is not a B-spline".into());
            };
            let d = n.derivs(g.interval.t0, 2);
            let (d1, d2) = (d[1].truncate(), d[2].truncate());
            let t = d1.normalize();
            let k = (d2 - t * d2.dot(t)) / d1.length_squared();
            within("the joint", end.distance(g.curve.eval(g.interval.t0)))?;
            within(
                "the cross product of the line and the spline's start tangent",
                unit(h, s.l1).perp_dot(t).abs(),
            )?;
            if unit(h, s.l1).dot(t) <= 0.0 {
                return Err("the spline turns back at the joint".into());
            }
            // A line has no curvature: neither has the spline where it joins.
            within("the spline's curvature at the joint", k.length())
        }
        other => Err(format!("{other:?} is not in the panel")),
    }
}

/// The selection each button of the panel is pressed with, and the
/// constraints it must add (written out here, not taken from
/// `constraint_tools`, so a button wired to the wrong constraint fails).
fn panel_picks(tool: ConstraintTool, s: &Scene) -> (Vec<EntityId>, Vec<ConstraintKind>) {
    use ConstraintKind as K;
    use ConstraintTool as T;
    match tool {
        T::HorizontalVertical => (vec![s.l1], vec![K::Horizontal(s.l1)]),
        // A point and a line: the point goes onto the line.
        T::Coincident => (vec![s.p, s.l2], vec![K::PointOnCurve(s.p, s.l2)]),
        T::Tangent => (vec![s.l2, s.c2], vec![K::Tangent(s.l2, s.c2)]),
        T::Equal => (vec![s.l1, s.l2], vec![K::Equal(s.l1, s.l2)]),
        T::Parallel => (vec![s.l1, s.l2], vec![K::Parallel(s.l1, s.l2)]),
        T::Perpendicular => (vec![s.l1, s.axis], vec![K::Perpendicular(s.l1, s.axis)]),
        T::Fix => (vec![s.c1], vec![K::Fix(s.c1)]),
        T::Midpoint => (vec![s.p, s.l2], vec![K::Midpoint(s.p, s.l2)]),
        T::Concentric => (vec![s.c1, s.c2], vec![K::Concentric(s.c1, s.c2)]),
        T::Collinear => (vec![s.l1, s.l2], vec![K::Collinear(s.l1, s.l2)]),
        T::Symmetry => (vec![s.p, s.q, s.axis], vec![K::Symmetric(s.p, s.q, s.axis)]),
        T::Curvature => (vec![s.l1, s.spline], vec![K::Curvature(s.l1, s.spline)]),
        other => panic!("{other:?} is not in the panel"),
    }
}

/// Every button of the CONSTRAINTS panel with a selection it completes:
/// exactly the constraint of the button goes in, on the selected entities,
/// in one undo step; the solved geometry holds the relation to `1e-9` (a
/// fixed circle stays where it is when its rim and its centre are
/// dragged); the sketch still solves; `Ctrl+Z` removes it exactly and
/// `Ctrl+Y` brings it back. With a selection it does not take, the button
/// starts the tool and changes nothing.
#[test]
fn audit_constraint_panel_buttons() {
    let mut problems = Vec::new();
    for tool in ConstraintTool::PANEL {
        let mut h = Harness::new();
        let s = scene(&mut h);
        let (selection, expected) = panel_picks(tool, &s);
        let p = s.p;
        let before = def(&h);
        let constraints_before = constraint_list(&h);
        let depth = h.undo_depth();
        select(&mut h, &selection);
        ribbon(&mut h, tool.name());
        h.frame(vec![]);
        let name = tool.name();
        if h.undo_depth() != depth + 1 {
            problems.push(format!(
                "{name}: {} undo steps (notice: {})",
                h.undo_depth() - depth,
                notice(&h)
            ));
            continue;
        }
        let now = constraint_list(&h);
        let added: Vec<ConstraintKind> = now
            .iter()
            .filter(|(id, _)| constraints_before.iter().all(|(b, _)| b != id))
            .map(|(_, k)| k.clone())
            .collect();
        let kept = constraints_before
            .iter()
            .all(|c| now.iter().any(|n| n == c));
        if added != expected || !kept {
            problems.push(format!(
                "{name}: added {added:?}, expected {expected:?}{}",
                if kept {
                    ""
                } else {
                    " (and other constraints changed)"
                }
            ));
        }
        if let Err(e) = relation(&h, tool, &s) {
            problems.push(format!("{name}: {e}"));
        }
        if !solves(&h) {
            problems.push(format!("{name}: the sketch no longer solves"));
        }
        if tool == ConstraintTool::Fix {
            // The fixed circle stays where it is when its rim or its centre
            // is dragged, and the drags change nothing.
            h.key(Key::Escape);
            let (c0, r0) = (centre(&h, s.c1), radius(&h, s.c1));
            let fixed = def(&h);
            let fixed_depth = h.undo_depth();
            h.move_to(v(76.0, 30.0));
            if h.app.sketch.hover_entity != Some(s.c1) {
                problems.push(format!(
                    "{name}: the rim of the fixed circle is not under the cursor"
                ));
            }
            h.drag(v(76.0, 30.0), v(90.0, 50.0));
            h.move_to(c0);
            if h.app.sketch.hover_point != h.sk().center_of(s.c1) {
                problems.push(format!(
                    "{name}: the centre of the fixed circle is not under the cursor"
                ));
            }
            h.drag(c0, v(60.0, 10.0));
            let moved = centre(&h, s.c1)
                .distance(c0)
                .max((radius(&h, s.c1) - r0).abs());
            if moved > 1e-9 {
                problems.push(format!("{name}: the fixed circle moved by {moved:e}"));
            }
            if def(&h) != fixed || h.undo_depth() != fixed_depth {
                problems.push(format!(
                    "{name}: dragging the fixed circle changed the sketch ({} undo steps)",
                    h.undo_depth() as i64 - fixed_depth as i64
                ));
            }
        }
        let after = def(&h);
        h.key(Key::Escape);
        h.ctrl(Key::Z);
        if def(&h) != before {
            problems.push(format!("{name}: Ctrl+Z did not restore the sketch"));
        }
        h.ctrl(Key::Y);
        if def(&h) != after {
            problems.push(format!("{name}: Ctrl+Y did not bring the constraint back"));
        }
        h.ctrl(Key::Z);
        // A selection the constraint does not take (a lone point) starts
        // the tool and changes nothing.
        select(&mut h, &[p]);
        let depth = h.undo_depth();
        let before = def(&h);
        ribbon(&mut h, name);
        h.frame(vec![]);
        if tool != ConstraintTool::Fix {
            if h.app.sketch.tool != SketchTool::Constraint(tool) {
                problems.push(format!("{name}: the tool did not start"));
            }
            if def(&h) != before || h.undo_depth() != depth {
                problems.push(format!("{name}: a lone point changed the sketch"));
            }
        }
        h.key(Key::Escape);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The Dimension tool (`D`) on a line: the dimension and its typed value
/// are one undo step; the palette's AutoConstrain and the right-click Auto
/// Dimension each are one undo step that says what it added.
#[test]
fn audit_dimension_tool_and_the_automatic_constraints() {
    let mut h = Harness::new();
    background(&mut h);
    let l = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    h.frame(vec![]);
    let depth = h.undo_depth();
    h.key(Key::D);
    assert_eq!(h.app.sketch.tool, SketchTool::Dimension);
    h.click(v(20.0, 0.0));
    h.click(v(20.0, 12.0));
    h.type_digits("55");
    h.key(Key::Enter);
    let (s, e) = h.sk().endpoints(l).unwrap();
    let len = h.sk().point(s).unwrap().distance(h.sk().point(e).unwrap());
    assert!((len - 55.0).abs() < 1e-6, "length {len}");
    assert_eq!(h.undo_depth(), depth + 1, "dimension and value: one step");
    h.key(Key::Escape);
    // AutoConstrain on a hand-drawn corner.
    line(&mut h, (60.0, 0.0), (90.0, 0.002));
    line(&mut h, (90.003, 0.004), (90.0, 30.0));
    h.frame(vec![]);
    let depth = h.undo_depth();
    crate::sketch_settings::auto_constrain(&mut h.app, false);
    h.frame(vec![]);
    assert_eq!(h.undo_depth(), depth + 1);
    assert!(notice(&h).contains("AutoConstrain added"), "{}", notice(&h));
    assert!(solves(&h));
    // Auto Dimension from the right-click menu's action.
    let depth = h.undo_depth();
    crate::sketch_settings::auto_dimension(&mut h.app);
    h.frame(vec![]);
    assert_eq!(h.undo_depth(), depth + 1, "{}", notice(&h));
    assert!(
        notice(&h).contains("Auto Dimension added"),
        "{}",
        notice(&h)
    );
    assert!(solves(&h));
}

/// The lines a `sketch.rectangle` made.
fn rectangle(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> Vec<EntityId> {
    let r = h
        .app
        .run(
            "sketch.rectangle",
            json!({"corner1": [a.0, a.1], "corner2": [b.0, b.1]}),
        )
        .unwrap();
    r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| EntityId(e.as_u64().unwrap() as u32))
        .collect()
}

/// The line of `lines` whose middle is nearest `p`.
fn line_near(h: &Harness, lines: &[EntityId], p: Vec2) -> EntityId {
    *lines
        .iter()
        .min_by(|a, b| {
            let d = |l: &EntityId| {
                let (s, e) = seg(h, *l);
                ((s + e) * 0.5).distance(p)
            };
            d(a).total_cmp(&d(b))
        })
        .unwrap()
}

/// The middle of a line in the solved sketch.
fn middle(h: &Harness, l: EntityId) -> Vec2 {
    let (a, b) = seg(h, l);
    (a + b) * 0.5
}

/// Hovers a screen position (twice, so the hover is settled) and clicks.
fn click_screen(h: &mut Harness, p: egui::Pos2) {
    h.time += 0.6;
    h.frame(vec![Event::PointerMoved(p)]);
    h.frame(vec![Event::PointerMoved(p)]);
    h.button(p, true);
    h.button(p, false);
    h.frame(vec![]);
}

/// Types `text` into the focused value box and presses Enter.
fn type_and_enter(h: &mut Harness, text: &str) {
    h.frame(vec![]);
    h.frame(vec![]);
    h.frame(vec![Event::Text(text.into())]);
    h.frame(vec![Harness::key_event(Key::Enter, true)]);
    h.frame(vec![Harness::key_event(Key::Enter, false)]);
    h.frame(vec![]);
}

/// Where the label of a dimension was drawn in the last frame.
fn label_at(h: &Harness, cid: ConstraintId) -> Option<egui::Pos2> {
    h.app
        .sketch
        .dim_labels
        .iter()
        .find(|(c, _)| *c == cid)
        .map(|(_, r)| r.center())
}

/// The constraints of the solved sketch that `before` did not have.
fn new_constraints(h: &Harness, before: &[(ConstraintId, ConstraintKind)]) -> Vec<ConstraintId> {
    constraint_list(h)
        .into_iter()
        .filter(|(id, _)| before.iter().all(|(b, _)| b != id))
        .map(|(id, _)| id)
        .collect()
}

/// Checks what the application shows of the degrees of freedom against
/// `degrees_of_freedom` of the solved sketch (computed here, apart from the
/// solve): the status text on the canvas ("Fully constrained", or "N
/// degrees of freedom · P profile(s)"), the label of the properties panel
/// ("P profile(s) · N DOF") and the browser's red lock, shown exactly when
/// nothing is left free. `want` is what the step must have left.
fn shown_dof(h: &mut Harness, step: &str, want: usize, problems: &mut Vec<String>) {
    let key = ("lock", format!("sketch:{}", h.sketch.0));
    // Marks stay in the context's memory: drop the lock's, so it is there
    // after the next frames only when the browser drew it again.
    h.ctx
        .data_mut(|d| d.remove::<egui::Rect>(egui::Id::new(("ui_mark", key.clone()))));
    h.frame(vec![]);
    h.frame(vec![]);
    let solved = h
        .app
        .session
        .document
        .solved_sketch(h.sketch)
        .expect("solved sketch");
    let dof = cad_sketch::solver::degrees_of_freedom(&solved.sketch);
    let profiles = solved.profiles.len();
    if dof != want {
        problems.push(format!("{step}: {dof} degrees of freedom, expected {want}"));
    }
    let canvas = if dof == 0 {
        "Fully constrained".to_string()
    } else {
        // ("1 degree of freedom": the singular for one)
        let s = if dof == 1 { "" } else { "s" };
        format!("{dof} degree{s} of freedom \u{b7} {profiles} profile(s)")
    };
    let status: Vec<&str> = h
        .texts
        .iter()
        .map(|(t, _)| t.as_str())
        .filter(|t| {
            *t == "Fully constrained"
                || t.contains(" of freedom")
                || t.starts_with("Conflicting constraints")
        })
        .collect();
    if status != [canvas.as_str()] {
        problems.push(format!(
            "{step}: the canvas shows {status:?}, expected {canvas:?}"
        ));
    }
    let panel = format!("{profiles} profile(s) \u{b7} {dof} DOF");
    let labels: Vec<&str> = h
        .texts
        .iter()
        .map(|(t, _)| t.as_str())
        .filter(|t| t.ends_with(" DOF"))
        .collect();
    if labels != [panel.as_str()] {
        problems.push(format!(
            "{step}: the properties panel shows {labels:?}, expected {panel:?}"
        ));
    }
    let lock = ui::marked(&h.ctx, key).is_some();
    if lock != (dof == 0) {
        problems.push(format!(
            "{step}: with {dof} degrees of freedom the browser {} the red lock",
            if lock { "shows" } else { "does not show" }
        ));
    }
}

/// The degrees of freedom the application shows (canvas status, properties
/// panel, the browser's lock) while a free rectangle is constrained through
/// the UI to fully constrained, then freed again by deleting a dimension:
/// after every step they equal `degrees_of_freedom` of the solved sketch.
#[test]
fn audit_dof_display_follows_the_constraints() {
    let mut problems = Vec::new();
    let mut h = Harness::new();
    h.panels = true;
    h.frame(vec![]);
    h.frame(vec![]);
    let rect = rectangle(&mut h, (20.0, 20.0), (60.0, 50.0));
    shown_dof(&mut h, "a free rectangle", 4, &mut problems);
    // Coincident from the CONSTRAINTS panel, tool first: the origin, then a
    // corner of the rectangle.
    let depth = h.undo_depth();
    ribbon(&mut h, "Coincident");
    h.click(v(0.0, 0.0));
    h.click(v(20.0, 20.0));
    h.key(Key::Escape);
    if h.undo_depth() != depth + 1 {
        problems.push(format!(
            "Coincident: {} undo steps (notice: {})",
            h.undo_depth() as i64 - depth as i64,
            notice(&h)
        ));
    }
    shown_dof(&mut h, "a corner on the origin", 2, &mut problems);
    // The Dimension tool on the bottom line, then on the left line.
    h.key(Key::D);
    for (step, at, label, value, want) in [
        (
            "the width dimensioned",
            v(20.0, 0.0),
            v(20.0, -12.0),
            "50",
            1,
        ),
        (
            "the height dimensioned",
            v(0.0, 15.0),
            v(-12.0, 15.0),
            "25",
            0,
        ),
    ] {
        let depth = h.undo_depth();
        let l = line_near(&h, &rect, at);
        h.click(middle(&h, l));
        h.click(label);
        h.type_digits(value);
        h.key(Key::Enter);
        if h.undo_depth() != depth + 1 {
            problems.push(format!(
                "{step}: {} undo steps (notice: {})",
                h.undo_depth() as i64 - depth as i64,
                notice(&h)
            ));
        }
        shown_dof(&mut h, step, want, &mut problems);
    }
    h.key(Key::Escape);
    h.key(Key::Escape);
    // Select the height dimension by its label and delete it.
    let left = line_near(&h, &rect, v(0.0, 15.0));
    let height = h
        .sk()
        .constraints
        .iter()
        .find(|(_, c)| c.kind.is_dimension() && c.kind.references().contains(&left))
        .map(|(id, _)| *id)
        .expect("the height dimension");
    let label = label_at(&h, height).expect("the height dimension is drawn");
    click_screen(&mut h, label);
    if h.app.session.selection.sketch_constraints != [height] {
        problems.push(format!(
            "a click on the label selected {:?}",
            h.app.session.selection.sketch_constraints
        ));
    }
    let before = def(&h);
    let depth = h.undo_depth();
    h.key(Key::Delete);
    if h.sk().constraints.contains_key(&height) || h.undo_depth() != depth + 1 {
        problems.push(format!(
            "Delete on the selected dimension: {} undo steps, {}",
            h.undo_depth() as i64 - depth as i64,
            if h.sk().constraints.contains_key(&height) {
                "still there"
            } else {
                "gone"
            }
        ));
    }
    shown_dof(&mut h, "the height dimension deleted", 1, &mut problems);
    let after = def(&h);
    h.ctrl(Key::Z);
    if def(&h) != before {
        problems.push("Ctrl+Z did not bring the dimension back exactly".into());
    }
    shown_dof(&mut h, "the deletion undone", 0, &mut problems);
    h.ctrl(Key::Y);
    if def(&h) != after {
        problems.push("Ctrl+Y did not delete the dimension again".into());
    }
    shown_dof(&mut h, "the deletion redone", 1, &mut problems);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The expression and the name of a dimension.
fn dimension_expr(h: &Harness, cid: ConstraintId) -> (Option<String>, Option<String>) {
    let doc = &h.app.session.document;
    (
        doc.sketch(h.sketch)
            .unwrap()
            .dimension_expression(cid)
            .map(str::to_string),
        doc.dimension_name(h.sketch, cid).map(str::to_string),
    )
}

/// `parameter.list`'s row called `name`.
fn parameter_row(h: &mut Harness, name: &str) -> Option<Value> {
    let list = h.app.run("parameter.list", json!({})).unwrap();
    list["parameters"]
        .as_array()?
        .iter()
        .find(|p| p["name"] == json!(name))
        .cloned()
}

/// Named parameters through the Dimension tool (`w=12` in the
/// value box, an expression of it, the name of another dimension clicked
/// while the value box is open), each dimension one undo step; `Esc` in the
/// value box keeps the measured value and makes no parameter; the lines
/// follow when the parameter changes; `Ctrl+Z` steps back one dimension at
/// a time and `Ctrl+Y` brings them all back.
#[test]
fn audit_named_parameters_through_the_dimension_tool() {
    let mut problems = Vec::new();
    let mut h = Harness::new();
    background(&mut h);
    let a = line(&mut h, (0.0, 0.0), (40.0, 0.0));
    let b = line(&mut h, (0.0, 30.0), (25.0, 30.0));
    let c = line(&mut h, (0.0, 60.0), (30.0, 60.0));
    h.frame(vec![]);
    let lengths = |h: &Harness| [length(h, a), length(h, b), length(h, c)];
    let off = |got: [f64; 3], want: [f64; 3]| {
        got.iter()
            .zip(want)
            .map(|(g, w)| (g - w).abs())
            .fold(0.0, f64::max)
            > 1e-9
    };
    let mut defs = vec![def(&h)];
    let mut dims = Vec::new();
    // `w=99` typed, then Esc: the box closes and the dimension keeps the
    // measured value (spec 6.4); no parameter is made, the dimension is its
    // one undo step, nothing to redo.
    let before = constraint_list(&h);
    let depth = h.undo_depth();
    h.key(Key::D);
    h.click(v(20.0, 0.0));
    h.click(v(20.0, -10.0));
    h.frame(vec![]);
    h.frame(vec![]);
    h.frame(vec![Event::Text("w=99".into())]);
    h.key(Key::Escape);
    let added = new_constraints(&h, &before);
    let measured = added
        .first()
        .and_then(|d| h.sk().constraints[d].kind.value());
    if h.app.sketch.dim_edit.is_some()
        || added.len() != 1
        || measured.is_none_or(|m| (m - 40.0).abs() > 1e-9)
        || off(lengths(&h), [40.0, 25.0, 30.0])
        || h.undo_depth() != depth + 1
        || h.app.session.document.can_redo()
    {
        problems.push(format!(
            "w=99 then Esc: box open {}, {} constraints (value {measured:?}), lines {:?}, {} \
             undo steps",
            h.app.sketch.dim_edit.is_some(),
            added.len(),
            lengths(&h),
            h.undo_depth() as i64 - depth as i64
        ));
    }
    if parameter_row(&mut h, "w").is_some() {
        problems.push("w=99 then Esc made the parameter w".into());
    }
    h.key(Key::Escape);
    h.key(Key::Escape);
    h.ctrl(Key::Z);
    if def(&h) != defs[0] {
        problems.push("Ctrl+Z did not remove the dimension kept by Esc".into());
    }
    h.key(Key::D);
    // w=12 in the value box: a user parameter w = 12 mm, the dimension
    // bound to it.
    let before = constraint_list(&h);
    let depth = h.undo_depth();
    h.click(v(20.0, 0.0));
    h.click(v(20.0, -10.0));
    type_and_enter(&mut h, "w=12");
    let added = new_constraints(&h, &before);
    if added.len() != 1 || h.undo_depth() != depth + 1 {
        problems.push(format!(
            "w=12: {} constraints, {} undo steps (notice: {})",
            added.len(),
            h.undo_depth() as i64 - depth as i64,
            notice(&h)
        ));
    }
    let w = parameter_row(&mut h, "w");
    if w.as_ref().map(|p| {
        (
            p["kind"].clone(),
            p["expression"].clone(),
            p["value"].as_f64(),
        )
    }) != Some((json!("user"), json!("12 mm"), Some(12.0)))
    {
        problems.push(format!("w=12: the parameter list has w as {w:?}"));
    }
    let first = added.first().copied();
    if let Some(d) = first {
        let (expr, name) = dimension_expr(&h, d);
        if expr.as_deref() != Some("w") {
            problems.push(format!("w=12: the dimension's expression is {expr:?}"));
        }
        let row = name.as_deref().and_then(|n| parameter_row(&mut h, n));
        if row
            .as_ref()
            .map(|r| (r["kind"].clone(), r["bound"].clone()))
            != Some((json!("model"), json!(true)))
        {
            problems.push(format!("w=12: the dimension's model parameter is {row:?}"));
        }
        dims.push(d);
    }
    if off(lengths(&h), [12.0, 25.0, 30.0]) {
        problems.push(format!("w=12: the lines are {:?}", lengths(&h)));
    }
    defs.push(def(&h));
    // w*2 in the value box of the second line's dimension.
    let before = constraint_list(&h);
    let depth = h.undo_depth();
    h.click(v(12.5, 30.0));
    h.click(v(12.5, 42.0));
    type_and_enter(&mut h, "w*2");
    let added = new_constraints(&h, &before);
    if added.len() != 1 || h.undo_depth() != depth + 1 {
        problems.push(format!(
            "w*2: {} constraints, {} undo steps (notice: {})",
            added.len(),
            h.undo_depth() as i64 - depth as i64,
            notice(&h)
        ));
    }
    if let Some(d) = added.first() {
        let (expr, _) = dimension_expr(&h, *d);
        if !expr.as_deref().is_some_and(|e| e.contains('w')) {
            problems.push(format!("w*2: the dimension's expression is {expr:?}"));
        }
        dims.push(*d);
    }
    if off(lengths(&h), [12.0, 24.0, 30.0]) {
        problems.push(format!("w*2: the lines are {:?}", lengths(&h)));
    }
    defs.push(def(&h));
    // The third line's dimension takes the first one's name: a click on the
    // first dimension while the value box is open ("click another dimension
    // to use its name").
    let before = constraint_list(&h);
    let depth = h.undo_depth();
    h.click(v(15.0, 60.0));
    h.click(v(15.0, 72.0));
    h.frame(vec![]);
    let first_name = first.and_then(|d| dimension_expr(&h, d).1);
    if let Some(p) = first.and_then(|d| label_at(&h, d)) {
        click_screen(&mut h, p);
    }
    let typed = h.app.sketch.dim_edit.as_ref().map(|e| e.text.clone());
    if first_name.is_none() || typed != first_name {
        problems.push(format!(
            "a click on the first dimension typed {typed:?}, not its name {first_name:?}"
        ));
    }
    h.frame(vec![Harness::key_event(Key::Enter, true)]);
    h.frame(vec![Harness::key_event(Key::Enter, false)]);
    h.frame(vec![]);
    let added = new_constraints(&h, &before);
    if added.len() != 1 || h.undo_depth() != depth + 1 {
        problems.push(format!(
            "the name of the first dimension: {} constraints, {} undo steps (notice: {})",
            added.len(),
            h.undo_depth() as i64 - depth as i64,
            notice(&h)
        ));
    }
    if let Some(d) = added.first() {
        let (expr, _) = dimension_expr(&h, *d);
        if first_name.is_none() || expr != first_name {
            problems.push(format!(
                "the third dimension's expression is {expr:?}, not {first_name:?}"
            ));
        }
        dims.push(*d);
    }
    if off(lengths(&h), [12.0, 24.0, 12.0]) {
        problems.push(format!(
            "the third dimension: the lines are {:?}",
            lengths(&h)
        ));
    }
    defs.push(def(&h));
    h.key(Key::Escape);
    h.key(Key::Escape);
    // w = 15: every line bound to it follows.
    let depth = h.undo_depth();
    h.app
        .run("parameter.set", json!({"name": "w", "expression": "15 mm"}))
        .unwrap();
    h.frame(vec![]);
    let w = parameter_row(&mut h, "w").and_then(|p| p["value"].as_f64());
    if w != Some(15.0) {
        problems.push(format!("w = 15: the parameter list has w = {w:?}"));
    }
    if off(lengths(&h), [15.0, 30.0, 15.0]) || h.undo_depth() != depth + 1 {
        problems.push(format!(
            "w = 15: the lines are {:?}, {} undo steps",
            lengths(&h),
            h.undo_depth() as i64 - depth as i64
        ));
    }
    // Ctrl+Z: first the parameter, then one dimension at a time.
    h.ctrl(Key::Z);
    if off(lengths(&h), [12.0, 24.0, 12.0]) {
        problems.push(format!(
            "Ctrl+Z after w = 15: the lines are {:?}",
            lengths(&h)
        ));
    }
    for (k, want) in [[12.0, 24.0, 30.0], [12.0, 25.0, 30.0], [40.0, 25.0, 30.0]]
        .into_iter()
        .enumerate()
    {
        h.ctrl(Key::Z);
        let back = defs.len() - 2 - k;
        if def(&h) != defs[back] || off(lengths(&h), want) {
            problems.push(format!(
                "Ctrl+Z {}: not the sketch of {back} dimensions (lines {:?})",
                k + 2,
                lengths(&h)
            ));
        }
    }
    if parameter_row(&mut h, "w").is_some() {
        problems.push("Ctrl+Z on the first dimension left the parameter w".into());
    }
    for _ in 0..4 {
        h.ctrl(Key::Y);
    }
    if off(lengths(&h), [15.0, 30.0, 15.0])
        || dims.iter().any(|d| !h.sk().constraints.contains_key(d))
    {
        problems.push(format!(
            "Ctrl+Y four times: the lines are {:?}",
            lengths(&h)
        ));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Breaking the link of an offset: the Offset constraint's glyph selected
/// and `Delete`. The constraint goes, the offset curves stay, one undo step;
/// `Ctrl+Z` brings the link back exactly and `Ctrl+Y` breaks it again.
#[test]
fn audit_break_the_link_of_an_offset() {
    let mut problems = Vec::new();
    let mut h = Harness::new();
    background(&mut h);
    rectangle(&mut h, (20.0, 20.0), (80.0, 60.0));
    start(&mut h, "Offset");
    h.click(v(50.0, 20.0));
    h.click(v(50.0, 5.0));
    h.key(Key::Escape);
    h.key(Key::Escape);
    h.frame(vec![]);
    let offset = h
        .sk()
        .constraints
        .iter()
        .find(|(_, c)| matches!(c.kind, ConstraintKind::Offset(..)))
        .map(|(id, c)| (*id, c.clone()));
    let Some((cid, link)) = offset else {
        panic!("no offset (notice: {})", notice(&h));
    };
    let glyph = h
        .app
        .sketch
        .glyphs
        .iter()
        .find(|g| g.constraint == cid)
        .map(|g| g.rect.center())
        .expect("the offset's glyph is drawn");
    click_screen(&mut h, glyph);
    assert_eq!(
        h.app.session.selection.sketch_constraints,
        vec![cid],
        "a click on the glyph selects the offset"
    );
    let before = def(&h);
    let counts = Counts::of(&h);
    let depth = h.undo_depth();
    h.key(Key::Delete);
    if h.kinds()
        .iter()
        .any(|k| matches!(k, ConstraintKind::Offset(..)))
    {
        problems.push("Delete on the glyph left the Offset constraint".into());
    }
    let now = Counts::of(&h);
    if (now.lines, now.arcs) != (counts.lines, counts.arcs) {
        problems.push(format!(
            "the offset curves did not stay: {now:?}, {counts:?} before"
        ));
    }
    if h.undo_depth() != depth + 1 {
        problems.push(format!(
            "breaking the link: {} undo steps",
            h.undo_depth() as i64 - depth as i64
        ));
    }
    if !solves(&h) {
        problems.push("the sketch no longer solves".into());
    }
    let after = def(&h);
    h.ctrl(Key::Z);
    if def(&h) != before || h.sk().constraints.get(&cid) != Some(&link) {
        problems.push("Ctrl+Z did not bring the link back exactly".into());
    }
    h.ctrl(Key::Y);
    if def(&h) != after {
        problems.push("Ctrl+Y did not break the link again".into());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The constraint names of `cs` (sorted), for comparing a paste with its
/// source.
fn sorted_names(cs: &[(ConstraintId, ConstraintKind)]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = cs.iter().map(|(_, k)| k.name()).collect();
    out.sort_unstable();
    out
}

/// `Ctrl+C`, `Ctrl+V` and `Ctrl+X` on selected sketch geometry as audit
/// rows (the keys and menus themselves are in `clipboard_tests`): a copy
/// changes nothing and leaves no undo step; a paste adds the copied curves
/// with their internal constraints as one undo step that `Ctrl+Z` removes
/// exactly and `Ctrl+Y` brings back; `Esc` in the Move/Copy that follows a
/// paste (the paste has no placement of its own: it lands at once) keeps
/// the paste and leaves nothing to redo; a cut is one undo step that
/// `Ctrl+Z` restores exactly.
#[test]
fn audit_cut_copy_and_paste_of_sketch_geometry() {
    let mut problems = Vec::new();
    let mut h = Harness::new();
    background(&mut h);
    let rect = rectangle(&mut h, (20.0, 20.0), (60.0, 50.0));
    for l in &rect[..2] {
        h.app
            .run(
                "sketch.constrain",
                json!({"kind": "length", "entities": [l.0]}),
            )
            .unwrap();
    }
    h.frame(vec![]);
    // The rectangle with its points, and the constraints among them.
    let mut source: Vec<EntityId> = rect.clone();
    for l in &rect {
        source.extend(h.sk().entities[l].points());
    }
    let internal: Vec<(ConstraintId, ConstraintKind)> = constraint_list(&h)
        .into_iter()
        .filter(|(_, k)| k.references().iter().all(|e| source.contains(e)))
        .collect();
    assert_eq!(
        internal
            .iter()
            .filter(|(_, k)| matches!(k, ConstraintKind::Length(..)))
            .count(),
        2,
        "the rectangle's own constraints: {internal:?}"
    );
    let mut source_lengths: Vec<f64> = rect.iter().map(|l| length(&h, *l)).collect();
    source_lengths.sort_by(f64::total_cmp);
    let before = def(&h);
    let depth = h.undo_depth();
    // Ctrl+C: the clipboard holds the rectangle; nothing else changes.
    select(&mut h, &rect);
    h.ctrl(Key::C);
    if h.app.session.clipboard.is_none() {
        problems.push(format!("Ctrl+C: nothing copied (notice: {})", notice(&h)));
    }
    if def(&h) != before || h.undo_depth() != depth || h.app.session.document.can_redo() {
        problems.push(format!(
            "Ctrl+C changed the sketch or the undo history ({} undo steps)",
            h.undo_depth() as i64 - depth as i64
        ));
    }
    // Ctrl+V: the copies and their internal constraints, one undo step.
    let entities_before: Vec<EntityId> = h.sk().entities.keys().copied().collect();
    let constraints_before = constraint_list(&h);
    h.ctrl(Key::V);
    if h.undo_depth() != depth + 1 {
        problems.push(format!(
            "Ctrl+V: {} undo steps",
            h.undo_depth() as i64 - depth as i64
        ));
    }
    let new: Vec<EntityId> = h
        .sk()
        .entities
        .keys()
        .copied()
        .filter(|e| !entities_before.contains(e))
        .collect();
    let mut pasted_lengths: Vec<f64> = h
        .lines()
        .iter()
        .filter(|(id, _, _)| new.contains(id))
        .map(|(_, a, b)| a.distance(*b))
        .collect();
    pasted_lengths.sort_by(f64::total_cmp);
    let same_size = pasted_lengths.len() == source_lengths.len()
        && pasted_lengths
            .iter()
            .zip(&source_lengths)
            .all(|(p, s)| (p - s).abs() < 1e-9);
    if !same_size {
        problems.push(format!(
            "Ctrl+V: pasted lines {pasted_lengths:?}, copied {source_lengths:?}"
        ));
    }
    let pasted_constraints: Vec<(ConstraintId, ConstraintKind)> = constraint_list(&h)
        .into_iter()
        .filter(|(id, _)| constraints_before.iter().all(|(b, _)| b != id))
        .collect();
    if pasted_constraints
        .iter()
        .any(|(_, k)| k.references().iter().any(|e| !new.contains(e)))
    {
        problems.push(format!(
            "Ctrl+V: pasted constraints reach outside the paste: {pasted_constraints:?}"
        ));
    }
    if sorted_names(&pasted_constraints) != sorted_names(&internal) {
        problems.push(format!(
            "Ctrl+V: pasted constraints {:?}, the copy's own {:?}",
            sorted_names(&pasted_constraints),
            sorted_names(&internal)
        ));
    }
    let pasted = def(&h);
    // Esc ends the Move/Copy that started on the paste: the paste stays.
    h.key(Key::Escape);
    if h.app.sketch.tool != SketchTool::Select
        || def(&h) != pasted
        || h.undo_depth() != depth + 1
        || h.app.session.document.can_redo()
    {
        problems.push(format!(
            "Esc after Ctrl+V: tool {:?}, {} undo steps, the paste {}",
            h.app.sketch.tool,
            h.undo_depth() as i64 - depth as i64,
            if def(&h) == pasted { "kept" } else { "changed" }
        ));
    }
    h.ctrl(Key::Z);
    if def(&h) != before {
        problems.push("Ctrl+Z did not remove the paste exactly".into());
    }
    h.ctrl(Key::Y);
    if def(&h) != pasted {
        problems.push("Ctrl+Y did not bring the paste back".into());
    }
    h.ctrl(Key::Z);
    // A paste dragged half way in its Move/Copy, then Esc: the move is
    // cancelled, the paste stays, nothing is left to redo.
    select(&mut h, &rect);
    h.ctrl(Key::C);
    h.ctrl(Key::V);
    let pasted = def(&h);
    let pasted_depth = h.undo_depth();
    let bottom = h
        .lines()
        .iter()
        .filter(|(id, _, _)| !entities_before.contains(id))
        .map(|(_, a, b)| (*a + *b) * 0.5)
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("a pasted line");
    h.drag(bottom, bottom + Vec2::new(40.0, 60.0));
    if def(&h) == pasted {
        problems.push("dragging the paste in its Move/Copy did not move it".into());
    }
    h.key(Key::Escape);
    if def(&h) != pasted || h.undo_depth() != pasted_depth || h.app.session.document.can_redo() {
        problems.push(format!(
            "Esc after dragging the paste: the paste {}, {} undo steps, redo {}",
            if def(&h) == pasted {
                "is back in place"
            } else {
                "moved"
            },
            h.undo_depth() as i64 - pasted_depth as i64,
            h.app.session.document.can_redo()
        ));
    }
    h.key(Key::Escape);
    h.ctrl(Key::Z);
    if def(&h) != before {
        problems.push("Ctrl+Z did not remove the second paste exactly".into());
    }
    // Ctrl+X: the rectangle and its constraints go in one undo step.
    select(&mut h, &rect);
    let depth = h.undo_depth();
    h.ctrl(Key::X);
    let gone = rect.iter().all(|l| !h.sk().entities.contains_key(l))
        && internal
            .iter()
            .all(|(id, _)| !h.sk().constraints.contains_key(id));
    if !gone || h.undo_depth() != depth + 1 {
        problems.push(format!(
            "Ctrl+X: {} undo steps, the rectangle {}",
            h.undo_depth() as i64 - depth as i64,
            if gone { "gone" } else { "still there" }
        ));
    }
    let cut = def(&h);
    h.ctrl(Key::Z);
    if def(&h) != before {
        problems.push("Ctrl+Z did not restore the cut exactly".into());
    }
    h.ctrl(Key::Y);
    if def(&h) != cut {
        problems.push("Ctrl+Y did not cut again".into());
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Frame times of the sketch with a large constrained drawing: a frame with
/// nothing happening, hovering, and a drag of a point through the solver.
#[test]
#[ignore = "timings: cargo test -p cad-app audit_modify_frame_times -- --ignored --nocapture"]
fn audit_modify_frame_times() {
    for n in [500usize, 2000] {
        let mut h = Harness::new();
        // A grid of dimensioned rectangles: n lines, constrained.
        let per_row = 25;
        let mut first = None;
        for k in 0..n / 4 {
            let (col, row) = ((k % per_row) as f64, (k / per_row) as f64);
            let a = (-150.0 + col * 12.0, -150.0 + row * 9.0);
            let r = h
                .app
                .run(
                    "sketch.rectangle",
                    json!({"corner1": [a.0, a.1], "corner2": [a.0 + 8.0, a.1 + 5.0]}),
                )
                .unwrap();
            let l0 = r["entities"][0].as_u64().unwrap();
            let l1 = r["entities"][1].as_u64().unwrap();
            for (l, v) in [(l0, 8.0), (l1, 5.0)] {
                h.app
                    .run(
                        "sketch.constrain",
                        json!({"kind": "length", "entities": [l], "value": v}),
                    )
                    .unwrap();
            }
            first.get_or_insert(l0);
        }
        h.frame(vec![]);
        let time = |h: &mut Harness, f: &mut dyn FnMut(&mut Harness)| {
            let t = Instant::now();
            f(h);
            t.elapsed().as_secs_f64() * 1e3
        };
        let idle = time(&mut h, &mut |h| {
            for _ in 0..5 {
                h.frame(vec![]);
            }
        }) / 5.0;
        let hover = time(&mut h, &mut |h| {
            for k in 0..5 {
                h.move_to(v(-140.0 + k as f64, -150.0));
            }
        }) / 5.0;
        let l = EntityId(first.unwrap() as u32);
        let (s, _) = h.sk().endpoints(l).unwrap();
        let from = h.sk().point(s).unwrap();
        let drag = time(&mut h, &mut |h| {
            h.drag(from, from + cad_math::Vec2::new(5.0, 5.0));
        });
        eprintln!(
            "{n} lines: idle frame {idle:.1} ms, hover frame {hover:.1} ms, drag gesture {drag:.1} ms"
        );
        assert!(solves(&h));
        let _ = Action::Unavailable;
    }
}
