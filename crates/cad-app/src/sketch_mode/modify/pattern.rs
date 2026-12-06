//! The sketch pattern tools. A small floating dialog (in the style of the
//! feature dialogs) holds the pattern; the viewport picks what the armed
//! field asks for (the objects, a direction line, the centre). The preview
//! is the kernel's own pattern on a copy of the sketch.

use super::handles::{self, Knob, ValueHandle};
use super::offset::ghosts_of;
use super::transform::centroid;
use super::{
    Cx, EntityId, Ghost, GhostKind, Sketch, SketchTool, Vec2, clear_draft, command, hovered_curve,
    id_list, is_line, nice_below, run_spec, selection, toggle_selection, tol, uv,
};
use crate::app::CadApp;
use crate::sketch_mode::snap_cursor;
use crate::sketch_tools::{FieldId, parse_field_with_settings};
use cad_doc::Parameters;
use cad_sketch::Entity;
use cad_sketch::modify::{CircularPattern, RectangularPattern};
use egui::{ComboBox, Grid, RichText, TextEdit};
use serde_json::{Value, json};

/// Which pattern the dialog makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternKind {
    /// Copies in a grid.
    Rectangular,
    /// Copies round a centre.
    Circular,
}

/// What the distance of a direction means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistType {
    /// The distance between neighbouring copies.
    Spacing,
    /// The distance from the first copy to the last.
    Extent,
}

/// The field the next viewport click goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm {
    /// Select or deselect the objects to pattern.
    Objects,
    /// Pick a line for the first direction.
    Direction1,
    /// Pick a line for the second direction.
    Direction2,
    /// Pick the centre of a circular pattern.
    Center,
}

/// One direction of a rectangular pattern.
#[derive(Clone, Debug, PartialEq)]
pub struct DirSpec {
    /// A sketch line that gives the direction (`None`: the X axis, or
    /// perpendicular to the first direction).
    pub line: Option<EntityId>,
    /// Go the other way.
    pub flip: bool,
    /// Instances in this direction, the original included.
    pub count: String,
    /// What `distance` means.
    pub dist_type: DistType,
    /// Distance (a number or an expression).
    pub distance: String,
}

impl DirSpec {
    fn new(count: &str, distance: &str) -> Self {
        Self {
            line: None,
            flip: false,
            count: count.into(),
            dist_type: DistType::Spacing,
            distance: distance.into(),
        }
    }
}

/// The open pattern dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct PatternDialog {
    /// Units for typed values in this pattern.
    pub settings: cad_doc::DocumentSettings,
    /// Which pattern.
    pub kind: PatternKind,
    /// What viewport clicks do.
    pub armed: Arm,
    /// The first direction.
    pub d1: DirSpec,
    /// Is there a second direction?
    pub second: bool,
    /// The second direction.
    pub d2: DirSpec,
    /// Centre of a circular pattern.
    pub center: Option<Vec2>,
    /// The sketch point the centre was picked on, if any: the pattern
    /// turns about it (the Center Point).
    pub center_point: Option<EntityId>,
    /// Instances of a circular pattern.
    pub count: String,
    /// Angle of a circular pattern in degrees.
    pub angle: String,
    /// Why the pattern cannot be made now.
    pub error: Option<String>,
    /// The defaults were fitted to the selection.
    pub inited: bool,
    /// The pattern being edited (PAT-02: its glyph was double-clicked):
    /// OK changes it with `sketch.pattern_edit` instead of making a new one.
    pub editing: Option<cad_sketch::PatternId>,
}

impl PatternDialog {
    /// A dialog with the usual defaults.
    pub fn new(kind: PatternKind) -> Self {
        Self {
            settings: Default::default(),
            kind,
            armed: Arm::Objects,
            d1: DirSpec::new("3", "10"),
            second: false,
            d2: DirSpec::new("2", "10"),
            center: None,
            center_point: None,
            count: "6".into(),
            angle: "360".into(),
            error: None,
            inited: false,
            editing: None,
        }
    }

