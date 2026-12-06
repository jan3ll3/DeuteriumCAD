//! The sketch creation commands (`sketch.point`, `sketch.line`,
//! `sketch.polyline`, `sketch.rectangle`, `sketch.circle`, `sketch.arc`,
//! `sketch.polygon`, `sketch.slot`, `sketch.ellipse`, `sketch.spline`,
//! `sketch.conic`): argument parsing for each `mode` on top of the
//! construction helpers in `cad_sketch::create`.
//!
//! A command works on a copy of the sketch and replaces the document's
//! sketch only when the whole creation succeeded, so a rejected argument
//! never leaves half a shape behind (or an empty undo step). As for the
//! modify commands, a shape absurdly far out (a kilometre and a hundred
//! times the sketch's size) is refused, and so is one after which a sketch
//! that solved no longer does (the solver cannot settle it), or after which
//! a sketch that already failed fails worse ([`CreationGuard`]).
//!
//! Sizes (radius, diameter, width, minor radius) and the polygon rotation
//! may be given as text with units or parameters (`"10 mm"`, `"0.5 in"`,
//! `"Width/2"`, `"45 deg"`): the document's unit input (`unit_input`)
//! turns them into millimetres and degrees before the command runs, so the
//! shape gets the value and keeps no link to the text (a dimension made
//! with `sketch.constrain` is what keeps one).

use super::*;
use cad_sketch::{Created, Sketch, SketchError};

