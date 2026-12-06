//! The window's own frame. The operating system's title bar is off (the
//! application name is in the taskbar and the menu bar holds the rest), so
//! the menu bar is the title bar: its empty part moves the window (Windows
//! snaps it as usual) and a double click there maximizes or restores it;
//! minimize, maximize / restore and close sit at its right end; and the
//! window's edges resize it. macOS keeps its own frame and traffic lights.

use crate::ui::mark;
use egui::{
    Color32, CursorIcon, Id, PointerButton, Pos2, Rect, ResizeDirection, Sense, Stroke, Vec2,
    ViewportCommand,
};

/// The application draws its title bar itself (everywhere but macOS).
pub const CUSTOM: bool = !cfg!(target_os = "macos");

/// Width of a caption button (minimize, maximize, close).
const BUTTON_WIDTH: f32 = 40.0;
/// Width of the band along the window's edges that resizes it.
const EDGE: f32 = 5.0;
/// Windows' close-button red.
const CLOSE_RED: Color32 = Color32::from_rgb(196, 43, 28);

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

/// Maximizes the window, or restores it when it is maximized.
pub fn toggle_maximized(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized(ctx)));
}

/// Makes `rect`, the menu bar, move the window where no widget is: call it
/// before the bar's widgets, so they take their clicks first.
pub fn drag_area(ui: &mut egui::Ui, rect: Rect) {
    if !CUSTOM {
        return;
    }
    let r = ui.interact(rect, Id::new("title_bar"), Sense::click_and_drag());
    if r.double_clicked() {
        toggle_maximized(ui.ctx());
    } else if r.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// The caption buttons at the right end of the menu bar, laid out right to
/// left: close, maximize or restore, minimize.
pub fn caption_buttons(ui: &mut egui::Ui) {
    if !CUSTOM {
        return;
    }
    ui.spacing_mut().item_spacing.x = 0.0;
    let ctx = ui.ctx().clone();
    if button(ui, Glyph::Close, "close", "Close").clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    let (glyph, tip) = if maximized(&ctx) {
        (Glyph::Restore, "Restore Down")
    } else {
        (Glyph::Maximize, "Maximize")
    };
    if button(ui, glyph, "maximize", tip).clicked() {
        toggle_maximized(&ctx);
    }
    if button(ui, Glyph::Minimize, "minimize", "Minimize").clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

fn button(ui: &mut egui::Ui, glyph: Glyph, key: &'static str, tip: &str) -> egui::Response {
    let height = ui.available_height().max(22.0);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(BUTTON_WIDTH, height), Sense::click());
    mark(ui, ("window", key), rect);
    let hot = r.hovered() || r.is_pointer_button_down_on();
    let visuals = ui.visuals();
    let (fill, ink) = match (glyph, hot) {
        (Glyph::Close, true) => (CLOSE_RED, Color32::WHITE),
        (_, true) => (
            visuals.widgets.hovered.weak_bg_fill,
            visuals.strong_text_color(),
        ),
        _ => (Color32::TRANSPARENT, visuals.text_color()),
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, fill);
    let c = rect.center();
    let s = 5.0;
    let stroke = Stroke::new(1.0, ink);
    match glyph {
        Glyph::Minimize => {
            painter.line_segment([c + Vec2::new(-s, 0.0), c + Vec2::new(s, 0.0)], stroke);
        }
        Glyph::Maximize => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(2.0 * s)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Glyph::Restore => {
            let back = Rect::from_min_size(c + Vec2::new(-s + 2.0, -s), Vec2::splat(2.0 * s - 2.0));
            let front =
                Rect::from_min_size(c + Vec2::new(-s, -s + 2.0), Vec2::splat(2.0 * s - 2.0));
            painter.line_segment([back.left_top(), back.right_top()], stroke);
            painter.line_segment([back.right_top(), back.right_bottom()], stroke);
            painter.rect_filled(front, 1.0, fill);
            painter.rect_stroke(front, 1.0, stroke, egui::StrokeKind::Inside);
        }
        Glyph::Close => {
            painter.line_segment([c + Vec2::new(-s, -s), c + Vec2::new(s, s)], stroke);
            painter.line_segment([c + Vec2::new(-s, s), c + Vec2::new(s, -s)], stroke);
        }
    }
    r.on_hover_text(tip)
}

/// The bands along the window's edges and corners that resize it (none
/// while it is maximized). Call it every frame; they lie over everything
/// else, as the frame's edges would.
pub fn resize_edges(ctx: &egui::Context) {
    if !CUSTOM || maximized(ctx) {
        return;
    }
    let screen = ctx.content_rect();
    let (l, r, t, b) = (screen.left(), screen.right(), screen.top(), screen.bottom());
    let corner = 2.0 * EDGE;
    let bands = [
        (
            ResizeDirection::NorthWest,
            Rect::from_min_max(Pos2::new(l, t), Pos2::new(l + corner, t + corner)),
            CursorIcon::ResizeNorthWest,
        ),
        (
            ResizeDirection::NorthEast,
            Rect::from_min_max(Pos2::new(r - corner, t), Pos2::new(r, t + corner)),
            CursorIcon::ResizeNorthEast,
        ),
        (
            ResizeDirection::SouthWest,
            Rect::from_min_max(Pos2::new(l, b - corner), Pos2::new(l + corner, b)),
            CursorIcon::ResizeSouthWest,
        ),
        (
            ResizeDirection::SouthEast,
            Rect::from_min_max(Pos2::new(r - corner, b - corner), Pos2::new(r, b)),
            CursorIcon::ResizeSouthEast,
        ),
        (
            ResizeDirection::North,
            Rect::from_min_max(Pos2::new(l + corner, t), Pos2::new(r - corner, t + EDGE)),
            CursorIcon::ResizeNorth,
        ),
        (
            ResizeDirection::South,
            Rect::from_min_max(Pos2::new(l + corner, b - EDGE), Pos2::new(r - corner, b)),
            CursorIcon::ResizeSouth,
        ),
        (
            ResizeDirection::West,
            Rect::from_min_max(Pos2::new(l, t + corner), Pos2::new(l + EDGE, b - corner)),
            CursorIcon::ResizeWest,
        ),
        (
            ResizeDirection::East,
            Rect::from_min_max(Pos2::new(r - EDGE, t + corner), Pos2::new(r, b - corner)),
            CursorIcon::ResizeEast,
        ),
    ];
    for (i, (direction, rect, cursor)) in bands.into_iter().enumerate() {
        egui::Area::new(Id::new(("window_edge", i)))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                let (_, r) = ui.allocate_exact_size(rect.size(), Sense::drag());
                if r.hovered() || r.dragged() {
                    ctx.set_cursor_icon(cursor);
                }
                if r.drag_started_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use crate::headless::new_app;
    use egui::ViewportCommand;

    /// The menu bar's caption buttons do what the frame's did: close,
    /// maximize and minimize the window.
    #[test]
    fn the_caption_buttons_close_maximize_and_minimize_the_window() {
        let (mut h, mut app) = new_app(1.0);
        for (key, wanted) in [
            ("minimize", ViewportCommand::Minimized(true)),
            ("maximize", ViewportCommand::Maximized(true)),
            ("close", ViewportCommand::Close),
        ] {
            h.settle(&mut app, 2);
            let at = crate::ui::marked(&h.ctx, ("window", key))
                .unwrap_or_else(|| panic!("no {key} button"))
                .center();
            h.viewport_commands.clear();
            crate::selection_tests::hand_click(
                &mut h,
                &mut app,
                at,
                egui::Vec2::ZERO,
                1,
                egui::Modifiers::NONE,
            );
            assert!(
                h.viewport_commands.contains(&wanted),
                "{key}: {:?}",
                h.viewport_commands
            );
        }
    }

    /// The buttons stand at the right end of the menu bar, in Windows'
    /// order, and the bar's empty part moves the window.
    #[test]
    fn the_menu_bar_is_the_title_bar() {
        let (mut h, mut app) = new_app(1.0);
        h.settle(&mut app, 3);
        let at = |k: &str| crate::ui::marked(&h.ctx, ("window", k)).unwrap();
        let (min, max, close) = (at("minimize"), at("maximize"), at("close"));
        assert!(min.right() <= max.left() + 0.5 && max.right() <= close.left() + 0.5);
        let screen = h.ctx.content_rect();
        assert!(
            close.right() > screen.right() - 12.0,
            "{close:?} {screen:?}"
        );
        // A drag on the bar between the document's name and the search.
        let title = crate::ui::marked(&h.ctx, "document_title").unwrap();
        let search = crate::ui::marked(&h.ctx, "header_search").unwrap();
        let from = egui::pos2((title.right() + search.left()) / 2.0, title.center().y);
        h.viewport_commands.clear();
        crate::selection_tests::hand_drag(
            &mut h,
            &mut app,
            from,
            from + egui::vec2(40.0, 20.0),
            4,
            egui::Modifiers::NONE,
        );
        assert!(
            h.viewport_commands.contains(&ViewportCommand::StartDrag),
            "{:?}",
            h.viewport_commands
        );
    }

    /// The window's edges resize it, as the frame's did.
    #[test]
    fn the_edges_resize_the_window() {
        let (mut h, mut app) = new_app(1.0);
        h.settle(&mut app, 3);
        let screen = h.ctx.content_rect();
        for (from, wanted) in [
            (
                egui::pos2(screen.right() - 2.0, screen.center().y),
                egui::ResizeDirection::East,
            ),
            (
                egui::pos2(screen.center().x, screen.bottom() - 2.0),
                egui::ResizeDirection::South,
            ),
            (
                egui::pos2(screen.left() + 2.0, screen.top() + 2.0),
                egui::ResizeDirection::NorthWest,
            ),
        ] {
            h.viewport_commands.clear();
            crate::selection_tests::hand_drag(
                &mut h,
                &mut app,
                from,
                from + egui::vec2(-30.0, -30.0),
                4,
                egui::Modifiers::NONE,
            );
            assert!(
                h.viewport_commands
                    .contains(&ViewportCommand::BeginResize(wanted)),
                "{wanted:?}: {:?}",
                h.viewport_commands
            );
        }
    }
}
