//! Compact history strip with a draggable boundary between active and future features.

use super::*;

pub fn timeline(app: &mut CadApp, root: &mut egui::Ui) {
    if crate::appearance::dock_stub(root, "Timeline", &mut app.appearance.timeline, "bottom") {
        return;
    }
    egui::Panel::bottom("timeline")
        .exact_size(46.0)
        .show(root, |ui| {
            let features: Vec<_> = app
                .session
                .document
                .features()
                .iter()
                .map(|f| (f.id, f.name.clone(), f.kind.clone(), f.suppressed))
                .collect();
            let active = app.session.document.def().active_count();
            let total = features.len();
            ui.horizontal(|ui| {
                crate::appearance::dock_controls(ui, "Timeline", &mut app.appearance.timeline);
                ui.add_space(4.0);
                for (icon, tip, count, enabled) in [
                    (Icon::TimelineStart, "Roll back to the start", 0, active > 0),
                    (
                        Icon::TimelinePrevious,
                        "Roll back one feature",
                        active.saturating_sub(1),
                        active > 0,
                    ),
                    (
                        Icon::TimelineNext,
                        "Roll forward one feature",
                        (active + 1).min(total),
                        active < total,
                    ),
                    (Icon::TimelineEnd, "Roll to the end", total, active < total),
                ] {
                    let r = ui.add_enabled(enabled, SmallButton::new(icon, tip));
                    mark(ui, ("timeline_control", icon), r.rect);
                    if r.clicked() {
                        roll_to(app, count, total);
                    }
                }
                ui.separator();
                egui::ScrollArea::horizontal()
                    .id_salt("timeline_scroll")
                    .scroll_source(egui::scroll_area::ScrollSource {
                        drag: egui::scroll_area::DragScroll::Never,
                        ..egui::scroll_area::ScrollSource::ALL
                    })
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.horizontal(|ui| {
                            let (start, _) =
                                ui.allocate_exact_size(egui::vec2(4.0, 30.0), egui::Sense::hover());
                            let mut boundaries = vec![start.center().x];
                            let frozen = app.session.document.def().frozen;
                            for (i, (id, name, kind, suppressed)) in features.iter().enumerate() {
                                let status = app.session.document.status(*id);
                                let selected = app.session.selection.features.contains(id)
                                    || app.session.active_sketch == Some(*id);
                                let is_frozen = frozen.is_some_and(|n| i < n);
                                let r = ui.add(
                                    egui::Button::new("")
                                        .selected(selected)
                                        .min_size(egui::vec2(30.0, 30.0))
                                        .fill(match status {
                                            FeatureStatus::Error => ui
                                                .visuals()
                                                .panel_fill
                                                .lerp_to_gamma(ui.visuals().error_fg_color, 0.2),
                                            FeatureStatus::Warning => ui
                                                .visuals()
                                                .panel_fill
                                                .lerp_to_gamma(ui.visuals().warn_fg_color, 0.2),
                                            _ if selected => ui.visuals().selection.bg_fill,
                                            _ if is_frozen => ui.visuals().faint_bg_color,
                                            _ => ui.visuals().widgets.inactive.bg_fill,
                                        }),
                                );
                                mark(ui, ("timeline_feature", id.0), r.rect);
                                let color = if *suppressed || i >= active {
                                    ui.visuals().weak_text_color()
                                } else if matches!(
                                    status,
                                    FeatureStatus::Error | FeatureStatus::Warning
                                ) {
                                    status_color(ui, status)
                                } else if selected {
                                    ui.visuals().hyperlink_color
                                } else {
                                    feature_glyph(kind).1
                                };
                                icons::paint(
                                    ui.painter(),
                                    egui::Rect::from_center_size(
                                        r.rect.center(),
                                        egui::Vec2::splat(22.0),
                                    ),
                                    feature_icon(kind),
                                    color,
                                );
                                r.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::Button,
                                        ui.is_enabled(),
                                        selected,
                                        name,
                                    )
                                });
                                let r = r.on_hover_text(format!(
                                    "{name}\n{} · {status:?}{}",
                                    kind_label(kind),
                                    if is_frozen { " · frozen" } else { "" }
                                ));
                                if r.clicked() && !crate::dialogs::sketch_pick(app, *id) {
                                    let _ = app.run("select.set", json!({"features": [id.0]}));
                                }
                                if r.double_clicked() {
                                    if matches!(kind, FeatureKind::Sketch(_)) {
                                        let _ = app.run("sketch.activate", json!({"id": id.0}));
                                        app.enter_sketch_view();
                                    } else {
                                        crate::form::edit_or_dialog(app, *id);
                                    }
                                }
                                feature_context_menu(app, &r, *id);
                                boundaries.push(r.rect.right() + 7.0);
                            }
                            ui.add_space(12.0);
                            if let Some(n) = frozen.filter(|n| *n <= total) {
                                let rect = egui::Rect::from_center_size(
                                    egui::pos2(boundaries[n] - 3.0, start.center().y),
                                    egui::vec2(3.0, 26.0),
                                );
                                ui.painter().rect_filled(
                                    rect,
                                    1.0,
                                    Color32::from_rgb(110, 170, 240),
                                );
                                ui.interact(rect, ui.id().with("freeze_bar"), egui::Sense::hover())
                                    .on_hover_text(
                                        "Freeze bar: the features before it keep their results",
                                    );
                            }
                            position_marker(app, ui, &boundaries, start.center().y, active, total);
                        });
                    });
            });
        });
}