    /// The dialog of an existing pattern, with its current values.
    pub fn of_pattern(sk: &Sketch, pid: cad_sketch::PatternId) -> Option<Self> {
        use cad_sketch::{PatternCenter, PatternDir, PatternLayout};
        let p = sk.patterns.get(&pid)?;
        let mut d = match p.layout {
            PatternLayout::Rectangular { axes } => {
                let mut d = PatternDialog::new(PatternKind::Rectangular);
                let spec = |a: &cad_sketch::PatternAxis| DirSpec {
                    line: match a.dir {
                        PatternDir::Line { line, .. } => Some(line),
                        _ => None,
                    },
                    flip: a.distance < 0.0,
                    count: a.quantity.to_string(),
                    dist_type: if a.extent {
                        DistType::Extent
                    } else {
                        DistType::Spacing
                    },
                    distance: text_of(a.distance.abs()),
                };
                d.d1 = spec(&axes[0]);
                d.second = axes[1].quantity > 1;
                if d.second {
                    d.d2 = spec(&axes[1]);
                }
                d
            }
            PatternLayout::Circular {
                center,
                quantity,
                angle,
                ..
            } => {
                let mut d = PatternDialog::new(PatternKind::Circular);
                d.center = center.position(sk);
                d.center_point = match center {
                    PatternCenter::Point(p) => Some(p),
                    PatternCenter::Fixed(_) => None,
                };
                d.count = quantity.to_string();
                d.angle = text_of(angle.to_degrees());
                d
            }
        };
        d.editing = Some(pid);
        d.inited = true;
        Some(d)
    }

    /// Drops references to lines that no longer exist.
    pub fn sanitize(&mut self, sk: &Sketch) {
        for d in [&mut self.d1, &mut self.d2] {
            if d.line.is_some_and(|l| !is_line(sk, l)) {
                d.line = None;
            }
        }
    }

