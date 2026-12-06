//! The marking menu (7.6): a right-click in the viewport opens a ring
//! of eight commands around the cursor with the context (overflow) menu
//! under it.
//!
//! * First ring, clockwise from the top: Repeat, PressPull, Redo, Hole,
//!   Sketch, Move/Copy, Undo, Delete. Sketch opens the Sketch ring: Finish
//!   Sketch, 2-Point Rectangle, Fit Point Spline, Project, Line, Offset,
//!   Sketch Dimension, Center Diameter Circle; its centre goes back.
//! * Moving the pointer away from the centre highlights the wedge it points
//!   into; a click there (on the item or anywhere in its direction within
//!   the ring) runs it. A click in the centre, outside the ring and the
//!   overflow menu, or `Esc` closes the menu.
//! * The overflow menu is the sketch's context menu (`sketch_mode::menu`) or
//!   the model's; choosing an entry closes everything.
//!
//! A right-drag orbits (DeuteriumCAD's navigation), so the drag
//! gestures are opt-in (Edit > Preferences > Marking menu gestures, see
//! `marking_gesture`); and with no Hole feature yet Hole is shown disabled.
//! The eight wedges of the first ring are customisable (the preference
//! `marking_slots`): each runs a built-in item or any registered command.
//! In model mode the Sketch ring's tools first ask for the sketch plane.

use crate::app::CadApp;
use crate::sketch_mode::SketchTool;
use crate::sketch_tools::{CircleMode, LineMode, RectangleMode, SplineMode};
use egui::{Pos2, Rect, Stroke, Vec2, vec2};
use serde_json::json;

/// Distance of the items' centres from the centre, in points: the ring is
/// an ellipse, wider than high, so the wide items of the diagonals clear
/// the ones above and below them.
pub const RADIUS: f32 = 96.0;
/// Horizontal half-axis of the ring.
const RADIUS_X: f32 = 150.0;
/// Size of an item.
const ITEM: Vec2 = vec2(150.0, 24.0);
/// Radius of the centre circle.
const CENTER: f32 = 14.0;
/// Below this distance from the centre no wedge is highlighted.
const DEAD: f32 = 22.0;

/// Which ring is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    /// The first ring.
    First,
    /// The Sketch ring.
    Sketch,
}

/// The open marking menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkingMenu {
    /// The centre (where the right-click was).
    pub at: Pos2,
    /// The ring shown.
    pub ring: Ring,
    /// The frame it opened in: the click that opened it is not a choice.
    opened: u64,
}

/// What an item does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// Repeat the last sketch tool.
    Repeat(Option<SketchTool>),
    /// Press Pull (Extrude stands in, as for `Q`).
    PressPull,
    /// Redo.
    Redo,
    /// Hole (no Hole feature yet).
    Hole,
    /// Open the Sketch ring.
    SketchRing,
    /// Move/Copy.
    Move,
    /// Undo.
    Undo,
    /// Delete the selection.
    Delete,
    /// Finish the sketch.
    Finish,
    /// Start a sketch tool (in model mode, after the plane pick).
    Tool(SketchTool),
    /// A registered command assigned to a slot (name, title).
    Command(&'static str, &'static str),
}

impl Item {
    /// The caption.
    pub fn label(self) -> String {
        match self {
            Item::Repeat(Some(t)) => format!("Repeat {}", t.name()),
            Item::Repeat(None) => "Repeat last command".into(),
            Item::PressPull => "PressPull".into(),
            Item::Redo => "Redo".into(),
            Item::Hole => "Hole".into(),
            Item::SketchRing => "Sketch".into(),
            Item::Move => "Move/Copy".into(),
            Item::Undo => "Undo".into(),
            Item::Delete => "Delete".into(),
            Item::Finish => "Finish Sketch".into(),
            Item::Command(_, title) => title.into(),
            Item::Tool(t) => match t {
                SketchTool::Rectangle(RectangleMode::TwoPoint) => "2-Point Rectangle".into(),
                SketchTool::Spline(SplineMode::FitPoint) => "Fit Point Spline".into(),
                SketchTool::Circle(CircleMode::CenterDiameter) => "Center Diameter Circle".into(),
                SketchTool::Dimension => "Sketch Dimension".into(),
                SketchTool::Line(_) => "Line".into(),
                t => t.name().to_string(),
            },
        }
    }
}

