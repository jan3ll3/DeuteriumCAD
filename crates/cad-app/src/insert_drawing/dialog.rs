//! The Insert SVG / Insert DXF dialog: a floating panel at the viewport's
//! top right (where the pattern and Move/Copy dialogs sit), or a progress
//! bar with Cancel while the file is read.
//!
//! Layout, top to bottom: the file and its units (declared, or assumed in
//! the warning colour, with the units list showing the size each choice
//! gives) and where the drawing goes; Size (width × height with the aspect
//! lock, scale, Scale by reference); Position (anchor, move, rotate,
//! mirror, skew); Layers; Healing and diagnostics (join tolerance, remove
//! duplicates, "Close gaps up to …", the counts and the issue list, a click
//! zooms to the issue); the reader's notes; As construction; OK / Cancel.

use super::view::{fmt_len, issue_color, reference_distance, zoom_to_issue};
use super::{
    InsertDrawing, Ready, Reference, Stage, Target, UNITS, accept, anchor_label, cancel, reload,
    target_label, title, toggle_plane_pick,
};
use crate::app::{CadApp, PlanePick};
use cad_io::drawing::heal::IssueKind;
use cad_io::drawing::place::{Anchor, Fit};
use cad_io::drawing::{Format, UnitSource};
use egui::{Color32, DragValue, RichText};

/// The dialog's window id (tests look it up).
pub const WINDOW: &str = "insert_drawing_dialog";

/// Width of the dialog's content, in points.
const WIDTH: f32 = 330.0;

/// Warning colour (assumed units, problems).
const WARN: Color32 = Color32::from_rgb(255, 170, 60);

/// What the dialog asks for, applied once it is drawn.
enum Act {
    Ok,
    Cancel,
    Zoom(usize),
    Reload(bool),
    PickPlane,
}

/// Shows the dialog.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut st) = app.insert.take() else {
        return;
    };
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Tool, WINDOW);
    let bottom = if app.viewport_rect.is_positive() {
        app.viewport_rect.bottom()
    } else {
        ctx.content_rect().bottom()
    };
    // Room for the title bar, the separator and the buttons below the
    // scrolled part.
    let max_h = (bottom - corner.y - 100.0).max(160.0);
    let mut acts = Vec::new();
    let into = target_label(app, &st.target);
    let picking = app.plane_pick == Some(PlanePick::InsertDrawing);
    egui::Window::new(title(st.format))
        .id(egui::Id::new(WINDOW))
        .collapsible(false)
        .auto_sized()
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing.y = 3.0;
            let name = st.file_name();
            match &mut st.stage {
                Stage::Loading(loader, _) => {
                    ui.label(format!("Reading {name}…"));
                    ui.add(egui::ProgressBar::new(loader.fraction()).show_percentage());
                    ui.add_space(4.0);
                    if ui.button("Cancel").clicked() {
                        acts.push(Act::Cancel);
                    }
                }
                Stage::Ready(_) => {
                    egui::ScrollArea::vertical()
                        .id_salt("insert_body")
                        .max_height(max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| body(ui, &mut st, &into, picking, &mut acts));
                    ui.separator();
                    buttons(ui, &st, &mut acts);
                }
            }
        });
    app.insert = Some(st);
    for a in acts {
        match a {
            Act::Ok => {
                accept(app);
            }
            Act::Cancel => cancel(app),
            Act::Zoom(i) => zoom_to_issue(app, i),
            Act::Reload(hidden) => reload(app, hidden),
            Act::PickPlane => toggle_plane_pick(app),
        }
    }
}

fn buttons(ui: &mut egui::Ui, st: &InsertDrawing, acts: &mut Vec<Act>) {
    let Some(r) = st.ready() else {
        return;
    };
    if let Some(e) = r.cache.error.as_ref().or(st.error.as_ref()) {
        ui.colored_label(Color32::from_rgb(255, 120, 100), e.as_str());
    }
    ui.horizontal(|ui| {
        let ok = ui
            .add_enabled(r.cache.error.is_none(), egui::Button::new("OK"))
            .on_hover_text("Insert (Enter) - one undo step");
        if ok.clicked() {
            acts.push(Act::Ok);
        }
        if ui.button("Cancel").on_hover_text("Esc").clicked() {
            acts.push(Act::Cancel);
        }
        ui.label(RichText::new("live preview").weak().small());
    });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(3.0);
    ui.label(RichText::new(text).strong());
}