    /// Fits the default spacing to the size of the selection.
    fn fit(&mut self, sk: &Sketch, sel: &[EntityId]) {
        let mut lo = Vec2::splat(f64::INFINITY);
        let mut hi = Vec2::splat(f64::NEG_INFINITY);
        for id in sel {
            let pts = match sk.entities.get(id) {
                Some(Entity::Point { pos }) => vec![*pos],
                Some(_) => super::poly(sk, *id),
                None => vec![],
            };
            for p in pts {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        if lo.x.is_finite() && hi.x.is_finite() {
            let size = hi - lo;
            let gap = |s: f64| nice_below((s * 1.5).max(1.0));
            self.d1.distance = format!(
                "{}{}",
                gap(size.x),
                if self.settings == cad_doc::DocumentSettings::default() {
                    ""
                } else {
                    "mm"
                }
            );
            self.d2.distance = format!(
                "{}{}",
                gap(size.y),
                if self.settings == cad_doc::DocumentSettings::default() {
                    ""
                } else {
                    "mm"
                }
            );
        }
        self.inited = true;
    }
}

// ---------------------------------------------------------------------
// Building the pattern from the dialog
// ---------------------------------------------------------------------

fn parse_count(text: &str) -> Result<usize, String> {
    match text.trim().parse::<usize>() {
        Ok(n) if (1..=2000).contains(&n) => Ok(n),
        _ => Err("the quantity must be a whole number from 1 to 2000".into()),
    }
}

fn parse_length(
    text: &str,
    params: &Parameters,
    settings: cad_doc::DocumentSettings,
) -> Result<f64, String> {
    parse_field_with_settings(FieldId::Distance, text, params, settings).map_err(|e| match e {
        crate::sketch_tools::FieldError::Empty => "enter a distance".to_string(),
        crate::sketch_tools::FieldError::Invalid(m) => m,
    })
}

/// The direction a line gives, from its start to its end.
fn line_direction(sk: &Sketch, line: EntityId) -> Option<Vec2> {
    match sk.entities.get(&line)? {
        Entity::Line { start, end } => {
            (sk.point(*end).ok()? - sk.point(*start).ok()?).try_normalize()
        }
        _ => None,
    }
}

/// A rectangular pattern as the kernel takes it, and the arguments of
/// `sketch.pattern_rectangular` (without the entities).
pub(super) fn build_rect(
    d: &PatternDialog,
    sk: &Sketch,
    params: &Parameters,
) -> Result<(RectangularPattern, Value), String> {
    let one = |spec: &DirSpec, suffix: &str| -> Result<(usize, f64, Value), String> {
        let n = parse_count(&spec.count)?;
        let dist = parse_length(&spec.distance, params, d.settings)?;
        let sign = if spec.flip { -1.0 } else { 1.0 };
        let (spacing, args) = match spec.dist_type {
            DistType::Spacing => (
                sign * dist,
                json!({ format!("spacing{suffix}"): sign * dist }),
            ),
            DistType::Extent => {
                if n < 2 {
                    return Err("an extent needs a quantity of 2 or more".into());
                }
                (
                    sign * dist / (n - 1) as f64,
                    json!({ format!("distance{suffix}"): sign * dist }),
                )
            }
        };
        Ok((n, spacing, args))
    };
    let dir1 =
        d.d1.line
            .and_then(|l| line_direction(sk, l))
            .unwrap_or(Vec2::X);
    let (n1, s1, a1) = one(&d.d1, "")?;
    let mut args = json!({"direction": uv(dir1), "count": n1});
    if let Some(l) = d.d1.line {
        args["direction_line"] = json!(l.0);
    }
    let merge = |args: &mut Value, extra: Value| {
        if let (Some(a), Some(e)) = (args.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                a.insert(k.clone(), v.clone());
            }
        }
    };
    merge(&mut args, a1);
    let (n2, s2, dir2) = if d.second {
        let dir2 =
            d.d2.line
                .and_then(|l| line_direction(sk, l))
                .unwrap_or(dir1.perp());
        let (n2, s2, a2) = one(&d.d2, "2")?;
        merge(&mut args, a2);
        args["count2"] = json!(n2);
        if let Some(l) = d.d2.line {
            args["direction2"] = uv(dir2);
            args["direction2_line"] = json!(l.0);
        }
        (n2, s2, dir2)
    } else {
        (1, 0.0, dir1.perp())
    };
    if n1 * n2 < 2 {
        return Err("a pattern needs at least two instances".into());
    }
    if n1 * n2 > 5000 {
        return Err("a pattern may have at most 5000 instances".into());
    }
    Ok((
        RectangularPattern {
            direction: dir1,
            count: n1,
            spacing: s1,
            direction2: dir2,
            count2: n2,
            spacing2: s2,
            line: d.d1.line,
            line2: d.d2.line.filter(|_| d.second),
            extent: [
                d.d1.dist_type == DistType::Extent,
                d.second && d.d2.dist_type == DistType::Extent,
            ],
            symmetric: [false; 2],
        },
        args,
    ))
}

/// A circular pattern and the arguments of `sketch.pattern_circular` (without
/// the entities).
pub(super) fn build_circ(
    d: &PatternDialog,
    params: &Parameters,
) -> Result<(CircularPattern, Value), String> {
    let center = d.center.ok_or("click the centre of the pattern")?;
    let count = parse_count(&d.count)?;
    if count < 2 {
        return Err("a pattern needs at least two instances".into());
    }
    let angle = parse_field_with_settings(FieldId::Angle, &d.angle, params, d.settings).map_err(
        |e| match e {
            crate::sketch_tools::FieldError::Empty => "enter an angle".to_string(),
            crate::sketch_tools::FieldError::Invalid(m) => m,
        },
    )?;
    Ok((
        CircularPattern {
            center,
            count,
            angle: angle.to_radians(),
            center_point: d.center_point,
            symmetric: false,
        },
        match d.center_point {
            Some(p) => {
                json!({"center": uv(center), "center_point": p.0, "count": count, "angle": angle})
            }
            None => json!({"center": uv(center), "count": count, "angle": angle}),
        },
    ))
}

/// Preview ghosts (the kernel's copies) and the command for the dialog's
/// current values.
fn evaluate(
    d: &PatternDialog,
    sk: &Sketch,
    params: &Parameters,
    entities: &[EntityId],
    tol: &cad_math::Tolerance,
) -> Result<(Vec<Ghost>, Value), String> {
    if entities.is_empty() {
        return Err("select the curves to pattern".into());
    }
    let mut work = sk.clone();
    // Editing: the preview is the pattern made again from its originals.
    if let Some(pid) = d.editing
        && let Some(p) = work.patterns.shift_remove(&pid)
    {
        for c in p.copies() {
            work.remove_entity(c);
        }
    }
    let (copies, mut args) = match d.kind {
        PatternKind::Rectangular => {
            let (pat, args) = build_rect(d, sk, params)?;
            let r = cad_sketch::modify::pattern_rectangular(&mut work, entities, &pat, tol)
                .map_err(|e| e.to_string())?;
            (r.copies, args)
        }
        PatternKind::Circular => {
            let (pat, args) = build_circ(d, params)?;
            let r = cad_sketch::modify::pattern_circular(&mut work, entities, &pat, tol)
                .map_err(|e| e.to_string())?;
            (r.copies, args)
        }
    };
    args["entities"] = json!(id_list(entities));
    if let Some(pid) = d.editing {
        args = edit_args(&args, pid, d);
    }
    let ids: Vec<EntityId> = copies.iter().flatten().copied().collect();
    Ok((ghosts_of(&work, &ids), args))
}

/// The arguments of `sketch.pattern_edit` for the values of a dialog
/// opened on pattern `pid` (`create` holds the arguments that would make
/// the pattern anew).
fn edit_args(create: &Value, pid: cad_sketch::PatternId, d: &PatternDialog) -> Value {
    let mut v = json!({"pattern": pid.0});
    for key in [
        "count",
        "spacing",
        "distance",
        "count2",
        "spacing2",
        "distance2",
        "angle",
    ] {
        if let Some(x) = create.get(key) {
            v[key] = x.clone();
        }
    }
    if d.kind == PatternKind::Rectangular && !d.second {
        v["count2"] = json!(1);
    }
    v
}

/// Opens the dialog of pattern `pid` (a double-click on its glyph), with
/// its originals selected.
pub(crate) fn edit(app: &mut CadApp, pid: cad_sketch::PatternId) {
    let Some(sk) = app.sketch_ref() else {
        return;
    };
    let Some(mut d) = PatternDialog::of_pattern(sk, pid) else {
        return;
    };
    let sources = sk.patterns[&pid].sources.clone();
    d.settings = app.session.document.settings();
    if d.settings != cad_doc::DocumentSettings::default() {
        d.d1.distance = crate::document_settings::stored_expression(
            &d.d1.distance,
            cad_doc::Unit::Length,
            &app.session.document,
        );
        d.d2.distance = crate::document_settings::stored_expression(
            &d.d2.distance,
            cad_doc::Unit::Length,
            &app.session.document,
        );
        d.angle = crate::document_settings::stored_expression(
            &d.angle,
            cad_doc::Unit::Angle,
            &app.session.document,
        );
    }
    app.sketch.set_tool(match d.kind {
        PatternKind::Rectangular => SketchTool::RectangularPattern,
        PatternKind::Circular => SketchTool::CircularPattern,
    });
    app.session.selection.sketch_entities = sources;
    app.session.selection.sketch_constraints.clear();
    app.session.revision += 1;
    app.sketch.modify.pattern = Some(d);
}

// ---------------------------------------------------------------------
// Manipulators
// ---------------------------------------------------------------------

/// A value as the dialog's text shows it.
fn text_of(v: f64) -> String {
    crate::sketch_tools::format_value(FieldId::Distance.unit(), v)
}

/// How many spacings the extent of a direction spans: the extent is what
/// its arrow shows, the dialog may hold the spacing.
fn spans(spec: &DirSpec) -> f64 {
    match spec.dist_type {
        DistType::Extent => 1.0,
        DistType::Spacing => parse_count(&spec.count).map_or(1, |n| n.max(2) - 1) as f64,
    }
}

/// The signed extent of a direction: from the original to the last copy,
/// negative when flipped.
fn extent(spec: &DirSpec, params: &Parameters, settings: cad_doc::DocumentSettings) -> Option<f64> {
    let dist = parse_length(&spec.distance, params, settings).ok()?;
    let sign = if spec.flip { -1.0 } else { 1.0 };
    Some(sign * dist * spans(spec))
}

/// Writes a dragged value into the dialog: the extent of a direction (its
/// distance and Flip) or the angle of a circular pattern.
pub(super) fn set_knob(d: &mut PatternDialog, knob: Knob, v: f64) {
    match knob {
        Knob::PatternDir1 | Knob::PatternDir2 => {
            let spec = if knob == Knob::PatternDir1 {
                &mut d.d1
            } else {
                &mut d.d2
            };
            if v.abs() < 1e-9 {
                // Through the original: keep the side it came from.
                return;
            }
            spec.flip = v < 0.0;
            spec.distance = format!(
                "{}{}",
                text_of(v.abs() / spans(spec)),
                if d.settings == cad_doc::DocumentSettings::default() {
                    ""
                } else {
                    "mm"
                }
            );
        }
        Knob::PatternAngle => {
            let a = v.clamp(-360.0, 360.0);
            if a.abs() >= 1e-9 {
                d.angle = format!(
                    "{}{}",
                    text_of(a),
                    if d.settings == cad_doc::DocumentSettings::default() {
                        ""
                    } else {
                        "deg"
                    }
                );
            }
        }
        _ => {}
    }
}

/// The manipulators of the dialog: an arrow at the last copy of each
/// direction of a rectangular pattern, measured from the middle of the
/// selection, and for a circular pattern a ball at the end of its total
/// angle that turns about the centre.
fn layout(
    d: &PatternDialog,
    sk: &Sketch,
    params: &Parameters,
    sel: &[EntityId],
    upp: f64,
) -> Vec<ValueHandle> {
    let mut v = Vec::new();
    let Some(mid) = centroid(sk, sel) else {
        return v;
    };
    match d.kind {
        PatternKind::Rectangular => {
            let dir1 =
                d.d1.line
                    .and_then(|l| line_direction(sk, l))
                    .unwrap_or(Vec2::X);
            let mut dirs = vec![(Knob::PatternDir1, &d.d1, dir1)];
            if d.second {
                let dir2 =
                    d.d2.line
                        .and_then(|l| line_direction(sk, l))
                        .unwrap_or(dir1.perp());
                dirs.push((Knob::PatternDir2, &d.d2, dir2));
            }
            for (knob, spec, dir) in dirs {
                let Some(e) = extent(spec, params, d.settings) else {
                    continue;
                };
                // The arrow points away from the original, the way the
                // copies go; the value is still measured along the
                // direction, so dragging back through the original flips.
                if let Some(mut h) = ValueHandle::arrow(knob, mid + dir * e, dir, 1.0, e) {
                    if e < 0.0 {
                        h.motion = handles::Motion::Slide {
                            axis: -dir,
                            rate: -1.0,
                        };
                    }
                    v.push(h);
                }
            }
        }
        PatternKind::Circular => {
            let Some(center) = d.center else {
                return v;
            };
            let Ok(angle) = parse_field_with_settings(FieldId::Angle, &d.angle, params, d.settings)
            else {
                return v;
            };
            // Just outside the circle through the middle of the selection
            // (so at a full turn the ball does not cover the original), or
            // a circle of a fixed size on the screen when that is the
            // centre.
            let arm = mid - center;
            let radius = (arm.length() + upp * 24.0).max(upp * 50.0);
            let from = if arm.length() > 1e-9 {
                arm.to_angle()
            } else {
                0.0
            };
            let to = from + angle.to_radians();
            let at = center + Vec2::from_angle(to) * radius;
            if let Some(mut h) = ValueHandle::ball(
                Knob::PatternAngle,
                at,
                center,
                180.0 / std::f64::consts::PI,
                angle,
            ) {
                h.arc = Some((center, radius, from, to));
                v.push(h);
            }
        }
    }
    v
}

// ---------------------------------------------------------------------
// The tool
// ---------------------------------------------------------------------

fn command_of(kind: PatternKind) -> &'static str {
    match kind {
        PatternKind::Rectangular => "sketch.pattern_rectangular",
        PatternKind::Circular => "sketch.pattern_circular",
    }
}

