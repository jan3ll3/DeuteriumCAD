//! Random clicking: every tool gets sixty pointer moves, clicks, drags,
//! key presses and right-clicks over a sketch with lines, arcs, a circle, a
//! spline and a polygon. Nothing may panic, the sketch must stay solvable and
//! stale references must not survive an undo.
//!
//! The sequence is the same on every run. `STRESS_SEEDS=20 cargo test -p
//! cad-app random_clicking` runs that many different sequences instead of
//! one, which is how crashes in the drawing code are found; a failure names
//! its seed, and `STRESS_SEED=0x...` replays just that one. Adding
//! `STRESS_TRACE=1` (and `--nocapture`) prints every step of the replay:
//! the action, the tool it left active, the solver state and the
//! constraints it added.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_tools::{
    ArcMode, CircleMode, LineMode, PolygonMode, ProjectMode, RectangleMode, SlotMode, SplineMode,
};
use cad_math::Vec2;
use cad_sketch::{ConstraintId, SolveStatus};
use egui::{Event, Key, Modifiers, PointerButton};
use serde_json::json;

/// xorshift64: the same sequence on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn tracing() -> bool {
    std::env::var_os("STRESS_TRACE").is_some()
}

/// What a step did: the undo depth, the tool left active, how the sketch
/// solves and the constraints it gained.
fn trace_step(h: &Harness, tool: &SketchTool, n: usize, before: &[ConstraintId]) {
    let gained: Vec<_> = h
        .sk()
        .constraints
        .iter()
        .filter(|(id, _)| !before.contains(id))
        .map(|(id, c)| (id.0, c.kind.clone()))
        .collect();
    let solve = h
        .app
        .session
        .document
        .solved_sketch(h.sketch)
        .map(|s| (s.solve.status, s.solve.dof, s.solve.redundant));
    eprintln!(
        "{tool:?} step {n}: depth {} tool {:?} solve {solve:?} gained {gained:?}",
        h.undo_depth(),
        h.app.sketch.tool
    );
}

const TOOLS: &[SketchTool] = &[
    SketchTool::Select,
    SketchTool::Line(LineMode::TwoPoint),
    SketchTool::Line(LineMode::Midpoint),
    SketchTool::Rectangle(RectangleMode::TwoPoint),
    SketchTool::Rectangle(RectangleMode::ThreePoint),
    SketchTool::Rectangle(RectangleMode::Center),
    SketchTool::Circle(CircleMode::CenterDiameter),
    SketchTool::Circle(CircleMode::TwoPoint),
    SketchTool::Circle(CircleMode::ThreePoint),
    SketchTool::Circle(CircleMode::TwoTangent),
    SketchTool::Circle(CircleMode::ThreeTangent),
    SketchTool::Arc(ArcMode::ThreePoint),
    SketchTool::Arc(ArcMode::CenterPoint),
    SketchTool::Arc(ArcMode::Tangent),
    SketchTool::Spline(SplineMode::FitPoint),
    SketchTool::Spline(SplineMode::ControlPoint),
    SketchTool::Point,
    SketchTool::Polygon(PolygonMode::Inscribed),
    SketchTool::Polygon(PolygonMode::Edge),
    SketchTool::Slot(SlotMode::CenterToCenter),
    SketchTool::Slot(SlotMode::ThreePointArc),
    SketchTool::Slot(SlotMode::CenterPointArc),
    SketchTool::Ellipse,
    SketchTool::Dimension,
    SketchTool::Project(ProjectMode::Project),
    SketchTool::Project(ProjectMode::Intersect),
    SketchTool::Project(ProjectMode::Include),
    SketchTool::Fillet,
    SketchTool::Chamfer,
    SketchTool::Trim,
    SketchTool::Extend,
    SketchTool::Break,
    SketchTool::Offset,
    SketchTool::Mirror,
    SketchTool::RectangularPattern,
    SketchTool::CircularPattern,
    SketchTool::Scale,
    SketchTool::Move,
];

fn scene() -> Harness {
    let mut h = Harness::new();
    let run = |h: &mut Harness, name: &str, args: serde_json::Value| {
        h.app.run(name, args).unwrap();
    };
    run(
        &mut h,
        "sketch.rectangle",
        json!({"corner1": [-60.0, -40.0], "corner2": [60.0, 40.0]}),
    );
    run(
        &mut h,
        "sketch.line",
        json!({"start": [-80.0, 0.0], "end": [80.0, 20.0]}),
    );
    run(
        &mut h,
        "sketch.circle",
        json!({"center": [0.0, 0.0], "radius": 25.0}),
    );
    run(
        &mut h,
        "sketch.arc",
        json!({"center": [30.0, -60.0], "start": [50.0, -60.0], "end": [30.0, -40.0]}),
    );
    run(
        &mut h,
        "sketch.spline",
        json!({"points": [[-70.0, 60.0], [-30.0, 80.0], [20.0, 55.0], [70.0, 75.0]]}),
    );
    run(
        &mut h,
        "sketch.polygon",
        json!({"center": [-30.0, -20.0], "radius": 10.0, "sides": 5}),
    );
    h
}