fn body(ui: &mut egui::Ui, st: &mut InsertDrawing, into: &str, picking: bool, acts: &mut Vec<Act>) {
    let format = st.format;
    let name = st.file_name();
    let target_is_plane = matches!(st.target, Target::Plane(_));
    let selected = st.selected_issue;
    let dragging = st.drag.is_some();
    let Stage::Ready(r) = &mut st.stage else {
        return;
    };
    // ----- file, units, target -----
    let kind = match format {
        Format::Svg => "SVG",
        Format::Dxf => "DXF",
    };
    ui.label(RichText::new(format!("{name} · {kind}")).strong());
    match &r.drawing.units.source {
        UnitSource::Declared(s) => {
            ui.label(format!("Declared units: {s}"));
        }
        UnitSource::Assumed(s) => {
            ui.colored_label(WARN, format!("No units in the file. Assumed: {s}"));
        }
    }
    units_row(ui, r);
    ui.horizontal(|ui| {
        ui.label(format!("Into: {into}"));
        if target_is_plane
            && ui
                .selectable_label(picking, "Pick plane")
                .on_hover_text("Click a plane or planar face in the view")
                .clicked()
        {
            acts.push(Act::PickPlane);
        }
    });
    // ----- size -----
    heading(ui, "Size");
    size_rows(ui, r, &mut st.reference);
    // ----- position -----
    let Stage::Ready(r) = &mut st.stage else {
        return;
    };
    heading(ui, "Position");
    position_rows(ui, r);
    // ----- layers -----
    layers(ui, r, format, acts);
    // ----- healing and diagnostics -----
    heading(ui, "Healing");
    healing(ui, r);
    diagnostics(ui, r, selected, acts);
    ui.add_space(3.0);
    ui.checkbox(&mut r.opts.construction, "As construction geometry");
    r.refresh(dragging);
}

/// A length field in millimetres.
fn len_value(v: &mut f64) -> DragValue<'_> {
    let speed = (v.abs() * 0.005).max(0.01);
    DragValue::new(v).speed(speed).suffix(" mm").max_decimals(6)
}

fn units_row(ui: &mut egui::Ui, r: &mut Ready) {
    let file_size = r
        .cache
        .chosen
        .bounds()
        .or_else(|| r.drawing.bounds())
        .map_or(cad_math::Vec2::ZERO, |(lo, hi)| hi - lo);
    let size_at = |k: f64| {
        let s = file_size * k;
        format!("{} × {} mm", short(s.x), short(s.y))
    };
    let file_k = r.drawing.units.mm_per_unit;
    let label = |u: Option<usize>| match u.and_then(|i| UNITS.get(i)) {
        None => format!("As in the file: {}", size_at(file_k)),
        Some((n, _, k)) => format!("{n}: {}", size_at(*k)),
    };
    ui.horizontal(|ui| {
        ui.label("Units");
        egui::ComboBox::from_id_salt("insert_units")
            .width(250.0)
            .selected_text(label(r.opts.units))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut r.opts.units, None, label(None));
                for (i, u) in UNITS.iter().enumerate() {
                    ui.selectable_value(&mut r.opts.units, Some(i), label(Some(i)))
                        .on_hover_text(u.1);
                }
            });
    });
}

/// A size for the units list.
fn short(v: f64) -> String {
    if v >= 1000.0 {
        format!("{v:.0}")
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.3}")
    }
}