/// Runs the pattern of the open dialog. Returns whether it was made (the
/// dialog is closed and the tool left then).
pub(super) fn accept(app: &mut CadApp) -> bool {
    let Some(d) = app.sketch.modify.pattern.clone() else {
        return false;
    };
    let sel = selection(app);
    let args = match app.sketch_ref() {
        Some(sk) => {
            evaluate(&d, sk, app.session.document.parameters(), &sel, &tol(app)).map(|(_, a)| a)
        }
        None => Err("no sketch".into()),
    };
    match args {
        Ok(args) => {
            let name = if d.editing.is_some() {
                "sketch.pattern_edit"
            } else {
                command_of(d.kind)
            };
            if run_spec(app, &command(name, args), &[]).is_some() {
                app.sketch.set_tool(SketchTool::Select);
                return true;
            }
            false
        }
        Err(e) => {
            app.sketch.say(e);
            false
        }
    }
}

/// The pattern tools: a dialog plus clicks for the armed field.
pub(super) fn pattern_tool(app: &mut CadApp, cx: &Cx) {
    app.sketch.cursor = None;
    clear_draft(app);
    let sel = selection(app);
    app.sketch.modify.stage = usize::from(!sel.is_empty());
    let kind = if app.sketch.tool == SketchTool::CircularPattern {
        PatternKind::Circular
    } else {
        PatternKind::Rectangular
    };
    // The manipulators first: a drag writes into the dialog, and a press on
    // one is not a pick.
    let grab = handles::step(app, cx);
    let mut d = app.sketch.modify.pattern.take().unwrap_or_else(|| {
        let mut dialog = PatternDialog::new(kind);
        if app.session.document.settings() != cad_doc::DocumentSettings::default() {
            dialog.angle = "360deg".into();
        }
        dialog
    });
    d.settings = app.session.document.settings();
    if let Some(sk) = app.sketch_ref().cloned() {
        d.sanitize(&sk);
        if !d.inited {
            d.fit(&sk, &sel);
            // Something to pattern is selected already: the centre is next.
            if !sel.is_empty() && kind == PatternKind::Circular {
                d.armed = Arm::Center;
            }
        }
        // Preview.
        let params = app.session.document.parameters();
        let hs = match evaluate(&d, &sk, params, &sel, &tol(app)) {
            Ok((ghosts, _)) => {
                d.error = None;
                app.sketch.modify.ghosts.extend(ghosts);
                let at = centroid(&sk, &sel).unwrap_or(Vec2::ZERO);
                let upp = handles::upp_at(app, cx.frame, at, cx.ppp);
                layout(&d, &sk, params, &sel, upp)
            }
            Err(e) => {
                d.error = Some(e);
                Vec::new()
            }
        };
        // While a drag runs into a value that cannot be made, the last
        // handles stay so the drag can come back.
        if !hs.is_empty() || handles::dragging(app).is_none() {
            handles::set(app, hs);
        }
    }
    if let Some(c) = d.center {
        app.sketch.modify.ghosts.push(Ghost {
            pts: vec![c],
            kind: GhostKind::Preview,
        });
    }
    // The centre snaps to points and curves.
    if d.armed == Arm::Center
        && let Some(raw) = app.sketch.hover_uv
    {
        let snap = snap_cursor(app, cx.frame, cx.sketch_id, cx.ppp, raw, &[], None);
        app.sketch.cursor = Some(snap);
    }
    if cx.clicked(app) && !grab.over {
        click(app, cx, &mut d, &sel);
    }
    let enter =
        cx.ctx.input(|i| i.key_pressed(egui::Key::Enter)) && !cx.ctx.egui_wants_keyboard_input();
    app.sketch.modify.pattern = Some(d);
    if enter {
        accept(app);
    }
}