/// The item a slot id stands for: one of the built-in ids of
/// [`cad_api::MARKING_BUILTINS`] or a command name; `None` for anything else.
pub fn slot_item(app: &CadApp, id: &str) -> Option<Item> {
    Some(match id {
        "repeat" => Item::Repeat(
            app.sketch
                .last_tool
                .filter(|_| app.session.active_sketch.is_some()),
        ),
        "press_pull" => Item::PressPull,
        "redo" => Item::Redo,
        "hole" => Item::Hole,
        "sketch" => Item::SketchRing,
        "move" => Item::Move,
        "undo" => Item::Undo,
        "delete" => Item::Delete,
        name => {
            let spec = cad_api::find_command(name)?;
            Item::Command(spec.name, spec.title)
        }
    })
}

/// The caption of a slot id in the preferences.
pub fn slot_label(id: &str) -> String {
    match id {
        "repeat" => "Repeat last command".into(),
        "press_pull" => "PressPull".into(),
        "redo" => "Redo".into(),
        "hole" => "Hole".into(),
        "sketch" => "Sketch (opens the Sketch ring)".into(),
        "move" => "Move/Copy".into(),
        "undo" => "Undo".into(),
        "delete" => "Delete".into(),
        name => cad_api::find_command(name).map_or_else(
            || format!("{name} (unknown)"),
            |c| format!("{} ({})", c.title, c.name),
        ),
    }
}

/// What the first ring's wedges name, clockwise from the top: the session's
/// slots, with the default item where one is missing or no longer a command.
pub fn slot_ids(app: &CadApp) -> [String; 8] {
    let slots = &app.session.prefs.marking_slots;
    std::array::from_fn(|i| {
        slots
            .get(i)
            .filter(|id| slot_item(app, id).is_some())
            .cloned()
            .unwrap_or_else(|| cad_api::MARKING_BUILTINS[i].to_string())
    })
}

/// The items of a ring, clockwise from the top.
pub fn items(app: &CadApp, ring: Ring) -> [Item; 8] {
    match ring {
        Ring::First => {
            let ids = slot_ids(app);
            std::array::from_fn(|i| slot_item(app, &ids[i]).unwrap_or(Item::Hole))
        }
        Ring::Sketch => [
            Item::Finish,
            Item::Tool(SketchTool::Rectangle(RectangleMode::TwoPoint)),
            Item::Tool(SketchTool::Spline(SplineMode::FitPoint)),
            Item::Tool(SketchTool::Project(Default::default())),
            Item::Tool(SketchTool::Line(LineMode::TwoPoint)),
            Item::Tool(SketchTool::Offset),
            Item::Tool(SketchTool::Dimension),
            Item::Tool(SketchTool::Circle(CircleMode::CenterDiameter)),
        ],
    }
}

/// Can the item run now?
fn enabled(app: &CadApp, item: Item) -> bool {
    let in_sketch = app.session.active_sketch.is_some();
    match item {
        Item::Repeat(t) => t.is_some(),
        Item::Hole => false,
        Item::Redo => app.session.document.can_redo(),
        Item::Undo => app.session.document.undo_depth() > 0,
        Item::Delete => {
            let s = &app.session.selection;
            !(s.sketch_entities.is_empty()
                && s.sketch_constraints.is_empty()
                && s.bodies.is_empty()
                && s.features.is_empty())
        }
        Item::Finish => in_sketch,
        Item::Tool(SketchTool::Offset) => in_sketch,
        Item::Command(name, _) => {
            cad_api::find_command(name).is_some_and(|c| c.applies(&app.session.contexts()))
        }
        _ => true,
    }
}

/// Can the item run now? (For the gestures.)
pub fn item_enabled(app: &CadApp, item: Item) -> bool {
    enabled(app, item)
}

/// Where item `i` sits around `at`.
fn item_rect(at: Pos2, i: usize) -> Rect {
    let a = std::f32::consts::FRAC_PI_2 - i as f32 * std::f32::consts::FRAC_PI_4;
    let c = at + vec2(a.cos() * RADIUS_X, -a.sin() * RADIUS);
    Rect::from_center_size(c, ITEM)
}

