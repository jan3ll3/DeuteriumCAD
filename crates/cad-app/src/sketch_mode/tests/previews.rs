//! Pictures of the modify tools, the pattern dialogs and the right-click
//! menu for review, drawn by the real application on the CPU. They are
//! written only when `DEUTERIUMCAD_PREVIEW_DIR` names a directory:
//! `DEUTERIUMCAD_PREVIEW_DIR=target/preview cargo test -p cad-app preview_sketch`.

use crate::app::CadApp;
use crate::headless::{self, Headless, pointer_button, pointer_move};
use crate::sketch_mode::{SketchTool, active_frame, to_screen};
use crate::sketch_tools::{CircleMode, LineMode, SlotMode};
use cad_math::Vec2;
use egui::{Event, Key, Modifiers, PointerButton};
use serde_json::json;
use std::path::Path;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

struct Scene {
    h: Headless,
    app: CadApp,
}

impl Scene {
    fn new() -> Self {
        let (mut h, mut app) = headless::new_app(1.0);
        headless::enter_sketch(&mut h, &mut app);
        app.camera.distance = 330.0;
        app.look_at_sketch();
        app.sketch.options.snap_to_grid = false;
        h.settle(&mut app, 3);
        Self { h, app }
    }

    fn pos(&self, uv: Vec2) -> egui::Pos2 {
        let (_, frame) = active_frame(&self.app).expect("sketch");
        to_screen(&self.app, &frame, uv, self.app.viewport_rect, 1.0).expect("on screen")
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.h.app_frame_with(&mut self.app, events);
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn line(&mut self, a: (f64, f64), b: (f64, f64)) -> serde_json::Value {
        self.app
            .run(
                "sketch.line",
                json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
            )
            .unwrap()["entities"][0]
            .clone()
    }

    fn move_to(&mut self, uv: Vec2) {
        let p = self.pos(uv);
        self.frame(vec![pointer_move(p.x, p.y)]);
    }

    fn click(&mut self, uv: Vec2) {
        let p = self.pos(uv);
        self.frame(vec![pointer_move(p.x, p.y)]);
        self.frame(vec![pointer_button(p.x, p.y, true)]);
        self.frame(vec![pointer_button(p.x, p.y, false)]);
        self.frame(vec![]);
    }

    fn right_click(&mut self, uv: Vec2) {
        let p = self.pos(uv);
        self.frame(vec![pointer_move(p.x, p.y)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos: p,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.settle();
    }

    fn tool(&mut self, t: SketchTool) {
        self.app.sketch.set_tool(t);
        self.settle();
    }

    fn shot(&mut self, dir: &Path, name: &str) {
        // The viewport area, without the browser and properties panels.
        let img = self.h.app_frame(&mut self.app);
        let r = self.app.viewport_rect;
        img.crop(
            r.min.x as usize,
            r.min.y as usize,
            r.width() as usize,
            r.height() as usize,
        )
        .save_png(&dir.join(format!("{name}.png")), 1);
    }
}

#[test]
fn preview_sketch_tools() {
    let Some(dir) = headless::output_dir() else {
        return;
    };
    let _ = Key::Escape;

    // Fillet: two picks, the radius box, the preview.
    let mut s = Scene::new();
    s.line((-60.0, -40.0), (60.0, -40.0));
    s.line((-60.0, -40.0), (-60.0, 60.0));
    s.tool(SketchTool::Fillet);
    s.click(v(10.0, -40.0));
    s.move_to(v(-60.0, 20.0));
    s.shot(&dir, "fillet-hover");
    s.click(v(-60.0, 20.0));
    s.move_to(v(0.0, 20.0));
    s.shot(&dir, "fillet-radius");

    // Trim and extend hover previews.
    let mut s = Scene::new();
    s.line((-80.0, 0.0), (80.0, 0.0));
    s.line((-30.0, -50.0), (-30.0, 50.0));
    s.line((30.0, -50.0), (30.0, 50.0));
    s.tool(SketchTool::Trim);
    s.move_to(v(0.0, 0.0));
    s.shot(&dir, "trim-hover");
    let mut s2 = Scene::new();
    s2.line((-80.0, 0.0), (-20.0, 0.0));
    s2.line((40.0, -50.0), (40.0, 50.0));
    s2.tool(SketchTool::Extend);
    s2.move_to(v(-26.0, 0.0));
    s2.shot(&dir, "extend-hover");

    // Offset of a rectangle chain.
    let mut s = Scene::new();
    s.app
        .run(
            "sketch.rectangle",
            json!({"corner1": [-50.0, -30.0], "corner2": [50.0, 30.0]}),
        )
        .unwrap();
    s.tool(SketchTool::Offset);
    s.move_to(v(0.0, -30.0));
    s.shot(&dir, "offset-hover");
    s.click(v(0.0, -30.0));
    s.move_to(v(0.0, -55.0));
    s.shot(&dir, "offset-distance");

    // Rectangular pattern dialog.
    let mut s = Scene::new();
    let r = s
        .app
        .run(
            "sketch.circle",
            json!({"center": [-60.0, 0.0], "radius": 12.0}),
        )
        .unwrap();
    let c = r["entities"][0].clone();
    s.app.run("select.set", json!({"entities": [c]})).unwrap();
    s.tool(SketchTool::RectangularPattern);
    s.shot(&dir, "pattern-rectangular");
    let mut s = Scene::new();
    let c = s
        .app
        .run(
            "sketch.circle",
            json!({"center": [40.0, 0.0], "radius": 8.0}),
        )
        .unwrap()["entities"][0]
        .clone();
    s.app.run("select.set", json!({"entities": [c]})).unwrap();
    s.tool(SketchTool::CircularPattern);
    s.click(v(0.0, 0.0));
    s.shot(&dir, "pattern-circular");

    // The right-click menu with the Select tool and with a tool active.
    let mut s = Scene::new();
    s.line((-60.0, 0.0), (60.0, 20.0));
    s.right_click(v(-20.0, 40.0));
    s.shot(&dir, "menu-select");
    let mut s = Scene::new();
    let a = s.line((-60.0, 0.0), (60.0, 20.0));
    let b = s.line((-60.0, 40.0), (60.0, 50.0));
    s.app
        .run("select.set", json!({"entities": [a, b]}))
        .unwrap();
    s.tool(SketchTool::Line(LineMode::TwoPoint));
    s.right_click(v(-50.0, -20.0));
    s.shot(&dir, "menu-line-two-selected");

    // Chamfer with its option strip, Move/Copy with its boxes and ghost.
    let mut s = Scene::new();
    s.line((-60.0, -40.0), (60.0, -40.0));
    s.line((-60.0, -40.0), (-60.0, 60.0));
    s.tool(SketchTool::Chamfer);
    s.click(v(10.0, -40.0));
    s.click(v(-60.0, 20.0));
    s.move_to(v(0.0, 20.0));
    s.shot(&dir, "chamfer-strip");
    let mut s = Scene::new();
    let l = s.line((-60.0, -40.0), (60.0, -40.0));
    s.app.run("select.set", json!({"entities": [l]})).unwrap();
    s.tool(SketchTool::Move);
    s.move_to(v(0.0, 20.0));
    let a = s.pos(v(0.0, -40.0));
    let b = s.pos(v(30.0, -10.0));
    s.frame(vec![pointer_move(a.x, a.y)]);
    s.frame(vec![pointer_button(a.x, a.y, true)]);
    for i in 1..=5 {
        let t = i as f32 / 5.0;
        let p = a + (b - a) * t;
        s.frame(vec![pointer_move(p.x, p.y)]);
    }
    s.shot(&dir, "move-drag");

    // Tangent circle and ellipse.
    let mut s = Scene::new();
    s.line((-60.0, -40.0), (60.0, -40.0));
    s.line((-60.0, -40.0), (-60.0, 60.0));
    s.tool(SketchTool::Circle(CircleMode::TwoTangent));
    s.click(v(10.0, -40.0));
    s.click(v(-60.0, 20.0));
    s.move_to(v(-20.0, 0.0));
    s.shot(&dir, "tangent-circle");
    let mut s = Scene::new();
    s.tool(SketchTool::Ellipse);
    s.click(v(0.0, 0.0));
    s.click(v(50.0, 20.0));
    s.move_to(v(0.0, 15.0));
    s.shot(&dir, "ellipse");
    let mut s = Scene::new();
    s.tool(SketchTool::Slot(SlotMode::CenterPointArc));
    s.click(v(0.0, 0.0));
    s.click(v(50.0, 0.0));
    s.click(v(0.0, 50.0));
    s.move_to(v(-5.0, 60.0));
    s.shot(&dir, "arc-slot");
}

impl Scene {
    /// Presses at `a`, moves along `path` and leaves the button down.
    fn press_and_move(&mut self, a: Vec2, path: &[Vec2]) {
        let p = self.pos(a);
        self.frame(vec![pointer_move(p.x, p.y)]);
        self.frame(vec![pointer_button(p.x, p.y, true)]);
        for q in path {
            let q = self.pos(*q);
            self.frame(vec![pointer_move(q.x, q.y)]);
        }
    }
}

/// Pictures of the selection gestures, the Check icon, the tangent arc drag
/// and the palette sections of the Select and modify tools, for review.
#[test]
fn preview_selection_and_chains() {
    let Some(dir) = headless::output_dir() else {
        return;
    };
    let scene = || {
        let mut s = Scene::new();
        s.line((-60.0, 20.0), (-20.0, 20.0));
        s.line((-10.0, 20.0), (50.0, 20.0));
        s.app
            .run(
                "sketch.circle",
                json!({"center": [-30.0, -20.0], "radius": 12.0}),
            )
            .unwrap();
        s.line((10.0, -10.0), (70.0, -40.0));
        s
    };
    // A window dragged left to right (encloses) and right to left (crosses).
    let mut s = scene();
    s.press_and_move(
        v(-70.0, 35.0),
        &[v(-40.0, 10.0), v(-5.0, -10.0), v(15.0, -35.0)],
    );
    s.shot(&dir, "window-encloses");
    let mut s = scene();
    s.press_and_move(
        v(60.0, -45.0),
        &[v(40.0, -20.0), v(0.0, 5.0), v(-20.0, 30.0)],
    );
    s.shot(&dir, "window-crosses");
    // A lasso.
    let mut s = scene();
    s.app.sketch.select_mode = crate::sketch_mode::SelectMode::Freeform;
    s.press_and_move(
        v(-70.0, 35.0),
        &[
            v(-20.0, 38.0),
            v(0.0, 10.0),
            v(-10.0, -20.0),
            v(-40.0, -38.0),
            v(-65.0, -10.0),
        ],
    );
    s.shot(&dir, "lasso");
    // The palette of the Select tool, and of a modify tool.
    let mut s = scene();
    s.settle();
    s.shot(&dir, "select-palette");
    s.app.sketch.set_tool(SketchTool::Chamfer);
    s.settle();
    s.shot(&dir, "chamfer-palette");
    s.app.sketch.set_tool(SketchTool::Move);
    s.settle();
    s.shot(&dir, "move-palette");
    // A chain with the Check icon, and the arc being dragged out of it.
    let mut s = Scene::new();
    s.tool(SketchTool::Line(LineMode::TwoPoint));
    s.click(v(-60.0, -20.0));
    s.click(v(-20.0, -20.0));
    s.click(v(-20.0, 20.0));
    s.move_to(v(10.0, 30.0));
    s.shot(&dir, "chain-check-icon");
    s.press_and_move(
        v(-20.0, 20.0),
        &[v(-10.0, 25.0), v(5.0, 40.0), v(20.0, 55.0)],
    );
    s.shot(&dir, "chain-arc-drag");
    // The control point spline with its polygon and the icon.
    let mut s = Scene::new();
    s.tool(SketchTool::Spline(
        crate::sketch_tools::SplineMode::ControlPoint,
    ));
    s.click(v(-60.0, -20.0));
    s.click(v(-30.0, 30.0));
    s.click(v(10.0, 30.0));
    s.move_to(v(50.0, -20.0));
    s.shot(&dir, "control-spline");
    // The midpoint line being placed.
    let mut s = Scene::new();
    s.tool(SketchTool::Line(LineMode::Midpoint));
    s.click(v(0.0, 0.0));
    s.move_to(v(40.0, 25.0));
    s.shot(&dir, "midpoint-line");
}

/// Pictures of Move/Copy: the dialog with the manipulator, a turn being
/// dragged on the ring, Create Copy, Set Pivot and Point to Point (each
/// with a close-up of the manipulator).
#[test]
fn preview_move_copy() {
    use crate::sketch_mode::MoveMode;
    let Some(dir) = headless::output_dir() else {
        return;
    };
    let scene = |mode: MoveMode| {
        let mut s = Scene::new();
        s.app
            .run(
                "sketch.rectangle",
                json!({"corner1": [-80.0, -15.0], "corner2": [-40.0, 15.0]}),
            )
            .unwrap();
        s.line((-40.0, 15.0), (-10.0, 40.0));
        let ids: Vec<u32> = s
            .app
            .sketch_ref()
            .unwrap()
            .curves()
            .take(4)
            .map(|e| e.0)
            .collect();
        s.app.run("select.set", json!({"entities": ids})).unwrap();
        s.app.sketch.modify.opts.move_mode = mode;
        s.tool(SketchTool::Move);
        s
    };
    let shots = |s: &mut Scene, name: &str| {
        s.shot(&dir, name);
        let img = s.h.app_frame(&mut s.app);
        let o = s.pos(v(-60.0, 0.0));
        img.crop(o.x as usize - 120, o.y as usize - 120, 240, 240)
            .save_png(&dir.join(format!("{name}-closeup.png")), 3);
    };
    // Free Move, the pointer over the X arrow.
    let mut s = scene(MoveMode::FreeMove);
    let o = s.pos(v(-60.0, 0.0));
    s.frame(vec![pointer_move(o.x + 50.0, o.y)]);
    s.settle();
    shots(&mut s, "move-free");
    // The ring dragged, the selection turning (the line stretches).
    let mut s = scene(MoveMode::Rotate);
    let o = s.pos(v(-60.0, 0.0));
    let r = crate::sketch_mode::gizmo::RING;
    s.frame(vec![pointer_move(o.x + r, o.y)]);
    s.frame(vec![pointer_button(o.x + r, o.y, true)]);
    for deg in [10.0f32, 20.0, 30.0, 40.0] {
        let (sn, c) = deg.to_radians().sin_cos();
        s.frame(vec![pointer_move(o.x + r * c, o.y - r * sn)]);
    }
    shots(&mut s, "move-ring-drag");
    // Create Copy, translated.
    let mut s = scene(MoveMode::Translate);
    s.app.sketch.modify.opts.copy = true;
    s.move_to(v(60.0, -40.0));
    s.app.sketch.modify.mover.as_mut().unwrap().delta = v(30.0, -45.0);
    s.settle();
    s.shot(&dir, "move-copy");
    // Set Pivot.
    let mut s = scene(MoveMode::FreeMove);
    s.app.sketch.modify.mover.as_mut().unwrap().arm = crate::sketch_mode::modify::MoveArm::Pivot;
    s.move_to(v(-80.0, -15.0));
    s.settle();
    shots(&mut s, "move-pivot");
    // Point to Point: the origin picked, the target under the cursor.
    let mut s = scene(MoveMode::PointToPoint);
    s.click(v(-80.0, -15.0));
    s.move_to(v(10.0, -50.0));
    s.settle();
    s.shot(&dir, "move-point-to-point");
}