fn roll_to(app: &mut CadApp, count: usize, total: usize) {
    let _ = app.run(
        "document.rollback",
        if count == total {
            json!({})
        } else {
            json!({"count": count})
        },
    );
}

fn position_marker(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    boundaries: &[f32],
    y: f32,
    active: usize,
    total: usize,
) {
    mark(ui, "timeline_clip", ui.clip_rect());
    let rect =
        egui::Rect::from_center_size(egui::pos2(boundaries[active], y), egui::vec2(12.0, 34.0));
    let id = ui.id().with("current_position");
    let depth_id = id.with("undo_depth");
    let previous_id = id.with("previous_position");
    let r = ui.interact(rect, id, egui::Sense::drag());
    mark(ui, "timeline_position", rect);
    r.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Slider,
            ui.is_enabled(),
            "Current history position",
        )
    });
    let r = r
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text(format!(
            "Current position: {active} of {total}\nDrag to roll history backward or forward"
        ));
    if r.drag_started() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(depth_id, app.session.document.undo_depth()));
    }
    if r.dragged()
        && let Some(pointer) = r.interact_pointer_pos()
    {
        let count = boundaries
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - pointer.x).abs().total_cmp(&(b.1 - pointer.x).abs()))
            .map_or(active, |(i, _)| i);
        if count != active {
            roll_to(app, count, total);
            if let Some(depth) = ui.ctx().data(|d| d.get_temp::<usize>(depth_id)) {
                app.session.document.collapse_undo(depth);
            }
        }
        // Reveal the next boundary while the pointer rests at a scroll edge.
        let clip = ui.clip_rect();
        let reveal = if pointer.x < clip.left() + 12.0 {
            count.saturating_sub(1)
        } else if pointer.x > clip.right() - 12.0 {
            (count + 1).min(total)
        } else {
            count
        };
        ui.scroll_to_rect(
            egui::Rect::from_center_size(egui::pos2(boundaries[reveal], y), egui::vec2(12.0, 30.0)),
            None,
        );
    }
    if r.drag_stopped() {
        ui.ctx().data_mut(|d| d.remove::<usize>(depth_id));
    }
    let current = app.session.document.def().active_count();
    let x = boundaries[current];
    let previous = ui.ctx().data(|d| d.get_temp::<usize>(previous_id));
    if !r.dragged() && previous != Some(current) {
        ui.scroll_to_rect(
            egui::Rect::from_center_size(egui::pos2(x, y), rect.size()),
            Some(egui::Align::Center),
        );
    }
    ui.ctx().data_mut(|d| d.insert_temp(previous_id, current));
    ui.painter().line_segment(
        [egui::pos2(x, y - 10.0), egui::pos2(x, y + 14.0)],
        egui::Stroke::new(3.0, ui.visuals().hyperlink_color),
    );
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(x - 5.0, y - 15.0),
            egui::pos2(x + 5.0, y - 15.0),
            egui::pos2(x, y - 9.0),
        ],
        ui.visuals().hyperlink_color,
        egui::Stroke::NONE,
    ));
}