/// The wedge the pointer points into from the centre.
pub fn wedge(at: Pos2, p: Pos2) -> Option<usize> {
    let d = p - at;
    if d.length() < DEAD {
        return None;
    }
    // Angle clockwise from the top, in eighths of a turn.
    let a = d.x.atan2(-d.y);
    let i = (a / std::f32::consts::FRAC_PI_4).round() as i32;
    Some(i.rem_euclid(8) as usize)
}

/// Opens the menu at `at` (the right-click).
pub fn open(app: &mut CadApp, ctx: &egui::Context, at: Pos2) {
    app.marking = Some(MarkingMenu {
        at,
        ring: Ring::First,
        opened: ctx.cumulative_frame_nr(),
    });
}

/// Closes the menu; returns whether it was open (`Esc`).
pub fn close(app: &mut CadApp) -> bool {
    app.marking.take().is_some()
}

/// Runs an item.
fn run(app: &mut CadApp, item: Item) {
    let in_sketch = app.session.active_sketch.is_some();
    match item {
        Item::Repeat(Some(t)) => app.sketch.activate(t),
        Item::Repeat(None) | Item::Hole => {}
        // The same Press Pull as `Q`: faces offset, edges round, a sketch's
        // profiles extrude, nothing selected its dialog waits.
        Item::PressPull => crate::dialogs::run_named(app, "model.press_pull"),
        Item::Redo => {
            let _ = app.run("document.redo", json!({}));
        }
        Item::Undo => {
            let _ = app.run("document.undo", json!({}));
        }
        Item::Delete => app.delete_selection(),
        Item::Move => {
            if in_sketch {
                app.sketch.activate(SketchTool::Move);
            } else {
                crate::dialogs::run_named(app, "model.move");
            }
        }
        Item::Finish => crate::dialogs::run_named(app, "sketch.finish"),
        Item::Tool(t) => {
            if in_sketch {
                app.sketch.activate(t);
            } else {
                app.begin_sketch_with(t);
            }
        }
        Item::Command(name, _) => crate::dialogs::run_named(app, name),
        Item::SketchRing => {}
    }
}

/// Runs the item of wedge `wedge` of the first ring for a gesture: a flick
/// that started at `at`. Sketch opens the Sketch ring there; an item that
/// cannot run says so in the status bar.
pub fn run_wedge(app: &mut CadApp, ctx: &egui::Context, at: Pos2, wedge: usize) {
    let item = items(app, Ring::First)[wedge.min(7)];
    if !enabled(app, item) {
        app.status = format!("{} is not available now", item.label());
        return;
    }
    match item {
        Item::SketchRing => {
            app.marking = Some(MarkingMenu {
                at,
                ring: Ring::Sketch,
                opened: ctx.cumulative_frame_nr(),
            });
        }
        item => run(app, item),
    }
}