fn click(app: &mut CadApp, cx: &Cx, d: &mut PatternDialog, sel: &[EntityId]) {
    let target = super::hovered_target(app);
    let arm = if cx.shift { Arm::Objects } else { d.armed };
    match arm {
        Arm::Objects => {
            if let Some(t) = target {
                let was_empty = sel.is_empty();
                toggle_selection(app, t);
                // The first object chosen moves a circular pattern on to its
                // centre.
                if was_empty && d.kind == PatternKind::Circular && d.center.is_none() {
                    d.armed = Arm::Center;
                }
            }
        }
        Arm::Direction1 | Arm::Direction2 => match hovered_curve(app) {
            Some(c) if app.sketch_ref().is_some_and(|sk| is_line(sk, c)) => {
                if arm == Arm::Direction1 {
                    d.d1.line = Some(c);
                } else {
                    d.d2.line = Some(c);
                }
                d.armed = Arm::Objects;
            }
            _ => app.sketch.say("Click a line for the direction"),
        },
        Arm::Center => {
            if let Some(snap) = app.sketch.cursor.clone() {
                d.center = Some(snap.pos);
                d.center_point = snap.point;
                d.armed = Arm::Objects;
            }
        }
    }
}

// ---------------------------------------------------------------------
// The dialog window
// ---------------------------------------------------------------------