fn size_rows(ui: &mut egui::Ui, r: &mut Ready, reference: &mut Reference) {
    let size = r.size();
    ui.horizontal(|ui| {
        for axis in 0..2 {
            if axis == 1 {
                ui.label("×");
            }
            let mut v = size[axis];
            let speed = (v.abs() * 0.005).max(0.01);
            let resp = ui
                .add(
                    DragValue::new(&mut v)
                        .speed(speed)
                        .range(1e-6..=1e9)
                        .suffix(" mm")
                        .max_decimals(6),
                )
                .on_hover_text(if axis == 0 { "Width" } else { "Height" });
            if resp.changed() {
                r.set_size(axis, v);
            }
        }
        ui.checkbox(&mut r.opts.lock_aspect, "Lock").on_hover_text(
            "On: width and height scale together. Off: typing one stretches only that \
                 direction.",
        );
    });
    ui.horizontal(|ui| {
        ui.label("Scale");
        let mut pct = r.cache.scale * 100.0;
        let speed = (pct * 0.005).max(0.01);
        let resp = ui.add(
            DragValue::new(&mut pct)
                .speed(speed)
                .range(1e-6..=1e9)
                .suffix(" %")
                .max_decimals(4),
        );
        if resp.changed() {
            r.opts.fit = None;
            r.opts.scale = pct / 100.0;
        }
        if ui
            .selectable_label(reference.armed, "Scale by reference")
            .on_hover_text(
                "Click two points of the preview (curve ends snap), then type their real \
                 distance",
            )
            .clicked()
        {
            *reference = Reference {
                armed: !reference.armed,
                ..Default::default()
            };
        }
    });
    if let Some(f) = r.opts.fit {
        let what = match f {
            Fit::Width(_) => "the width",
            Fit::Height(_) => "the height",
            Fit::Box(..) => "the box",
        };
        ui.label(
            RichText::new(format!("Scaled to fit {what}"))
                .weak()
                .small(),
        );
    }
    if r.opts.stretch != [1.0, 1.0] {
        ui.horizontal(|ui| {
            ui.label(format!(
                "Stretch X {:.4} · Y {:.4}",
                r.opts.stretch[0], r.opts.stretch[1]
            ));
            if ui.small_button("Reset").clicked() {
                r.opts.stretch = [1.0, 1.0];
            }
        });
    }
    if reference.armed {
        ui.label(
            RichText::new(match reference.points.len() {
                0 => "Click the first point on the preview",
                _ => "Click the second point",
            })
            .color(WARN),
        );
    }
    if let Some(measured) = reference_distance(r, &reference.points) {
        ui.horizontal(|ui| {
            ui.label(format!("Measured {}, make it", fmt_len(measured)));
            ui.add(len_value(&mut reference.distance));
            if ui.button("Apply").clicked() {
                let (a, b) = (reference.points[0], reference.points[1]);
                if r.scale_to_reference(a, b, reference.distance) {
                    reference.points.clear();
                }
            }
        });
    }
}

fn position_rows(ui: &mut egui::Ui, r: &mut Ready) {
    ui.horizontal(|ui| {
        ui.label("Anchor");
        egui::ComboBox::from_id_salt("insert_anchor")
            .width(96.0)
            .selected_text(anchor_label(r.opts.anchor))
            .show_ui(ui, |ui| {
                for (a, _) in Anchor::ALL {
                    ui.selectable_value(&mut r.opts.anchor, a, anchor_label(a));
                }
            });
        ui.label("at");
        ui.add(len_value(&mut r.opts.at.x).prefix("X "));
        ui.add(len_value(&mut r.opts.at.y).prefix("Y "));
    });
    ui.horizontal(|ui| {
        ui.label("Rotate");
        ui.add(
            DragValue::new(&mut r.opts.rotate)
                .speed(0.5)
                .range(-360.0..=360.0)
                .suffix("°")
                .max_decimals(4),
        );
        ui.label("Mirror");
        ui.checkbox(&mut r.opts.mirror[0], "X")
            .on_hover_text("Left-right");
        ui.checkbox(&mut r.opts.mirror[1], "Y")
            .on_hover_text("Top-bottom");
    });
    ui.horizontal(|ui| {
        ui.label("Skew");
        for (k, axis) in ["X ", "Y "].into_iter().enumerate() {
            ui.add(
                DragValue::new(&mut r.opts.skew[k])
                    .speed(0.25)
                    .range(-88.9..=88.9)
                    .prefix(axis)
                    .suffix("°")
                    .max_decimals(4),
            );
        }
    });
}

fn layers(ui: &mut egui::Ui, r: &mut Ready, format: Format, acts: &mut Vec<Act>) {
    let n = r.drawing.layers.len();
    let mut counts = vec![0usize; n];
    for s in &r.drawing.shapes {
        if let Some(c) = counts.get_mut(s.layer) {
            *c += 1;
        }
    }
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Layers ({n})")).strong());
        if n > 1 {
            if ui.small_button("All").clicked() {
                r.opts.layers.iter_mut().for_each(|l| *l = true);
            }
            if ui.small_button("None").clicked() {
                r.opts.layers.iter_mut().for_each(|l| *l = false);
            }
        }
    });
    egui::ScrollArea::vertical()
        .id_salt("insert_layers")
        .max_height(90.0)
        .show(ui, |ui| {
            for (i, l) in r.drawing.layers.iter().enumerate() {
                let Some(on) = r.opts.layers.get_mut(i) else {
                    continue;
                };
                let mut text = format!("{} ({})", l.name, counts[i]);
                if !l.visible {
                    text += " · hidden in the file";
                }
                ui.checkbox(on, text);
            }
        });
    if format == Format::Svg {
        let mut hidden = r.opts.include_hidden;
        if ui
            .checkbox(&mut hidden, "Include hidden elements")
            .on_hover_text("Reads the file again with hidden layers and elements (display:none)")
            .changed()
        {
            acts.push(Act::Reload(hidden));
        }
    }
}