/// Draws the open menu and applies what was clicked.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    // Out of the app while its entries run: Cancel in the overflow menu is
    // Esc for the tool, not for the menu.
    let Some(mut m) = app.marking.take() else {
        return;
    };
    let items = items(app, m.ring);
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    let clicked =
        ctx.input(|i| i.pointer.primary_clicked()) && ctx.cumulative_frame_nr() > m.opened;
    let hot = pointer.and_then(|p| wedge(m.at, p));
    let mut chosen: Option<Item> = None;
    let mut close_menu = false;
    // The ring.
    let ring = egui::Area::new(egui::Id::new("marking_menu_ring"))
        .order(egui::Order::Foreground)
        .fixed_pos(m.at - vec2(RADIUS_X + ITEM.x / 2.0, RADIUS + ITEM.y / 2.0))
        .show(ctx, |ui| {
            let size = vec2(2.0 * RADIUS_X + ITEM.x, 2.0 * RADIUS + ITEM.y);
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let painter = ui.painter();
            let ink = ui.visuals().weak_text_color();
            // The centre, and a line toward the highlighted wedge.
            painter.circle(
                m.at,
                CENTER,
                ui.visuals().window_fill,
                Stroke::new(1.5, ink),
            );
            if m.ring == Ring::Sketch {
                // Back to the first ring.
                let up = [
                    m.at + vec2(0.0, -6.0),
                    m.at + vec2(-5.0, 2.0),
                    m.at + vec2(5.0, 2.0),
                ];
                painter.add(egui::Shape::convex_polygon(up.to_vec(), ink, Stroke::NONE));
            }
            if let (Some(i), Some(p)) = (hot, pointer) {
                let tip = item_rect(m.at, i).center();
                painter.line_segment([m.at, tip], Stroke::new(1.0, ink.gamma_multiply(0.6)));
                painter.circle_filled(p, 2.0, ink);
            }
            for (i, item) in items.iter().enumerate() {
                let r = item_rect(m.at, i);
                let on = enabled(app, *item);
                let b = egui::Button::new(item.label())
                    .wrap_mode(egui::TextWrapMode::Truncate)
                    .selected(hot == Some(i) && on)
                    .min_size(ITEM);
                let resp = ui.add_enabled_ui(on, |ui| ui.put(r, b)).inner;
                crate::ui::mark(ui, ("marking", item.label()), r);
                let resp = if on {
                    resp
                } else {
                    resp.on_hover_text("Not available")
                };
                if resp.clicked() && on {
                    chosen = Some(*item);
                }
            }
            rect
        });
    let ring_rect = ring.inner;
    // The overflow menu: under the ring when it fits there, else beside it
    // (never over the ring).
    let overflow_id = egui::Id::new("marking_menu_overflow");
    let size = ctx
        .memory(|mem| mem.area_rect(overflow_id))
        .map_or(vec2(200.0, 400.0), |r| r.size());
    let screen = ctx.content_rect();
    let below = m.at + vec2(-size.x / 2.0, RADIUS + ITEM.y);
    let pos = if below.y + size.y <= screen.bottom() {
        below
    } else {
        let y = (m.at.y - size.y / 2.0)
            .min(screen.bottom() - size.y)
            .max(screen.top());
        let right = ring_rect.right() + 8.0;
        if right + size.x <= screen.right() {
            egui::pos2(right, y)
        } else {
            egui::pos2(ring_rect.left() - 8.0 - size.x, y)
        }
    };
    let overflow = egui::Area::new(overflow_id)
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .constrain(true)
        .show(ctx, |ui| {
            egui::containers::menu::menu_style(ui.style_mut());
            egui::Frame::menu(ui.style())
                .show(ui, |ui| {
                    // As a menu lays out: rows as wide as the menu, the
                    // shortcuts at the right.
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                        if app.session.active_sketch.is_some() {
                            crate::sketch_mode::menu_overflow(app, ui)
                        } else {
                            crate::ui::viewport_context_menu(app, ui)
                        }
                    })
                    .inner
                })
                .inner
        });
    if overflow.inner {
        close_menu = true;
    }
    if clicked && chosen.is_none() && !close_menu {
        let p = pointer.unwrap_or(m.at);
        let on_overflow = overflow.response.rect.contains(p);
        // Submenus of the overflow menu live in their own layers.
        let on_popup = ctx
            .layer_id_at(p)
            .is_some_and(|l| l.order == egui::Order::Foreground && !ring_rect.contains(p))
            && !on_overflow;
        if (p - m.at).length() <= CENTER {
            // The centre: back from the Sketch ring, else close.
            if m.ring == Ring::Sketch {
                m.ring = Ring::First;
            } else {
                close_menu = true;
            }
        } else if let Some(i) = hot
            && !on_overflow
            && !on_popup
            && (p - m.at).length() <= RADIUS_X + ITEM.x * 0.6
            && enabled(app, items[i])
        {
            // Anywhere in the wedge, within the ring.
            chosen = Some(items[i]);
        } else if !on_overflow && !on_popup {
            close_menu = true;
        }
    }
    match chosen {
        Some(Item::SketchRing) => {
            m.ring = Ring::Sketch;
            app.marking = Some(m);
        }
        Some(item) => {
            app.marking = None;
            run(app, item);
        }
        None if close_menu => app.marking = None,
        None => app.marking = Some(m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{self, Headless, new_app};

    fn right_click(h: &mut Headless, app: &mut CadApp, p: Pos2) {
        for _ in 0..30 {
            h.app_frame_with(app, vec![headless::pointer_move(p.x, p.y)]);
        }
        for pressed in [true, false] {
            h.app_frame_with(
                app,
                vec![egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        h.settle(app, 2);
    }

    fn click(h: &mut Headless, app: &mut CadApp, p: Pos2) {
        for _ in 0..30 {
            h.app_frame_with(app, vec![headless::pointer_move(p.x, p.y)]);
        }
        h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, true)]);
        h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, false)]);
        h.settle(app, 1);
    }

    #[test]
    fn the_wedges_sit_clockwise_from_the_top() {
        let at = egui::pos2(500.0, 400.0);
        assert_eq!(wedge(at, at + vec2(0.0, -50.0)), Some(0));
        assert_eq!(wedge(at, at + vec2(50.0, 0.0)), Some(2));
        assert_eq!(wedge(at, at + vec2(0.0, 50.0)), Some(4));
        assert_eq!(wedge(at, at + vec2(-50.0, 0.0)), Some(6));
        assert_eq!(wedge(at, at + vec2(-40.0, -40.0)), Some(7));
        assert_eq!(wedge(at, at + vec2(5.0, 5.0)), None, "the dead centre");
        for i in 0..8 {
            assert_eq!(wedge(at, item_rect(at, i).center()), Some(i));
        }
    }

    #[test]
    fn a_click_in_a_wedge_runs_it_and_the_centre_goes_back_or_closes() {
        let (mut h, mut app) = new_app(1.0);
        headless::enter_sketch(&mut h, &mut app);
        let at = app.viewport_rect.center();
        right_click(&mut h, &mut app, at);
        assert!(app.marking.is_some());
        // Toward the bottom, short of the item: the Sketch ring.
        click(&mut h, &mut app, at + vec2(0.0, 60.0));
        assert_eq!(app.marking.map(|m| m.ring), Some(Ring::Sketch));
        // The centre goes back, a second time it closes.
        click(&mut h, &mut app, at);
        assert_eq!(app.marking.map(|m| m.ring), Some(Ring::First));
        click(&mut h, &mut app, at);
        assert!(app.marking.is_none());
        // Line, straight down in the Sketch ring.
        right_click(&mut h, &mut app, at);
        click(&mut h, &mut app, at + vec2(0.0, 60.0));
        click(&mut h, &mut app, at + vec2(0.0, 70.0));
        assert!(app.marking.is_none());
        assert!(matches!(app.sketch.tool, SketchTool::Line(_)));
        // A click far outside closes it without drawing.
        right_click(&mut h, &mut app, at);
        click(&mut h, &mut app, at + vec2(-400.0, -200.0));
        assert!(app.marking.is_none());
        assert!(app.sketch.points.is_empty());
    }

    #[test]
    fn in_model_mode_the_sketch_ring_asks_for_a_plane_first() {
        let (mut h, mut app) = new_app(1.0);
        h.settle(&mut app, 2);
        let at = app.viewport_rect.center();
        right_click(&mut h, &mut app, at);
        assert!(app.marking.is_some(), "the menu opens in model mode");
        assert!(crate::ui::marked(&h.ctx, ("marking", "PressPull".to_string())).is_some());
        click(&mut h, &mut app, at + vec2(0.0, 60.0));
        let r = crate::ui::marked(&h.ctx, ("marking", "Center Diameter Circle".to_string()))
            .expect("the Sketch ring");
        click(&mut h, &mut app, r.center());
        assert_eq!(app.plane_pick, Some(crate::app::PlanePick::NewSketch));
        assert!(matches!(
            app.sketch_tool_after_pick,
            Some(SketchTool::Circle(_))
        ));
    }

    /// Dumps a picture of the marking menu when `DEUTERIUMCAD_PREVIEW_DIR` is set.
    #[test]
    fn preview_marking_menu() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        let (mut h, mut app) = new_app(1.0);
        headless::enter_sketch(&mut h, &mut app);
        let at = app.viewport_rect.center() + vec2(-150.0, -120.0);
        right_click(&mut h, &mut app, at);
        for _ in 0..3 {
            h.app_frame_with(
                &mut app,
                vec![headless::pointer_move(at.x + 40.0, at.y - 50.0)],
            );
        }
        let img = h.app_frame(&mut app);
        let r = app.viewport_rect;
        img.crop(
            r.min.x as usize,
            r.min.y as usize,
            r.width() as usize,
            r.height() as usize,
        )
        .save_png(&dir.join("marking-menu.png"), 1);
    }
}