fn random_point(h: &Harness, rng: &mut Rng) -> Vec2 {
    // Half of the time on a point of the sketch, else anywhere around it.
    let pts: Vec<Vec2> = h.sk().points().map(|(_, p)| p).collect();
    if !pts.is_empty() && rng.below(2) == 0 {
        let p = pts[rng.below(pts.len())];
        return v(
            p.x + (rng.unit() - 0.5) * 2.0,
            p.y + (rng.unit() - 0.5) * 2.0,
        );
    }
    v(rng.unit() * 200.0 - 100.0, rng.unit() * 160.0 - 80.0)
}

fn secondary(pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn step(h: &mut Harness, rng: &mut Rng) {
    let p = random_point(h, rng);
    let action = rng.below(17);
    if tracing() {
        eprintln!("    action {action} at {p:?}");
    }
    match action {
        0..=4 => h.move_to(p),
        5..=7 => h.click(p),
        8 => {
            let q = random_point(h, rng);
            h.drag(p, q);
        }
        9 => h.key(Key::Escape),
        10 => h.key(Key::Enter),
        11 => {
            h.move_to(p);
            h.type_digits(["5", "12.5", "0", "-3", "45"][rng.below(5)]);
        }
        12 => {
            h.modifiers = Modifiers::SHIFT;
            h.click(p);
            h.modifiers = Modifiers::NONE;
        }
        // Ctrl-click, a window dragged with Ctrl held, and the selection
        // mode keys.
        13 => h.click_with(p, Modifiers::COMMAND),
        14 => {
            let q = random_point(h, rng);
            h.drag_with(p, q, Modifiers::COMMAND);
        }
        15 => h.key([Key::Num1, Key::Num2, Key::Num3][rng.below(3)]),
        _ => {
            let s = h.pos(p);
            h.frame(vec![Event::PointerMoved(s)]);
            h.frame(vec![secondary(s, true)]);
            h.frame(vec![secondary(s, false)]);
            h.frame(vec![]);
            // Close the menu again (the next click would do it too).
            h.key(Key::Escape);
        }
    }
}

fn check(h: &Harness, what: &str) {
    let Some(s) = h.app.session.document.solved_sketch(h.sketch) else {
        panic!("{what}: no solved sketch");
    };
    assert_ne!(
        s.solve.status,
        SolveStatus::NotConverged,
        "{what}: the sketch no longer solves: {:?}",
        s.solve
    );
    // Whatever the tools hold on to exists.
    let exists = |e: &cad_sketch::EntityId| s.sketch.entities.contains_key(e);
    assert!(
        h.app.sketch.curves.iter().all(exists),
        "{what}: stale picks"
    );
    if let Some(c) = h.app.sketch.modify.corner {
        assert!(exists(&c), "{what}: stale corner");
    }
    assert!(
        h.app.sketch.curves.len() <= 3,
        "{what}: {} picks",
        h.app.sketch.curves.len()
    );
    assert!(
        h.app.session.selection.sketch_entities.iter().all(exists),
        "{what}: stale selection"
    );
}

#[test]
fn random_clicking_with_every_tool_never_panics_or_breaks_the_sketch() {
    if let Ok(text) = std::env::var("STRESS_SEED") {
        let text = text.trim();
        let seed = match text.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16),
            None => text.parse(),
        };
        return random_clicking(seed.expect("STRESS_SEED is a number"));
    }
    let seeds: u64 = std::env::var("STRESS_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    for seed in 0..seeds {
        random_clicking(0x9E37_79B9_7F4A_7C15 ^ seed.wrapping_mul(0x1234_5678_9ABC_DEF1));
    }
}

fn random_clicking(seed: u64) {
    let mut rng = Rng(seed);
    for (i, tool) in TOOLS.iter().enumerate() {
        let mut h = scene();
        h.app.sketch.options.snap_to_grid = i % 2 == 0;
        let base = h.undo_depth();
        h.tool(*tool);
        for n in 0..60 {
            let before = tracing().then(|| h.sk().constraints.keys().copied().collect::<Vec<_>>());
            step(&mut h, &mut rng);
            if let Some(before) = before {
                trace_step(&h, tool, n, &before);
            }
            // Some selected entities for the tools that work on a selection.
            if n % 30 == 5 {
                let ids: Vec<u32> = h.sk().entities.keys().take(4).map(|e| e.0).collect();
                let _ = h.app.run("select.set", json!({"entities": ids}));
            }
            check(&h, &format!("{tool:?} step {n} (seed {seed:#x})"));
        }
        // Undo everything the tool did: the references it keeps must not dangle.
        // Redo goes back only as far as undo came: a drag that was rolled back
        // for over-constraining the sketch leaves its attempt on the redo stack.
        let mut undone = 0;
        while h.undo_depth() > base {
            h.app.run("document.undo", json!({})).unwrap();
            undone += 1;
            h.frame(vec![]);
            h.frame(vec![]);
            check(&h, &format!("{tool:?} after undo (seed {seed:#x})"));
        }
        for _ in 0..undone {
            h.app.run("document.redo", json!({})).unwrap();
            h.frame(vec![]);
            check(&h, &format!("{tool:?} after redo (seed {seed:#x})"));
        }
    }
}