/// Runs one of the creation commands and builds its JSON result.
pub(super) fn execute(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let construction = bool_opt(args, "construction", false)?;
    let guard = CreationGuard::new(s, id)?;
    let mut work = s.document.sketch(id)?.sketch.clone();
    let created = match name {
        "sketch.point" => Created {
            curves: vec![work.add_point(vec2_req(args, "at")?)],
            ..Default::default()
        },
        "sketch.polyline" => {
            let closed = bool_opt(args, "closed", false)?;
            let pts = super::polyline_points(points_req(args, "points")?, closed)?;
            Created {
                curves: work.add_polyline(&pts, closed),
                ..Default::default()
            }
        }
        "sketch.line" => line(&mut work, args)?,
        "sketch.rectangle" => rectangle(&mut work, args)?,
        "sketch.circle" => circle(&mut work, args)?,
        "sketch.arc" => arc(&mut work, args)?,
        "sketch.polygon" => polygon(&mut work, args)?,
        "sketch.slot" => slot(&mut work, args)?,
        "sketch.ellipse" => ellipse(&mut work, args)?,
        "sketch.spline" => spline(&mut work, args)?,
        "sketch.conic" => conic(&mut work, args)?,
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    if construction {
        for c in &created.curves {
            work.set_construction(*c, true);
        }
    }
    guard.check_extent(&work)?;
    s.document.edit_sketch(id, |sk| *sk = work)?;
    let regen = s.regenerate();
    guard.check_solve(s, id)?;
    let profiles = s
        .document
        .solved_sketch(id)
        .map(|x| x.profiles.len())
        .unwrap_or(0);
    let ids = |v: &[EntityId]| v.iter().map(|e| e.0).collect::<Vec<_>>();
    let points: Map<String, Value> = created
        .points
        .iter()
        .map(|(name, p)| (name.to_string(), json!(p.0)))
        .collect();
    Ok(json!({
        "sketch": id.0,
        "entities": ids(&created.curves),
        "construction": ids(&created.construction),
        "points": points,
        "constraints": created.constraints.iter().map(|c| c.0).collect::<Vec<_>>(),
        "profiles": profiles,
        "regeneration": regen,
    }))
}

/// What every creation command (and `sketch.text`) checks around its edit:
/// a shape that would make the sketch absurdly large (more than a kilometre
/// across and a hundred times what it was) is refused before the sketch
/// changes, and a sketch that solved before the shape and no longer does
/// after it is rolled back (nothing left on the redo stack either).
///
/// A sketch that already failed to solve (conflicting or not converged)
/// gives no clean "before" to compare with: there the shape is accepted as
/// long as the sketch fails no worse, that is with the same status and no
/// constraint violated that was not violated before; otherwise it is rolled
/// back too.
pub(super) struct CreationGuard {
    /// The solve before the shape (`None`: never solved).
    before: Option<cad_sketch::SolveResult>,
    extent_before: f64,
    depth: usize,
}

impl CreationGuard {
    /// Takes the state of sketch `id` before a creation.
    pub(super) fn new(s: &Session, id: FeatureId) -> ApiResult<Self> {
        let sk = &s.document.sketch(id)?.sketch;
        Ok(Self {
            before: s.document.solved_sketch(id).map(|x| x.solve.clone()),
            extent_before: super::sketch_modify::extent(sk),
            depth: s.document.undo_depth(),
        })
    }

    /// Refuses `work`, the sketch with the new shape, when it is absurdly
    /// larger than the sketch was.
    pub(super) fn check_extent(&self, work: &Sketch) -> ApiResult<()> {
        let after = super::sketch_modify::extent(work);
        if !after.is_finite()
            || (after > super::sketch_modify::MAX_RESULT_EXTENT
                && after > 100.0 * self.extent_before.max(1.0))
        {
            return Err(ApiError::InvalidParam(format!(
                "the sketch would be {after:.3e} mm across; check the coordinates"
            )));
        }
        Ok(())
    }

    /// After the edit and its regeneration: rolls the document back to
    /// before the creation when the sketch solves worse than it did.
    pub(super) fn check_solve(&self, s: &mut Session, id: FeatureId) -> ApiResult<()> {
        use cad_sketch::SolveStatus;
        let Some(after) = s.document.solved_sketch(id).map(|x| x.solve.clone()) else {
            return Ok(());
        };
        let worse = match &self.before {
            None => after.status != SolveStatus::Ok,
            Some(b) if b.status == SolveStatus::Ok => after.status != SolveStatus::Ok,
            // Already failing: no other failure, no newly violated constraint.
            Some(b) => {
                (after.status != b.status && after.status != SolveStatus::Ok)
                    || after.violated.iter().any(|c| !b.violated.contains(c))
            }
        };
        if !worse {
            return Ok(());
        }
        s.document.rollback_to(self.depth);
        s.regenerate();
        Err(ApiError::Failed(match &self.before {
            Some(b) if b.status != SolveStatus::Ok => format!(
                "the sketch, already {:?}, would solve worse with the new shape ({:?}, {}                  constraints violated instead of {}); nothing was changed",
                b.status,
                after.status,
                after.violated.len(),
                b.violated.len()
            ),
            _ => format!(
                "the sketch does not solve with the new shape ({:?}); nothing was changed",
                after.status
            ),
        }))
    }
}

/// Redefine Sketch Plane (`feature.edit {id, changes: {plane}}` on a
/// sketch), before the edit: a plane the sketch cannot stand on because it
/// is made at or after the sketch in the timeline (a face of a body built
/// later, often from this very sketch, or a later construction plane) is
/// refused without touching the document. Returns, for a sketch whose plane
/// changes, whether the sketch had already failed, for [`check_replane`].
pub(super) fn replane_before(
    s: &Session,
    id: FeatureId,
    changes: &Value,
) -> ApiResult<Option<bool>> {
    let Some(FeatureKind::Sketch(_)) = s.document.feature(id).map(|f| &f.kind) else {
        return Ok(None);
    };
    let Some(v) = changes.get("plane") else {
        return Ok(None);
    };
    let plane = plane_of(s, Some(v))?;
    let source = match plane {
        PlaneRef::Face { body, .. } => Some(body.0.feature),
        PlaneRef::Plane(f) => Some(f),
        PlaneRef::XY | PlaneRef::YZ | PlaneRef::ZX => None,
    };
    let name = |f: FeatureId| {
        s.document
            .feature(f)
            .map_or_else(|| format!("feature {}", f.0), |x| x.name.clone())
    };
    if let Some(src) = source {
        let at = s.document.def().index_of(id);
        match s.document.def().index_of(src) {
            None => {
                return Err(ApiError::InvalidParam(format!(
                    "{} does not exist",
                    name(src)
                )));
            }
            Some(i) if at.is_none_or(|a| i >= a) => {
                return Err(ApiError::InvalidParam(format!(
                    "{} cannot stand on {}: it comes later in the timeline (a sketch's                      plane must be built before the sketch)",
                    name(id),
                    name(src)
                )));
            }
            Some(_) => {}
        }
    }
    Ok(Some(s.document.status(id) == cad_doc::FeatureStatus::Error))
}

/// Redefine Sketch Plane, after the edit and its regeneration: when the
/// sketch failed on the new plane and had not failed before, the edit is
/// rolled back to undo depth `depth` (nothing on the redo stack) and the
/// reason returned.
pub(super) fn check_replane(
    s: &mut Session,
    id: FeatureId,
    was_failing: bool,
    depth: usize,
) -> ApiResult<()> {
    if was_failing || s.document.status(id) != cad_doc::FeatureStatus::Error {
        return Ok(());
    }
    let why = s
        .document
        .result(id)
        .map(|r| r.messages.join("; "))
        .unwrap_or_default();
    let name = s
        .document
        .feature(id)
        .map(|f| f.name.clone())
        .unwrap_or_default();
    s.document.rollback_to(depth);
    s.regenerate();
    Err(ApiError::InvalidParam(format!(
        "{name} cannot stand on that plane ({why}); nothing was changed"
    )))
}

fn sk_err(e: SketchError) -> ApiError {
    ApiError::InvalidParam(match &e {
        SketchError::BadReference(what) => {
            format!("wrong kind of sketch entity: expected {what}")
        }
        SketchError::UnknownEntity(id) => format!("sketch entity {} does not exist", id.0),
        other => other.to_string(),
    })
}

/// The normalised `mode` argument (`"Three-Point"` → `"three_point"`).
fn mode_arg(args: &Value) -> ApiResult<Option<String>> {
    Ok(str_opt(args, "mode")?.map(|m| {
        m.trim()
            .to_ascii_lowercase()
            .replace(['-', ' '], "_")
            .replace("centre", "center")
    }))
}

fn unknown_mode(command: &str, mode: &str, valid: &str) -> ApiError {
    ApiError::InvalidParam(format!("unknown {command} mode '{mode}' (use {valid})"))
}

/// A required point for a mode, with an error that names the mode.
fn point_for(args: &Value, key: &str, mode: &str) -> ApiResult<Vec2> {
    match get(args, key) {
        Some(v) => vec2_of(v, key),
        None => Err(ApiError::InvalidParam(format!(
            "mode '{mode}' needs '{key}'"
        ))),
    }
}

fn positive_for(args: &Value, key: &str, mode: &str) -> ApiResult<f64> {
    match get(args, key) {
        Some(v) => as_f64(v, key),
        None => Err(ApiError::InvalidParam(format!(
            "mode '{mode}' needs '{key}'"
        ))),
    }
}

fn entity_id(v: i64, key: &str) -> ApiResult<EntityId> {
    u32::try_from(v)
        .map(EntityId)
        .map_err(|_| ApiError::InvalidParam(format!("'{key}' must be an entity id")))
}

fn line(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    const MODES: &str = "two_point or midpoint";
    match mode_arg(args)?.as_deref() {
        None | Some("two_point") => {
            let (a, b) = (vec2_req(args, "start")?, vec2_req(args, "end")?);
            if a.distance(b) <= cad_math::Tolerance::default().linear {
                return Err(ApiError::InvalidParam(
                    "the line's start and end must differ".into(),
                ));
            }
            Ok(Created {
                curves: vec![sk.add_line(a, b)],
                ..Default::default()
            })
        }
        Some("midpoint") => {
            let m = "midpoint";
            sk.add_line_midpoint(point_for(args, "midpoint", m)?, point_for(args, "end", m)?)
                .map_err(sk_err)
        }
        Some(other) => Err(unknown_mode("line", other, MODES)),
    }
}

fn rectangle(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    const MODES: &str = "two_point, three_point or center";
    match mode_arg(args)?.as_deref() {
        None | Some("two_point") => {
            let (a, b) = (vec2_req(args, "corner1")?, vec2_req(args, "corner2")?);
            sk.add_rectangle_2pt(a, b).map_err(|_| {
                ApiError::InvalidParam("rectangle corners must differ in x and y".into())
            })
        }
        Some("three_point") => {
            let m = "three_point";
            let (a, b) = (
                point_for(args, "corner1", m)?,
                point_for(args, "corner2", m)?,
            );
            sk.add_rectangle_3pt(a, b, point_for(args, "corner3", m)?)
                .map_err(sk_err)
        }
        Some("center") => {
            let m = "center";
            sk.add_rectangle_center(
                point_for(args, "center", m)?,
                point_for(args, "corner1", m)?,
            )
            .map_err(sk_err)
        }
        Some(other) => Err(unknown_mode("rectangle", other, MODES)),
    }
}

fn circle(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    const MODES: &str = "center_diameter, two_point, three_point, two_tangent or three_tangent";
    match mode_arg(args)?.as_deref() {
        None | Some("center_diameter") | Some("center_radius") => {
            let c = vec2_req(args, "center")?;
            let r = match (f64_opt(args, "radius")?, f64_opt(args, "diameter")?) {
                (Some(r), _) => r,
                (None, Some(d)) => d / 2.0,
                (None, None) => {
                    return Err(ApiError::InvalidParam(
                        "a circle needs 'radius' or 'diameter'".into(),
                    ));
                }
            };
            if r <= 0.0 {
                return Err(ApiError::InvalidParam("radius must be positive".into()));
            }
            sk.add_circle_center(c, r).map_err(sk_err)
        }
        Some("two_point") => {
            let m = "two_point";
            sk.add_circle_2pt(point_for(args, "point1", m)?, point_for(args, "point2", m)?)
                .map_err(sk_err)
        }
        Some("three_point") => {
            let m = "three_point";
            sk.add_circle_3pt(
                point_for(args, "point1", m)?,
                point_for(args, "point2", m)?,
                point_for(args, "point3", m)?,
            )
            .map_err(sk_err)
        }
        Some("two_tangent") => {
            let lines = ids_req(args, "lines")?;
            let [l1, l2] = lines.as_slice() else {
                return Err(ApiError::InvalidParam(
                    "mode 'two_tangent' needs 'lines' with two line ids".into(),
                ));
            };
            let hints = hints_of(args)?;
            sk.add_circle_2tangent(
                EntityId(*l1),
                EntityId(*l2),
                f64_opt(args, "radius")?,
                &hints,
            )
            .map_err(sk_err)
        }
        Some("three_tangent") => {
            let lines = ids_req(args, "lines")?;
            let [l1, l2, l3] = lines.as_slice() else {
                return Err(ApiError::InvalidParam(
                    "mode 'three_tangent' needs 'lines' with three line ids".into(),
                ));
            };
            let hints = hints_of(args)?;
            sk.add_circle_3tangent(EntityId(*l1), EntityId(*l2), EntityId(*l3), &hints)
                .map_err(sk_err)
        }
        Some(other) => Err(unknown_mode("circle", other, MODES)),
    }
}

/// The optional `hints` argument: points that pick among several solutions.
fn hints_of(args: &Value) -> ApiResult<Vec<Vec2>> {
    match get(args, "hints") {
        None => Ok(vec![]),
        Some(_) => points_req(args, "hints"),
    }
}

fn arc(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    const MODES: &str = "three_point, center_point or tangent";
    let mode = match mode_arg(args)? {
        Some(m) => m,
        None if get(args, "mid").is_some() => "three_point".into(),
        None if get(args, "curve").is_some() => "tangent".into(),
        None => "center_point".into(),
    };
    match mode.as_str() {
        "three_point" => {
            let m = "three_point";
            let (a, mid, b) = (
                point_for(args, "start", m)?,
                point_for(args, "mid", m)?,
                point_for(args, "end", m)?,
            );
            sk.add_arc_through(a, mid, b)
                .map_err(|_| ApiError::InvalidParam("arc points are collinear".into()))
        }
        "center_point" => {
            let (a, b) = (vec2_req(args, "start")?, vec2_req(args, "end")?);
            let c = vec2_opt(args, "center")?
                .ok_or_else(|| ApiError::InvalidParam("arc needs 'center' or 'mid'".into()))?;
            sk.add_arc_center_points(c, a, b).map_err(sk_err)
        }
        "tangent" => {
            let m = "tangent";
            let curve = entity_id(int_req(args, "curve")?, "curve")?;
            let end = point_for(args, "end", m)?;
            let (_, last) = sk.endpoints(curve).ok_or_else(|| {
                ApiError::InvalidParam("'curve' must be the id of a line or an arc".into())
            })?;
            // The end point to continue from: explicit, else nearest to
            // 'start', else the curve's own end.
            let from = match int_opt(args, "point")? {
                Some(p) => entity_id(p, "point")?,
                None => match vec2_opt(args, "start")? {
                    Some(near) => sk.nearest_endpoint(curve, near).unwrap_or(last),
                    None => last,
                },
            };
            sk.add_arc_tangent(curve, from, end).map_err(sk_err)
        }
        other => Err(unknown_mode("arc", other, MODES)),
    }
}

fn polygon(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    const MODES: &str = "inscribed, circumscribed or edge";
    let sides = int_req(args, "sides")?;
    let sides_usize = usize::try_from(sides).unwrap_or(0);
    let rotation = f64_opt(args, "rotation")?.unwrap_or(0.0).to_radians();
    match mode_arg(args)?.as_deref() {
        None => {
            let c = vec2_req(args, "center")?;
            let r = f64_req(args, "radius")?;
            if !(3..=360).contains(&sides) || r <= 0.0 {
                return Err(ApiError::InvalidParam(
                    "polygon needs 3..360 sides and a positive radius".into(),
                ));
            }
            sk.add_polygon_free(c, r, sides_usize, rotation)
                .map_err(sk_err)
        }
        Some("inscribed") => {
            let m = "inscribed";
            sk.add_polygon_inscribed(
                point_for(args, "center", m)?,
                positive_for(args, "radius", m)?,
                sides_usize,
                rotation,
            )
            .map_err(sk_err)
        }
        Some("circumscribed") => {
            let m = "circumscribed";
            sk.add_polygon_circumscribed(
                point_for(args, "center", m)?,
                positive_for(args, "radius", m)?,
                sides_usize,
                rotation,
            )
            .map_err(sk_err)
        }
        Some("edge") => {
            let m = "edge";
            sk.add_polygon_edge_side(
                point_for(args, "point1", m)?,
                point_for(args, "point2", m)?,
                sides_usize,
                bool_opt(args, "right", false)?,
            )
            .map_err(sk_err)
        }
        Some(other) => Err(unknown_mode("polygon", other, MODES)),
    }
}

fn slot(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    const MODES: &str =
        "center_to_center, overall, center_point, three_point_arc or center_point_arc";
    let width = f64_req(args, "width")?;
    match mode_arg(args)?.as_deref() {
        None | Some("center_to_center") => {
            let m = "center_to_center";
            sk.add_slot_center_to_center(
                point_for(args, "start", m)?,
                point_for(args, "end", m)?,
                width,
            )
            .map_err(sk_err)
        }
        Some("overall") => {
            let m = "overall";
            sk.add_slot_overall(
                point_for(args, "start", m)?,
                point_for(args, "end", m)?,
                width,
            )
            .map_err(sk_err)
        }
        Some("center_point") => {
            let m = "center_point";
            sk.add_slot_center_point(
                point_for(args, "center", m)?,
                point_for(args, "end", m)?,
                width,
            )
            .map_err(sk_err)
        }
        Some("three_point_arc") => {
            let m = "three_point_arc";
            sk.add_slot_arc_3pt(
                point_for(args, "start", m)?,
                point_for(args, "mid", m)?,
                point_for(args, "end", m)?,
                width,
            )
            .map_err(sk_err)
        }
        Some("center_point_arc") => {
            let m = "center_point_arc";
            sk.add_slot_arc_center(
                point_for(args, "center", m)?,
                point_for(args, "start", m)?,
                point_for(args, "end", m)?,
                width,
            )
            .map_err(sk_err)
        }
        Some(other) => Err(unknown_mode("slot", other, MODES)),
    }
}

fn ellipse(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    let center = vec2_req(args, "center")?;
    let major = vec2_req(args, "major")?;
    let axis_lines = bool_opt(args, "axis_lines", false)?;
    let mut made = match (vec2_opt(args, "through")?, f64_opt(args, "minor")?) {
        (Some(through), None) => sk
            .add_ellipse_through(center, major, through)
            .map_err(sk_err)?,
        (None, Some(minor)) => sk.add_ellipse(center, major, minor).map_err(sk_err)?,
        (Some(_), Some(_)) => {
            return Err(ApiError::InvalidParam(
                "give either 'through' or 'minor', not both".into(),
            ));
        }
        (None, None) => {
            return Err(ApiError::InvalidParam(
                "an ellipse needs 'through' (a point on it) or 'minor' (the minor radius)".into(),
            ));
        }
    };
    if axis_lines {
        // (The command works on a copy of the sketch, so a failure here
        // leaves nothing behind.)
        let axes = sk.add_ellipse_axes(made.curves[0]).map_err(sk_err)?;
        made.construction.extend(axes.construction);
        made.points.extend(axes.points);
        made.constraints.extend(axes.constraints);
    }
    Ok(made)
}

fn conic(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    let start = vec2_req(args, "start")?;
    let end = vec2_req(args, "end")?;
    let apex = vec2_req(args, "apex")?;
    let rho = f64_opt(args, "rho")?.unwrap_or(0.5);
    let guides = bool_opt(args, "guides", true)?;
    sk.add_conic_checked(start, end, apex, rho, guides)
        .map_err(sk_err)
}

fn spline(sk: &mut Sketch, args: &Value) -> ApiResult<Created> {
    let pts = points_req(args, "points")?;
    if pts.len() < 2 {
        return Err(ApiError::InvalidParam(
            "spline needs at least two points".into(),
        ));
    }
    let closed = bool_opt(args, "closed", false)?;
    let degree = match int_opt(args, "degree")? {
        None => 3,
        Some(d) => usize::try_from(d)
            .map_err(|_| ApiError::InvalidParam("'degree' must be between 1 and 5".into()))?,
    };
    match mode_arg(args)?.as_deref() {
        None | Some("fit_point") | Some("fit") => {
            sk.add_spline_fit(&pts, closed, degree).map_err(sk_err)
        }
        Some("control_point") | Some("control") => {
            sk.add_spline_control(&pts, closed, degree).map_err(sk_err)
        }
        Some(other) => Err(unknown_mode("spline", other, "fit_point or control_point")),
    }
}
