//! Select Other (spec 7.3): with the Select tool, pressing and holding the
//! button still over two or more entities that lie on top of each other
//! opens a list of what is under the cursor. Its **Depth** tab lists the
//! entities, nearest first; hovering a row highlights the entity, a click
//! selects it as the press would have (`Ctrl` toggles, `Shift` adds, as held
//! at the press). The **Parents** tab names the sketch they belong to.
//! `Esc`, a click elsewhere or a drag closes the list; the release of the
//! press that opened it selects nothing.

use super::{SketchState, snap_radius_uv, uv_at};
use crate::app::CadApp;
use cad_math::{DVec2, Frame};
use cad_sketch::{EntityId, Sketch};
use egui::{Pos2, Rect};

/// How long the button must be held still, in seconds.
pub const HOLD: f64 = 0.6;
/// How far the pointer may wander while held and still be still, in points.
const MOVE: f32 = 4.0;

/// Which list the popup shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    /// The entities under the cursor, nearest first.
    Depth,
    /// What they belong to (the sketch).
    Parents,
}

/// The open list.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectOther {
    /// Where it opened (screen points).
    pub at: Pos2,
    /// The entities under the cursor, nearest first.
    pub candidates: Vec<EntityId>,
    /// The tab shown.
    pub tab: Tab,
    /// Modifiers held at the press: `Ctrl` toggles, `Shift` adds.
    pub ctrl: bool,
    /// See `ctrl`.
    pub shift: bool,
    /// The press that opened it has been released.
    pub released: bool,
    /// The row under the pointer.
    pub hover: Option<EntityId>,
}