fn direction_rows(
    ui: &mut egui::Ui,
    d: &mut DirSpec,
    label: &str,
    arm: Arm,
    armed: &mut Arm,
    id: &str,
) {
    ui.label(label);
    ui.horizontal(|ui| {
        let text = match d.line {
            Some(l) => format!("line #{}", l.0),
            None if arm == Arm::Direction2 => "perpendicular".to_string(),
            None => "X axis".to_string(),
        };
        if ui
            .selectable_label(*armed == arm, text)
            .on_hover_text("Click, then click a line in the sketch to use its direction")
            .clicked()
        {
            *armed = if *armed == arm { Arm::Objects } else { arm };
        }
        if d.line.is_some()
            && ui
                .small_button("\u{d7}")
                .on_hover_text("Default direction")
                .clicked()
        {
            d.line = None;
        }
        ui.checkbox(&mut d.flip, "Flip");
    });
    ui.end_row();
    ui.label("Quantity");
    ui.add(TextEdit::singleline(&mut d.count).desired_width(60.0));
    ui.end_row();
    ui.label("Distance type");
    ComboBox::from_id_salt(("pattern_dist_type", id))
        .selected_text(match d.dist_type {
            DistType::Spacing => "Spacing",
            DistType::Extent => "Extent",
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut d.dist_type, DistType::Spacing, "Spacing");
            ui.selectable_value(&mut d.dist_type, DistType::Extent, "Extent");
        });
    ui.end_row();
    ui.label("Distance");
    ui.add(TextEdit::singleline(&mut d.distance).desired_width(90.0));
    ui.end_row();
}