fn feature_icon(kind: &FeatureKind) -> Icon {
    if matches!(kind, FeatureKind::Import(im) if im.source == "Base Feature") {
        return Icon::BaseFeature;
    }
    match kind.label() {
        "Sketch" => Icon::Sketch,
        "Extrude" => Icon::Extrude,
        "Revolve" => Icon::Revolve,
        "Remove" => Icon::Delete,
        "Combine" => Icon::Combine,
        "UCS" => Icon::Ucs,
        "Plane" => Icon::OffsetPlane,
        "Axis" => Icon::Axis,
        "Point" => Icon::ConstructionPoint,
        "Box" => Icon::Box,
        "Cylinder" => Icon::Cylinder,
        "Sphere" => Icon::Sphere,
        "Torus" => Icon::Torus,
        "Coil" => Icon::Coil,
        "Spur Gear" => Icon::Gear,
        "Bolt" => Icon::Bolt,
        "Nut" => Icon::Nut,
        "Washer" => Icon::Washer,
        "Move" => Icon::Move,
        "Scale" => Icon::Scale,
        "Align" => Icon::Align,
        "Split Body" => Icon::SplitBody,
        "Mirror" => Icon::Mirror,
        "Rectangular Pattern" | "Variable Pattern" => Icon::Pattern,
        "Circular Pattern" => Icon::CircularPattern,
        "Pattern on Path" => Icon::PatternPath,
        "Bend" => Icon::Bend,
        "Twist" => Icon::Twist,
        "Taper" => Icon::Taper,
        "Shear" => Icon::Shear,
        "Lattice" => Icon::Lattice,
        "Import" => Icon::Import,
        "Convert Mesh" => Icon::ConvertMesh,
        "Face Groups" => Icon::FaceGroups,
        "Reduce" => Icon::Reduce,
        "Remesh" => Icon::Remesh,
        "Smooth" => Icon::SmoothMesh,
        "Sweep" => Icon::Sweep,
        "Loft" => Icon::Loft,
        "Pipe" => Icon::Pipe,
        "Patch" => Icon::Patch,
        "Thicken" => Icon::Thicken,
        "Stitch" => Icon::Stitch,
        "Unstitch" => Icon::Unstitch,
        "Reverse Normal" => Icon::ReverseNormal,
        "Offset" | "Offset Surface" => Icon::OffsetSurface,
        "Fillet" => Icon::Fillet,
        "Chamfer" => Icon::Chamfer,
        "Offset Face" => Icon::OffsetFace,
        "Shell" => Icon::Shell,
        "Draft" => Icon::Draft,
        "Replace Face" => Icon::ReplaceFace,
        "Split Face" => Icon::SplitFace,
        "Silhouette Split" => Icon::SilhouetteSplit,
        "Emboss" | "Deboss" => Icon::Emboss,
        "Ruled" => Icon::Ruled,
        "Extend" => Icon::Extend,
        "Trim" => Icon::Trim,
        "Untrim" => Icon::Untrim,
        "Fill" => Icon::FillSurface,
        "Delete Face" | "Delete Faces" => Icon::Delete,
        "Canvas" => Icon::Canvas,
        "Decal" => Icon::Decal,
        "Joint" | "As-built Joint" => Icon::Joint,
        "Joint Origin" => Icon::Joint,
        "Rigid Group" => Icon::NewComponent,
        "Form" => Icon::Form,
        "Hole" => Icon::Hole,
        "Thread" => Icon::Thread,
        "Web" => Icon::Web,
        "Rib" => Icon::Rib,
        "Boundary Fill" => Icon::BoundaryFill,
        "Generative" => Icon::ShapeOptimization,
        _ => Icon::BaseFeature,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{self, Headless, pointer_button, pointer_move};

    fn scene() -> (Headless, CadApp) {
        let (mut h, mut app) = headless::app(egui::vec2(600.0, 160.0), 1.0);
        for _ in 0..3 {
            app.session
                .document
                .add_primitive(cad_doc::PrimitiveFeature::Box {
                    corner: cad_math::Point3::ZERO,
                    size: ["10".into(), "10".into(), "10".into()],
                });
        }
        app.session.regenerate();
        frame(&mut h, &mut app, vec![]);
        (h, app)
    }

    fn frame(h: &mut Headless, app: &mut CadApp, events: Vec<egui::Event>) {
        h.run_with(events, |ui| timeline(app, ui));
    }

    #[test]
    fn timeline_marker_drags_to_start_middle_and_end_as_one_undo_step() {
        let (mut h, mut app) = scene();
        let depth = app.session.document.undo_depth();
        let marker = marked(&h.ctx, "timeline_position").unwrap().center();
        let ids: Vec<_> = app
            .session
            .document
            .features()
            .iter()
            .map(|f| f.id)
            .collect();
        let first = marked(&h.ctx, ("timeline_feature", ids[0].0)).unwrap();
        frame(&mut h, &mut app, vec![pointer_move(marker.x, marker.y)]);
        frame(
            &mut h,
            &mut app,
            vec![pointer_button(marker.x, marker.y, true)],
        );
        frame(
            &mut h,
            &mut app,
            vec![pointer_move(first.left() - 16.0, marker.y)],
        );
        assert_eq!(app.session.document.def().active_count(), 0);
        assert!(app.session.document.bodies().is_empty());
        frame(
            &mut h,
            &mut app,
            vec![pointer_move(first.right() + 7.0, marker.y)],
        );
        assert_eq!(app.session.document.def().active_count(), 1);
        assert_eq!(app.session.document.bodies().len(), 1);
        frame(
            &mut h,
            &mut app,
            vec![pointer_move(marker.x + 40.0, marker.y)],
        );
        assert_eq!(app.session.document.rollback(), None);
        assert_eq!(app.session.document.bodies().len(), 3);
        frame(
            &mut h,
            &mut app,
            vec![pointer_move(first.right() + 7.0, marker.y)],
        );
        frame(
            &mut h,
            &mut app,
            vec![pointer_button(first.right() + 7.0, marker.y, false)],
        );
        assert_eq!(app.session.document.undo_depth(), depth + 1);
        app.run("document.undo", json!({})).unwrap();
        assert_eq!(app.session.document.rollback(), None);
        app.run("document.redo", json!({})).unwrap();
        assert_eq!(app.session.document.def().active_count(), 1);
    }

    #[test]
    fn timeline_icons_are_compact_selectable_and_have_immediate_tooltips() {
        let (mut h, mut app) = scene();
        let id = app.session.document.features()[0].id;
        app.session
            .document
            .rename_feature(id, "A very long feature name")
            .unwrap();
        frame(&mut h, &mut app, vec![]);
        let chip = marked(&h.ctx, ("timeline_feature", id.0)).unwrap();
        assert_eq!(chip.width(), 30.0);
        let p = chip.center();
        frame(&mut h, &mut app, vec![pointer_move(p.x, p.y)]);
        frame(&mut h, &mut app, vec![]);
        assert!(h.ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .iter()
                .any(|l| l.order == egui::Order::Tooltip)
        }));
        frame(&mut h, &mut app, vec![pointer_button(p.x, p.y, true)]);
        frame(&mut h, &mut app, vec![pointer_button(p.x, p.y, false)]);
        assert!(app.session.selection.features.contains(&id));
    }

    #[test]
    fn empty_timeline_has_a_marker() {
        let (mut h, mut app) = headless::app(egui::vec2(600.0, 160.0), 1.0);
        frame(&mut h, &mut app, vec![]);
        assert!(marked(&h.ctx, "timeline_position").is_some());
    }

    #[test]
    fn long_timeline_reveals_current_position_and_scrolls_during_drag() {
        let (mut h, mut app) = scene();
        for _ in 0..20 {
            app.session
                .document
                .add_primitive(cad_doc::PrimitiveFeature::Box {
                    corner: cad_math::Point3::ZERO,
                    size: ["10".into(), "10".into(), "10".into()],
                });
        }
        app.session.regenerate();
        for _ in 0..30 {
            frame(&mut h, &mut app, vec![]);
        }
        let marker = marked(&h.ctx, "timeline_position").unwrap().center();
        let clip = marked(&h.ctx, "timeline_clip").unwrap();
        assert!(clip.contains(marker), "{marker:?} outside {clip:?}");
        frame(&mut h, &mut app, vec![pointer_move(marker.x, marker.y)]);
        frame(
            &mut h,
            &mut app,
            vec![pointer_button(marker.x, marker.y, true)],
        );
        frame(
            &mut h,
            &mut app,
            vec![pointer_move(clip.left() + 2.0, marker.y)],
        );
        for _ in 0..180 {
            frame(&mut h, &mut app, vec![]);
        }
        assert_eq!(app.session.document.def().active_count(), 0);
        frame(
            &mut h,
            &mut app,
            vec![pointer_button(clip.left() + 2.0, marker.y, false)],
        );
        let end = marked(&h.ctx, ("timeline_control", Icon::TimelineEnd))
            .unwrap()
            .center();
        frame(&mut h, &mut app, vec![pointer_move(end.x, end.y)]);
        frame(&mut h, &mut app, vec![pointer_button(end.x, end.y, true)]);
        frame(&mut h, &mut app, vec![pointer_button(end.x, end.y, false)]);
        for _ in 0..30 {
            frame(&mut h, &mut app, vec![]);
        }
        let marker = marked(&h.ctx, "timeline_position").unwrap().center();
        let clip = marked(&h.ctx, "timeline_clip").unwrap();
        assert!(
            clip.contains(marker),
            "{marker:?} outside {clip:?}; active {}",
            app.session.document.def().active_count()
        );
        assert_eq!(app.session.document.rollback(), None);
    }

    #[test]
    fn preview_timeline() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        let (mut h, mut app) = scene();
        roll_to(&mut app, 1, 3);
        h.frame(|ui| timeline(&mut app, ui))
            .save_png(&dir.join("timeline.png"), 2);
    }
}