fn healing(ui: &mut egui::Ui, r: &mut Ready) {
    ui.horizontal(|ui| {
        ui.label("Join ends closer than");
        let mut t = r.opts.tolerance;
        let speed = (t * 0.02).max(1e-6);
        let resp = ui.add(
            DragValue::new(&mut t)
                .speed(speed)
                .range(0.0..=1000.0)
                .suffix(" mm")
                .max_decimals(6),
        );
        if resp.changed() {
            r.opts.tolerance = t;
            r.opts.tolerance_auto = false;
        }
        if r.opts.tolerance_auto {
            ui.label(RichText::new("auto").weak().small())
                .on_hover_text("0.01 mm, at most a quarter of the shortest piece");
        } else if ui.small_button("Auto").clicked() {
            r.opts.tolerance_auto = true;
            r.reset_auto_tolerance();
        }
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut r.opts.remove_duplicates, "Remove duplicates")
            .on_hover_text("A curve drawn twice (a fill and its outline) is inserted once");
        let largest = r
            .cache
            .healed
            .issues
            .iter()
            .filter_map(|i| match i.kind {
                IssueKind::Gap { size } => Some(size),
                _ => None,
            })
            .fold(0.0f64, f64::max);
        if largest > 0.0
            && ui
                .button(format!("Close gaps up to {}", fmt_len(largest)))
                .on_hover_text("Raises the join tolerance just above the largest gap listed")
                .clicked()
        {
            r.close_gaps();
        }
    });
}

fn diagnostics(ui: &mut egui::Ui, r: &Ready, selected: Option<usize>, acts: &mut Vec<Act>) {
    let h = &r.cache.healed;
    let s = &h.stats;
    let gaps = h
        .issues
        .iter()
        .filter(|i| matches!(i.kind, IssueKind::Gap { .. }))
        .count();
    let normal = ui.visuals().text_color();
    let warn = |n: usize| if n > 0 { WARN } else { normal };
    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "{} curves · {} closed loops ·",
            s.curves, s.closed_loops
        ));
        ui.colored_label(warn(s.open_ends), format!("{} open ends", s.open_ends));
        ui.label("·");
        ui.colored_label(warn(gaps), format!("{gaps} gaps"));
        ui.label("·");
        ui.colored_label(warn(s.crossings), format!("{} crossings", s.crossings));
    });
    ui.label(
        RichText::new(format!(
            "Fixed: {} ends joined{} · {} duplicates · {} tiny pieces removed",
            s.gaps_closed,
            if s.gaps_closed > 0 {
                format!(" (largest move {})", fmt_len(s.largest_gap_closed))
            } else {
                String::new()
            },
            s.duplicates_removed,
            s.degenerate_removed
        ))
        .weak()
        .small(),
    );
    if !h.issues.is_empty() {
        egui::ScrollArea::vertical()
            .id_salt("insert_issues")
            .max_height(110.0)
            .show(ui, |ui| {
                for (i, issue) in h.issues.iter().enumerate() {
                    let what = match issue.kind {
                        IssueKind::OpenEnd => "Open end".to_string(),
                        IssueKind::Gap { size } => format!("Gap {}", fmt_len(size)),
                        IssueKind::Branch { ends } => format!("{ends} ends meet"),
                        IssueKind::Crossing => "Crossing".to_string(),
                    };
                    let source = issue
                        .shape
                        .and_then(|k| r.cache.chosen.shapes.get(k))
                        .map(|s| s.source.as_str())
                        .filter(|s| !s.is_empty())
                        .map_or(String::new(), |s| format!(" · {s}"));
                    let text =
                        RichText::new(format!("{what}{source}")).color(issue_color(&issue.kind));
                    let resp = ui
                        .selectable_label(selected == Some(i), text)
                        .on_hover_text("Zoom to it");
                    if resp.clicked() {
                        acts.push(Act::Zoom(i));
                    }
                }
            });
    }
    if !r.drawing.notes.is_empty() {
        egui::CollapsingHeader::new(format!("Reader notes ({})", r.drawing.notes.len()))
            .id_salt("insert_notes")
            .show(ui, |ui| {
                for n in &r.drawing.notes {
                    let count = if n.count > 1 {
                        format!(" ×{}", n.count)
                    } else {
                        String::new()
                    };
                    ui.label(format!("{}{count}", n.message))
                        .on_hover_text(n.source.as_str());
                }
            });
    }
}