/// Shows the open pattern dialog and applies its buttons.
pub fn show_dialog(app: &mut CadApp, ctx: &egui::Context) {
    if app.session.active_sketch.is_none() {
        app.sketch.modify.pattern = None;
        return;
    }
    let Some(mut d) = app.sketch.modify.pattern.take() else {
        return;
    };
    d.settings = app.session.document.settings();
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Tool, "sketch_pattern_dialog");
    let selected = selection(app).len();
    let title = match (d.kind, d.editing.is_some()) {
        (PatternKind::Rectangular, false) => "Rectangular Pattern",
        (PatternKind::Circular, false) => "Circular Pattern",
        (PatternKind::Rectangular, true) => "Edit Rectangular Pattern",
        (PatternKind::Circular, true) => "Edit Circular Pattern",
    };
    let (mut ok, mut cancel) = (false, false);
    egui::Window::new(title)
        .id(egui::Id::new("sketch_pattern_dialog"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(280.0)
        .show(ctx, |ui| {
            Grid::new("sketch_pattern_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Objects");
                    if ui
                        .selectable_label(d.armed == Arm::Objects, format!("{selected} selected"))
                        .on_hover_text("Click curves in the sketch to select or deselect them")
                        .clicked()
                    {
                        d.armed = Arm::Objects;
                    }
                    ui.end_row();
                    match d.kind {
                        PatternKind::Rectangular => {
                            let mut armed = d.armed;
                            direction_rows(
                                ui,
                                &mut d.d1,
                                "Direction 1",
                                Arm::Direction1,
                                &mut armed,
                                "1",
                            );
                            ui.label("Direction 2");
                            ui.checkbox(&mut d.second, "Use a second direction");
                            ui.end_row();
                            if d.second {
                                direction_rows(
                                    ui,
                                    &mut d.d2,
                                    "  Direction",
                                    Arm::Direction2,
                                    &mut armed,
                                    "2",
                                );
                            }
                            d.armed = armed;
                        }
                        PatternKind::Circular => {
                            ui.label("Center");
                            let text = match d.center {
                                Some(c) => format!("{:.3}, {:.3}", c.x, c.y),
                                None => "click a point".to_string(),
                            };
                            if ui
                                .selectable_label(d.armed == Arm::Center, text)
                                .on_hover_text("Click, then click the centre point in the sketch")
                                .clicked()
                            {
                                d.armed = if d.armed == Arm::Center {
                                    Arm::Objects
                                } else {
                                    Arm::Center
                                };
                            }
                            ui.end_row();
                            ui.label("Quantity");
                            ui.add(TextEdit::singleline(&mut d.count).desired_width(60.0));
                            ui.end_row();
                            ui.label("Angle");
                            ui.add(TextEdit::singleline(&mut d.angle).desired_width(90.0));
                            ui.end_row();
                        }
                    }
                });
            if let Some(e) = &d.error {
                ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e.as_str());
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(d.error.is_none(), egui::Button::new("OK"))
                    .clicked()
                {
                    ok = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
                ui.label(RichText::new("live preview").weak().small());
            });
        });
    app.sketch.modify.pattern = Some(d);
    if cancel {
        app.sketch.set_tool(SketchTool::Select);
    } else if ok {
        accept(app);
    }
}