/// The entities within reach of `uv` (points and curves the palette shows;
/// `hidden` is sorted by id, as `hidden_entities` makes it), nearest first;
/// points before curves at the same distance, and not the curves a listed
/// point belongs to.
pub fn candidates(sk: &Sketch, uv: cad_math::Vec2, r: f64, hidden: &[EntityId]) -> Vec<EntityId> {
    let mut found: Vec<(f64, u8, EntityId)> = Vec::new();
    for (id, p) in sk.points() {
        let d = p.distance(uv);
        if d <= r && !super::is_hidden(hidden, id) {
            found.push((d, 0, id));
        }
    }
    for id in sk.curves() {
        if super::is_hidden(hidden, id) {
            continue;
        }
        let Some(g) = sk.curve(id) else { continue };
        let (_, q) = cad_sketch::entity::closest_on(&g, uv);
        let d = q.distance(uv);
        if d <= r {
            found.push((d, 1, id));
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    // A point is not hidden by the curves it belongs to (a corner is not
    // "overlapping geometry"): they are left out, so pressing on a corner
    // and pausing before a drag does not open the list.
    let points: Vec<EntityId> = found.iter().filter(|f| f.1 == 0).map(|f| f.2).collect();
    found
        .into_iter()
        .filter(|(_, kind, id)| {
            *kind == 0
                || !sk
                    .entities
                    .get(id)
                    .is_some_and(|e| e.points().iter().any(|p| points.contains(p)))
        })
        .map(|(_, _, id)| id)
        .collect()
}

/// A row of the list: the kind, the id, and what kind of geometry it is.
pub fn label(sk: &Sketch, id: EntityId) -> String {
    let kind = sk.entities.get(&id).map_or("Entity", |e| e.kind_name());
    let mut s = if id == Sketch::ORIGIN {
        "Origin point".to_string()
    } else {
        format!("{kind} {}", id.0)
    };
    if sk.is_construction(id) {
        s.push_str(" (construction)");
    } else if sk.is_reference(id) && id != Sketch::ORIGIN {
        s.push_str(" (projected)");
    }
    s
}

fn to_px(p: Pos2, rect: Rect, ppp: f32) -> DVec2 {
    DVec2::new(
        ((p.x - rect.min.x) * ppp) as f64,
        ((p.y - rect.min.y) * ppp) as f64,
    )
}

/// Runs the list for one frame of the Select tool. Returns whether it has
/// the viewport's input (the list is open), so the Select tool leaves the
/// frame alone.
pub(super) fn step(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) -> bool {
    if app.sketch.select_other.is_some() {
        show(app, ctx, response);
        return true;
    }
    // A press held still over overlapping entities opens the list.
    let (press, start, now, latest, down) = ctx.input(|i| {
        (
            i.pointer.press_origin(),
            i.pointer.press_start_time(),
            i.time,
            i.pointer.latest_pos(),
            i.pointer.primary_down(),
        )
    });
    if !down || !response.is_pointer_button_down_on() || app.sketch.drag.is_some() {
        return false;
    }
    let (Some(press), Some(start)) = (press, start) else {
        return false;
    };
    // Held still: egui calls a long press a drag even when the pointer did
    // not move, so the distance decides.
    if latest.is_some_and(|p| p.distance(press) > MOVE) {
        return false;
    }
    let Some(sk) = app.sketch_ref() else {
        return false;
    };
    let Some(uv) = uv_at(app, frame, to_px(press, rect, ppp)) else {
        return false;
    };
    let r = snap_radius_uv(app, frame, ppp);
    let found = candidates(sk, uv, r, &app.sketch.hidden);
    if found.len() < 2 {
        return false;
    }
    let held = now - start;
    if held < HOLD {
        // Nothing moves while the button is held: wake up when it is time.
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(HOLD - held));
        return false;
    }
    // The keys held at the press or since (`select::follow` follows it).
    let (ctrl, shift) = match app.model_select.press {
        Some(p) => (p.ctrl, p.shift),
        None => ctx.input(|i| (i.modifiers.command, i.modifiers.shift)),
    };
    app.sketch.select_other = Some(SelectOther {
        at: press,
        candidates: found,
        tab: Tab::Depth,
        ctrl,
        shift,
        released: false,
        hover: None,
    });
    show(app, ctx, response);
    true
}

/// Draws the open list and applies what was done in it.
fn show(app: &mut CadApp, ctx: &egui::Context, response: &egui::Response) {
    let Some(mut so) = app.sketch.select_other.take() else {
        return;
    };
    let down = ctx.input(|i| i.pointer.primary_down());
    // The release of the press that opened the list is not a click.
    let opening_release = !so.released && !down;
    if opening_release {
        so.released = true;
    }
    let Some(sk) = app.sketch_ref().cloned() else {
        return;
    };
    so.candidates.retain(|e| sk.entities.contains_key(e));
    let sketch_name = app
        .session
        .active_sketch
        .and_then(|id| app.session.document.feature(id))
        .map_or_else(|| "Sketch".to_string(), |f| f.name.clone());
    let mut chosen: Option<EntityId> = None;
    let mut hover: Option<EntityId> = None;
    let area = egui::Area::new(egui::Id::new("sketch_select_other"))
        .order(egui::Order::Foreground)
        .fixed_pos(so.at + egui::vec2(12.0, 12.0))
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(170.0);
                ui.label(egui::RichText::new("Select Other").strong());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut so.tab, Tab::Depth, "Depth");
                    ui.selectable_value(&mut so.tab, Tab::Parents, "Parents");
                });
                ui.separator();
                match so.tab {
                    Tab::Depth => {
                        for id in &so.candidates {
                            let selected = app.session.selection.sketch_entities.contains(id);
                            let r = ui.selectable_label(selected, label(&sk, *id));
                            crate::ui::mark(ui, ("select_other", id.0.to_string()), r.rect);
                            if r.hovered() {
                                hover = Some(*id);
                            }
                            if r.clicked() {
                                chosen = Some(*id);
                            }
                        }
                    }
                    Tab::Parents => {
                        ui.label(sketch_name.as_str());
                    }
                }
            });
        });
    so.hover = hover;
    // The row under the pointer is the entity the viewport highlights.
    if let Some(id) = hover {
        if sk.is_curve(id) {
            app.sketch.hover_entity = Some(id);
            app.sketch.hover_point = None;
        } else {
            app.sketch.hover_point = Some(id);
            app.sketch.hover_entity = None;
        }
    }
    if let Some(id) = chosen {
        super::select::select_target(app, Some(id), so.ctrl, so.shift);
        return;
    }
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    // Only after the opening press is released: egui reports that press,
    // held, as a drag.
    let clicked_away = so.released
        && !opening_release
        && (response.clicked() || response.drag_started())
        && !area.response.contains_pointer();
    if esc || clicked_away || so.candidates.is_empty() {
        return;
    }
    app.sketch.select_other = Some(so);
}

/// `Esc`: closes the list. Returns whether it was open.
pub fn escape(st: &mut SketchState) -> bool {
    st.select_other.take().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec2;

    #[test]
    fn overlapping_geometry_is_listed_nearest_first_but_not_a_points_own_curves() {
        let mut sk = Sketch::with_origin();
        let a = sk.add_line(Vec2::new(-10.0, 20.0), Vec2::new(10.0, 20.0));
        let b = sk.add_line(Vec2::new(-10.0, 20.1), Vec2::new(10.0, 20.1));
        let found = candidates(&sk, Vec2::new(0.0, 20.08), 0.5, &[]);
        assert_eq!(found, vec![b, a]);
        assert!(candidates(&sk, Vec2::new(0.0, 20.08), 0.5, &[b]) == vec![a]);
        // At the end of `a` the point is listed, not the lines it ends; `b`
        // passes there too and is listed.
        let (_, end) = sk.endpoints(a).unwrap();
        let found = candidates(&sk, Vec2::new(10.0, 20.0), 0.5, &[]);
        assert_eq!(found[0], end);
        assert!(!found.contains(&a) && found.len() >= 2, "{found:?}");
        assert!(label(&sk, a).starts_with("Line"));
        assert_eq!(label(&sk, Sketch::ORIGIN), "Origin point");
        sk.set_construction(b, true);
        assert!(label(&sk, b).ends_with("(construction)"));
    }
}
