//! FORM: freeform bodies from control cages (`cad_subd::form`), each Form
//! feature holding its cages. The primitives and the CREATE tools add a
//! cage to the form being edited (`form`, default the last Form feature, a
//! new one when there is none or `new` is set); the MODIFY, SYMMETRY and
//! UTILITIES tools change a cage (`body`, default the last) at `vertices`,
//! `edges` ([a, b] pairs) and `faces` (indices), as `form.info` lists them.

use super::*;
use cad_doc::{FormFeature, FormSymmetry};
use cad_math::{Frame, Point3, Transform, Vec3};
use cad_subd::Cage;
use cad_subd::form as sf;
use rayon::prelude::*;

/// Most faces along one side of a primitive.
pub const MAX_FACES_PER_SIDE: usize = 500;

/// Most faces of one form body (its B-rep has a face per cage face).
pub const MAX_FORM_FACES: usize = 100_000;

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "form.box" | "form.plane" | "form.cylinder" | "form.sphere" | "form.torus"
        | "form.quadball" | "form.pipe" | "form.face" | "form.extrude" | "form.revolve"
        | "form.sweep" | "form.loft" => create(s, name, args),
        "form.info" => info(s, args),
        "form.convert" => convert(s, args),
        "form.display_mode" => {
            let mode = display_mode_arg(args)?;
            Ok(json!({
                "ok": true,
                "mode": mode,
                "note": "a display setting of the desktop application (it cycles Control Frame, \
                         Smooth, Box when no mode is given)"
            }))
        }
        "form.performance" => {
            let on = match get(args, "on") {
                Some(_) => Some(bool_opt(args, "on", true)?),
                None => None,
            };
            Ok(json!({
                "ok": true,
                "on": on,
                "note": "a display setting of the desktop application (it toggles when 'on' \
                         is not given)"
            }))
        }
        _ => edit(s, name, args, false),
    }
}

/// `form.edit` for an interactive drag of a big form: the cage is changed
/// as the command would change it, but nothing is regenerated (the form's
/// body is out of date until [`Session::regenerate`]). One undo step, as
/// the command; not a registered command, so agents always get the
/// regenerated model.
pub fn preview_edit(s: &mut Session, args: &Value) -> ApiResult<()> {
    edit(s, "form.edit", args, true).map(|_| ())
}

/// `form.display_mode`'s `mode`: `box`, `frame` or `smooth` (`None`: cycle).
pub fn display_mode_arg(args: &Value) -> ApiResult<Option<&'static str>> {
    match str_opt(args, "mode")?.map(|m| m.trim().to_ascii_lowercase()) {
        None => Ok(None),
        Some(m) => match m.as_str() {
            "box" => Ok(Some("box")),
            "frame" | "control_frame" | "control frame" => Ok(Some("frame")),
            "smooth" => Ok(Some("smooth")),
            other => Err(ApiError::InvalidParam(format!(
                "'mode' is box, frame or smooth, not '{other}'"
            ))),
        },
    }
}

// ----- the form and its cages -----

fn is_form(s: &Session, f: FeatureId) -> bool {
    matches!(
        s.document.feature(f).map(|f| &f.kind),
        Some(FeatureKind::Form(_))
    )
}

/// The Form feature: `form`, else the selected or last one.
fn form_req(s: &Session, args: &Value) -> ApiResult<FeatureId> {
    if let Some(f) = feature_opt(args, "form")? {
        return if is_form(s, f) {
            Ok(f)
        } else {
            Err(ApiError::InvalidParam(format!(
                "feature {} is not a form",
                f.0
            )))
        };
    }
    s.selection
        .features
        .iter()
        .copied()
        .find(|f| is_form(s, *f))
        .or_else(|| {
            s.document
                .features()
                .iter()
                .rev()
                .find(|f| matches!(f.kind, FeatureKind::Form(_)))
                .map(|f| f.id)
        })
        .ok_or_else(|| ApiError::State("there is no form: create one with form.box".into()))
}

/// The form a new shape goes into: `None` for a new Form feature (`new`,
/// no form yet, or the default form behind the freeze bar); a given
/// `form` must be one and must not be frozen.
fn target_form(s: &Session, args: &Value) -> ApiResult<Option<FeatureId>> {
    if bool_opt(args, "new", false)? {
        return Ok(None);
    }
    if get(args, "form").is_some() {
        let id = form_req(s, args)?;
        not_frozen(s, id)?;
        return Ok(Some(id));
    }
    // The default (the selected or last form) cannot take a shape while
    // it is frozen: the shape starts a Form feature of its own.
    Ok(form_req(s, args)
        .ok()
        .filter(|id| !s.document.is_frozen(*id)))
}

fn form_of(s: &Session, id: FeatureId) -> FormFeature {
    match s.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Form(fm)) => fm.clone(),
        _ => FormFeature::default(),
    }
}

/// The cage index: `body`, else the last.
fn body_index(fm: &FormFeature, args: &Value) -> ApiResult<usize> {
    if fm.cages.is_empty() {
        return Err(ApiError::State("the form is empty".into()));
    }
    match f64_opt(args, "body")? {
        Some(b) if b >= 0.0 && (b as usize) < fm.cages.len() => Ok(b as usize),
        Some(b) => Err(ApiError::InvalidParam(format!(
            "the form has {} bodies (0 to {}), not {b}",
            fm.cages.len(),
            fm.cages.len() - 1
        ))),
        None => Ok(fm.cages.len() - 1),
    }
}

/// Refuses a form body of more than [`MAX_FORM_FACES`] faces.
fn faces_ok(n: usize) -> ApiResult<()> {
    if n > MAX_FORM_FACES {
        return Err(ApiError::InvalidParam(format!(
            "that would make a form body of {n} faces; the most is {MAX_FORM_FACES}"
        )));
    }
    Ok(())
}

/// Refuses a cage over [`MAX_FORM_FACES`] faces.
fn size_ok(c: &Cage) -> ApiResult<()> {
    faces_ok(c.quads.len())
}

/// Stores the form and regenerates; a form that fails to regenerate is
/// put back as it was (the error says why) and leaves no undo step.
fn store(s: &mut Session, id: FeatureId, fm: FormFeature) -> ApiResult<Value> {
    let depth = s.document.undo_depth();
    s.document
        .edit_feature(id, |f| f.kind = FeatureKind::Form(fm))
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    match finish_feature(s, id) {
        Ok(v) => Ok(v),
        Err(_) => {
            let why = s
                .document
                .result(id)
                .and_then(|r| r.messages.first().cloned())
                .unwrap_or_else(|| "it did not regenerate".into());
            s.document.rollback_to(depth);
            s.regenerate();
            Err(ApiError::Failed(format!(
                "the form would not regenerate ({why}); it is left as it was"
            )))
        }
    }
}

/// A vertex or face number: a non-negative whole number (`3`, `3.0` or
/// `"3"`).
fn number_of(v: &Value) -> Option<u32> {
    v.as_u64()
        .or_else(|| {
            v.as_f64()
                .filter(|f| *f >= 0.0 && f.fract() == 0.0 && *f <= u32::MAX as f64)
                .map(|f| f as u64)
        })
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .filter(|n| *n <= u32::MAX as u64)
        .map(|n| n as u32)
}

/// Vertex or face numbers (whole numbers, as JSON integers, whole floats
/// or strings).
fn ids(args: &Value, key: &str) -> ApiResult<Vec<u32>> {
    match get(args, key) {
        None => Ok(vec![]),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| {
                number_of(v).ok_or_else(|| {
                    ApiError::InvalidParam(format!("'{key}' holds vertex or face numbers, not {v}"))
                })
            })
            .collect(),
        Some(_) => Err(ApiError::InvalidParam(format!(
            "'{key}' must be an array of ids"
        ))),
    }
}

fn edge_list(args: &Value) -> ApiResult<Vec<[u32; 2]>> {
    let bad = || ApiError::InvalidParam("'edges' is a list of [a, b] vertex pairs".into());
    match get(args, "edges") {
        None => Ok(vec![]),
        Some(Value::Array(a)) => a
            .iter()
            .map(|e| match e {
                Value::Array(p) if p.len() == 2 => match (number_of(&p[0]), number_of(&p[1])) {
                    (Some(a), Some(b)) => Ok([a, b]),
                    _ => Err(bad()),
                },
                _ => Err(bad()),
            })
            .collect(),
        Some(_) => Err(bad()),
    }
}

/// A whole number `key` between `min` and `max` (`d` when not given).
fn count_arg(args: &Value, key: &str, d: usize, min: usize, max: usize) -> ApiResult<usize> {
    let Some(v) = f64_opt(args, key)? else {
        return Ok(d);
    };
    let n = v.round();
    if n < min as f64 || n > max as f64 {
        return Err(ApiError::InvalidParam(format!(
            "'{key}' is {min} to {max}, not {v}"
        )));
    }
    Ok(n as usize)
}

fn vec3_arg(args: &Value, key: &str) -> ApiResult<Option<Vec3>> {
    match get(args, key) {
        None => Ok(None),
        Some(Value::Array(a)) if a.len() == 3 => {
            let v = a
                .iter()
                .map(|x| as_f64(x, key))
                .collect::<ApiResult<Vec<f64>>>()
                .map_err(|_| ApiError::InvalidParam(format!("'{key}' is [x, y, z]")))?;
            Ok(Some(Vec3::new(v[0], v[1], v[2])))
        }
        Some(_) => Err(ApiError::InvalidParam(format!("'{key}' is [x, y, z]"))),
    }
}

/// A direction: non-zero.
fn dir_arg(args: &Value, key: &str, d: Vec3) -> ApiResult<Vec3> {
    let v = vec3_arg(args, key)?.unwrap_or(d);
    v.try_normalize()
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must not be the zero vector")))
}

/// A count of faces (1 to [`MAX_FACES_PER_SIDE`]).
fn faces_count(args: &Value, key: &str, d: usize) -> ApiResult<usize> {
    let Some(v) = f64_opt(args, key)? else {
        return Ok(d);
    };
    let n = v.round().max(1.0) as usize;
    if n > MAX_FACES_PER_SIDE {
        return Err(ApiError::InvalidParam(format!(
            "'{key}' is at most {MAX_FACES_PER_SIDE} faces, not {n}"
        )));
    }
    Ok(n)
}

/// An expression's value with the parameters as they are now.
fn eval_now(s: &Session, e: &str) -> ApiResult<cad_doc::Value> {
    cad_doc::eval_expr(e, &cad_doc::expr::map_env(s.document.parameter_values()))
        .map_err(|err| ApiError::InvalidParam(format!("'{e}': {err}")))
}

/// A length expression (mm; units allowed, not an angle).
fn length_of(s: &Session, args: &Value, key: &str, d: f64) -> ApiResult<f64> {
    let Some(e) = expr_opt(args, key)? else {
        return Ok(d);
    };
    let v = eval_now(s, &e)?;
    if v.unit == cad_doc::Unit::Angle {
        return Err(ApiError::InvalidParam(format!(
            "'{key}' ({e}) is an angle, not a length"
        )));
    }
    if !v.value.is_finite() {
        return Err(ApiError::InvalidParam(format!(
            "'{key}' ({e}) is not finite"
        )));
    }
    Ok(v.value)
}

/// A positive length expression.
fn positive(s: &Session, args: &Value, key: &str, d: f64) -> ApiResult<f64> {
    let v = length_of(s, args, key, d)?;
    if v <= s.document.def().tol.linear {
        return Err(ApiError::InvalidParam(format!(
            "'{key}' must be a positive length, not {v}"
        )));
    }
    Ok(v)
}

/// A non-zero length expression (either sign).
fn nonzero(s: &Session, args: &Value, key: &str, d: f64) -> ApiResult<f64> {
    let v = length_of(s, args, key, d)?;
    if v.abs() <= s.document.def().tol.linear {
        return Err(ApiError::InvalidParam(format!("'{key}' must not be zero")));
    }
    Ok(v)
}

/// A frame from `plane` (XY / XZ / YZ / face / construction plane), else XY,
/// moved to `center` when given.
fn frame_arg(s: &Session, args: &Value) -> ApiResult<Frame> {
    let mut f = match get(args, "plane") {
        Some(p) => {
            let pr = plane_of(s, Some(p))?;
            s.document
                .plane_frame(&pr)
                .ok_or_else(|| ApiError::InvalidParam("the plane is not available".into()))?
        }
        None => Frame::from_normal(Point3::ZERO, Vec3::Z),
    };
    if let Some(c) = vec3_arg(args, "center")? {
        f.origin = c;
    }
    Ok(f)
}

/// Mirror symmetry at creation (`symmetry`: none, length / x, width / y,
/// height / z of the shape's frame), about the plane through the middle
/// of the cage.
fn creation_symmetry(args: &Value, f: &Frame, c: &Cage) -> ApiResult<Option<FormSymmetry>> {
    let axis = match str_opt(args, "symmetry")?.map(|m| m.trim().to_ascii_lowercase()) {
        None => return Ok(None),
        Some(m) => match m.as_str() {
            "" | "none" => return Ok(None),
            "length" | "x" => f.x,
            "width" | "y" => f.y,
            "height" | "z" => f.z,
            other => {
                return Err(ApiError::InvalidParam(format!(
                    "'symmetry' is none, length, width or height, not '{other}'"
                )));
            }
        },
    };
    let bb = cad_math::Aabb3::from_points(c.positions.iter().copied());
    let mid = (bb.min + bb.max) * 0.5;
    // The plane through the middle along the axis, through the frame's
    // origin across it.
    let origin = f.origin + axis * (mid - f.origin).dot(axis);
    Ok(Some(FormSymmetry::Mirror {
        origin: origin.to_array(),
        normal: axis.to_array(),
    }))
}

// ----- CREATE -----

/// Evenly spaced points along a chain of sketch curves; whether it closes.
fn sample(s: &Session, sel: &cad_doc::CurveSelection, n: usize) -> ApiResult<(Vec<Point3>, bool)> {
    let solved = s
        .document
        .solved_sketch(sel.sketch)
        .ok_or_else(|| ApiError::InvalidParam(format!("no sketch {}", sel.sketch.0)))?;
    let segs = cad_model::surface::sketch_segments(&solved.sketch, &sel.curves);
    if segs.is_empty() {
        return Err(ApiError::InvalidParam("the sketch has no curves".into()));
    }
    let chains = cad_model::chain_segments(segs, &s.document.def().tol)
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    let chain = chains
        .into_iter()
        .max_by_key(|c| c.len())
        .ok_or_else(|| ApiError::InvalidParam("no chain of curves".into()))?;
    let st = cad_model::path_stations(&chain, &solved.frame, n + 1, None)
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    let mut pts: Vec<Point3> = st.into_iter().map(|(p, _)| p).collect();
    let closed = pts.len() > 2 && pts[0].distance(*pts.last().expect("points")) < 1e-6;
    if closed {
        pts.pop();
    }
    Ok((pts, closed))
}

fn create(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let f = frame_arg(s, args)?;
    let target = target_form(s, args)?;
    let mut symmetry = None;
    let cage: Cage = match name {
        "form.box" => {
            let size = match vec3_arg(args, "size")? {
                Some(v) if v.min_element() > s.document.def().tol.linear => v,
                Some(v) => {
                    return Err(ApiError::InvalidParam(format!(
                        "'size' must be positive along x, y and z, not {v}"
                    )));
                }
                None => Vec3::splat(20.0),
            };
            let n = [
                faces_count(args, "faces_x", 2)?,
                faces_count(args, "faces_y", 2)?,
                faces_count(args, "faces_z", 2)?,
            ];
            // Counted before the cage is built (500 a side is 1.5 million).
            faces_ok(2 * (n[0] * n[1] + n[1] * n[2] + n[2] * n[0]))?;
            let mut c = sf::box_cage(Point3::ZERO, size, n);
            let t = Transform::from_frame(&f);
            let all: Vec<u32> = (0..c.positions.len() as u32).collect();
            sf::transform_vertices(&mut c, &all, &t);
            symmetry = creation_symmetry(args, &f, &c)?;
            c
        }
        "form.plane" => {
            let n = [
                faces_count(args, "faces_x", 2)?,
                faces_count(args, "faces_y", 2)?,
            ];
            faces_ok(n[0] * n[1])?;
            let c = sf::plane_cage(
                &f,
                [
                    positive(s, args, "length", 20.0)?,
                    positive(s, args, "width", 20.0)?,
                ],
                n,
            );
            symmetry = creation_symmetry(args, &f, &c)?;
            c
        }
        "form.cylinder" => {
            let n = [
                faces_count(args, "faces_around", 8)?,
                faces_count(args, "faces_height", 2)?,
            ];
            let capped = bool_opt(args, "capped", false)?;
            // As the cage rounds them: an even count of four or more around.
            let around = n[0].max(4) & !1;
            faces_ok(around * n[1] + if capped { around } else { 0 })?;
            let c = sf::cylinder_cage(
                &f,
                positive(s, args, "diameter", 20.0)? / 2.0,
                positive(s, args, "height", 20.0)?,
                n,
                capped,
            );
            symmetry = creation_symmetry(args, &f, &c)?;
            c
        }
        "form.sphere" => {
            let n = [
                faces_count(args, "faces_around", 8)?,
                faces_count(args, "faces_height", 4)?,
            ];
            faces_ok((n[0].max(4) & !1) * (n[1].max(2) - 1))?;
            let c = sf::sphere_cage(&f, positive(s, args, "diameter", 20.0)? / 2.0, n)
                .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
            symmetry = creation_symmetry(args, &f, &c)?;
            c
        }
        "form.torus" => {
            let major = positive(s, args, "major_diameter", 40.0)?;
            let minor = positive(s, args, "minor_diameter", 10.0)?;
            if minor >= major {
                return Err(ApiError::InvalidParam(format!(
                    "the tube ({minor}) must be thinner than the ring ({major})"
                )));
            }
            let n = [
                faces_count(args, "faces_around", 8)?,
                faces_count(args, "faces_tube", 6)?,
            ];
            faces_ok(n[0].max(3) * n[1].max(3))?;
            let c = sf::torus_cage(&f, major / 2.0, minor / 2.0, n);
            symmetry = creation_symmetry(args, &f, &c)?;
            c
        }
        "form.quadball" => {
            let n = faces_count(args, "faces", 2)?;
            faces_ok(6 * n * n)?;
            let c = sf::quadball_cage(f.origin, positive(s, args, "diameter", 20.0)? / 2.0, n)
                .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
            symmetry = creation_symmetry(args, &f, &c)?;
            c
        }
        "form.face" => {
            let pts: Vec<Point3> = match get(args, "points") {
                Some(Value::Array(a)) => a
                    .iter()
                    .map(|p| {
                        vec3_arg(&json!({ "p": p }), "p")?
                            .ok_or_else(|| ApiError::InvalidParam("a point is [x, y, z]".into()))
                    })
                    .collect::<ApiResult<_>>()?,
                _ => {
                    return Err(ApiError::InvalidParam(
                        "'points': the four corners of the face".into(),
                    ));
                }
            };
            let [a, b, c, d] = pts.as_slice() else {
                return Err(ApiError::InvalidParam("a face has four corners".into()));
            };
            let quad = [*a, *b, *c, *d];
            let tol = s.document.def().tol.linear;
            for i in 0..4 {
                if quad[i].distance(quad[(i + 1) % 4]) <= tol {
                    return Err(ApiError::InvalidParam(
                        "the four corners must be apart".into(),
                    ));
                }
            }
            // Onto the edited form's last body when a corner meets it; a
            // face apart from it is a body of its own.
            if let Some(id) = target {
                let mut fm = form_of(s, id);
                let meets = |c: &cad_doc::FormCage| {
                    quad.iter().any(|p| {
                        c.positions
                            .iter()
                            .any(|q| Point3::from_array(*q).distance(*p) < 1e-6)
                    })
                };
                if let Some(last) = fm.cages.last().filter(|c| meets(c)).cloned() {
                    let mut cage = cad_doc::form::to_cage(&last);
                    sf::add_face(&mut cage, quad, 1e-6)
                        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
                    let n = fm.cages.len() - 1;
                    fm.cages[n] = cad_doc::form::from_cage(&cage, Some(&last));
                    return store(s, id, fm);
                }
            }
            sf::weld_quads(&[quad])
        }
        "form.extrude" | "form.revolve" | "form.pipe" => {
            let sel = surface::curves_arg(s, args)?;
            let n = faces_count(args, "faces", 8)?;
            let (pts, closed) = sample(s, &sel, n)?;
            match name {
                "form.extrude" => {
                    let d = nonzero(s, args, "distance", 10.0)?;
                    let solved = s.document.solved_sketch(sel.sketch).expect("sampled");
                    let dir = solved.frame.z * d;
                    let m = faces_count(args, "faces_height", 2)?;
                    let rows: Vec<Vec<Point3>> = (0..=m)
                        .map(|i| {
                            pts.iter()
                                .map(|p| *p + dir * (i as f64 / m as f64))
                                .collect()
                        })
                        .collect();
                    sf::grid(&rows, closed, false)
                }
                "form.revolve" => {
                    let solved = s.document.solved_sketch(sel.sketch).expect("sampled");
                    let (o, d) = match (vec3_arg(args, "axis_origin")?, vec3_arg(args, "axis")?) {
                        (Some(o), Some(_)) => (o, dir_arg(args, "axis", Vec3::Z)?),
                        _ => (solved.frame.origin, solved.frame.y),
                    };
                    let angle = match expr_opt(args, "angle")? {
                        Some(e) => {
                            let v = eval_now(s, &e)?;
                            if v.unit == cad_doc::Unit::Angle {
                                v.value
                            } else if v.unit == cad_doc::Unit::Length {
                                return Err(ApiError::InvalidParam(format!(
                                    "'angle' ({e}) is a length, not an angle"
                                )));
                            } else {
                                v.value.to_radians()
                            }
                        }
                        None => std::f64::consts::TAU,
                    };
                    if angle.abs() < 1e-9 || !angle.is_finite() {
                        return Err(ApiError::InvalidParam("'angle' must not be zero".into()));
                    }
                    if angle.abs() > std::f64::consts::TAU + 1e-9 {
                        return Err(ApiError::InvalidParam(format!(
                            "'angle' is at most 360 deg either way, not {} deg",
                            angle.to_degrees()
                        )));
                    }
                    let angle = angle.clamp(-std::f64::consts::TAU, std::f64::consts::TAU);
                    let m = faces_count(args, "faces_around", 8)?;
                    let tol = s.document.def().tol.linear.max(1e-6);
                    sf::revolve_cage(&pts, closed, o, d.normalize(), angle, m, tol)
                        .map_err(|e| ApiError::InvalidParam(e.to_string()))?
                }
                _ => {
                    // Pipe: a ring of `faces_around` about each station,
                    // square to the path and carried along it without
                    // twisting.
                    let r = positive(s, args, "diameter", 5.0)? / 2.0;
                    let k = faces_count(args, "faces_around", 8)?;
                    sf::pipe_cage(&pts, closed, r, k)
                }
            }
        }
        "form.sweep" | "form.loft" => {
            let n = faces_count(args, "faces", 8)?;
            if name == "form.loft" {
                let secs: Vec<FeatureId> = match get(args, "sections") {
                    Some(Value::Array(a)) => a
                        .iter()
                        .map(|v| feature_id_of(v, "sections"))
                        .collect::<ApiResult<_>>()?,
                    _ => {
                        return Err(ApiError::InvalidParam(
                            "'sections': two or more sketches in order".into(),
                        ));
                    }
                };
                if secs.len() < 2 {
                    return Err(ApiError::InvalidParam("a loft needs two sections".into()));
                }
                let mut rows = Vec::new();
                let mut closed = false;
                for sk in secs {
                    let (p, c) = sample(s, &cad_doc::CurveSelection::all(sk), n)?;
                    closed = c;
                    rows.push(p);
                }
                if rows.iter().any(|r| r.len() != rows[0].len()) {
                    return Err(ApiError::InvalidParam(
                        "the sections must all be open or all closed".into(),
                    ));
                }
                sf::grid(&rows, closed, false)
            } else {
                let m = faces_count(args, "faces_along", 4)?;
                let profile = surface::curves_arg(s, args)?;
                let path = match get(args, "path") {
                    Some(v) => cad_doc::CurveSelection::all(feature_id_of(v, "path")?),
                    None => {
                        return Err(ApiError::InvalidParam(
                            "'path': the sketch of the path".into(),
                        ));
                    }
                };
                if path.sketch == profile.sketch {
                    return Err(ApiError::InvalidParam(
                        "the path must be a sketch of its own".into(),
                    ));
                }
                let (prof, closed) = sample(s, &profile, n)?;
                let (along, path_closed) = sample(s, &path, m)?;
                // The profile carried along the path, turning with it.
                sf::sweep_cage(&prof, closed, &along, path_closed)
            }
        }
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    sf::check(&cage).map_err(|e| ApiError::Failed(e.to_string()))?;
    size_ok(&cage)?;
    let mut fc = cad_doc::form::from_cage(&cage, None);
    fc.symmetry = symmetry;
    // Into the form being edited, else a new one.
    match target {
        Some(id) => {
            let mut fm = form_of(s, id);
            fm.cages.push(fc);
            store(s, id, fm)
        }
        None => {
            let id = s
                .document
                .add_feature(None, FeatureKind::Form(FormFeature { cages: vec![fc] }));
            finish_feature(s, id)
        }
    }
}

/// `form.info`: the cages of a form.
fn info(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = form_req(s, args)?;
    let fm = form_of(s, id);
    let bodies: Vec<Value> = fm
        .cages
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let cage = cad_doc::form::to_cage(c);
            json!({
                "body": i,
                "vertices": c.positions,
                "faces": c.quads,
                "creases": c.creases,
                "corners": c.corners,
                "frozen": c.frozen,
                "symmetry": c.symmetry,
                "open_edges": sf::boundary_edges(&cage),
                "closed": !sf::is_open(&cage),
                "counts": {
                    "vertices": c.positions.len(),
                    "faces": c.quads.len(),
                },
            })
        })
        .collect();
    Ok(json!({"form": id.0, "bodies": bodies}))
}

/// `form.convert`: a mesh body into a form (quad remeshing), or `body` of
/// the form as a plain body (a Base Feature).
fn convert(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mesh = bodies_opt(args, "mesh")?;
    if let Some(m) = mesh.first() {
        let b = s
            .document
            .body(*m)
            .cloned()
            .ok_or_else(|| ApiError::InvalidParam("no such body".into()))?;
        let Some(mesh) = b.mesh.as_ref() else {
            return Err(ApiError::InvalidParam("'mesh' must be a mesh body".into()));
        };
        let pts: Vec<Point3> = mesh
            .positions
            .iter()
            .map(|p| Point3::new(p[0] as f64, p[1] as f64, p[2] as f64))
            .collect();
        let cage = cad_subd::quads::cage_from_triangles(&pts, &mesh.triangles)
            .map_err(|e| ApiError::Failed(e.to_string()))?;
        size_ok(&cage)?;
        let fc = cad_doc::form::from_cage(&cage, None);
        let id = s
            .document
            .add_feature(None, FeatureKind::Form(FormFeature { cages: vec![fc] }));
        return finish_feature(s, id);
    }
    let id = form_req(s, args)?;
    let r = s.document.result(id).cloned();
    let bodies: Vec<String> = r
        .map(|r| {
            r.created
                .iter()
                .map(|(b, _)| body_id_to_string(*b))
                .collect()
        })
        .unwrap_or_default();
    if bodies.is_empty() {
        return Err(ApiError::State(
            "the form has no bodies to convert (is it suppressed or failing?)".into(),
        ));
    }
    execute(s, "model.base_feature", &json!({"bodies": bodies}))
}

// ----- MODIFY, SYMMETRY, UTILITIES -----

/// The symmetric counterparts of a move: each partner of a moved vertex
/// gets the move mirrored or turned; vertices on a mirror plane stay on it.
fn symmetric_moves(
    cage: &Cage,
    sym: &FormSymmetry,
    moved: &[u32],
    t: &Transform,
) -> Vec<(u32, Point3)> {
    let size = cage
        .positions
        .iter()
        .fold(0.0f64, |m, p| m.max(p.length()))
        .max(1.0);
    let tol = 1e-6 * size;
    let moved_set: std::collections::HashSet<u32> = moved.iter().copied().collect();
    let mut out = Vec::new();
    match sym {
        FormSymmetry::Mirror { origin, normal } => {
            let plane = Frame::from_normal(Point3::from_array(*origin), Vec3::from_array(*normal));
            let m = Transform::mirror(&plane.plane());
            let mut partner: std::collections::HashMap<u32, Vec<u32>> =
                std::collections::HashMap::new();
            for [a, b] in sf::mirror_pairs(cage, &plane, tol) {
                partner.entry(a).or_default().push(b);
                if a != b {
                    partner.entry(b).or_default().push(a);
                }
            }
            for v in moved {
                let new = t.point(cage.positions[*v as usize]);
                for other in partner.get(v).into_iter().flatten() {
                    if other == v {
                        // On the plane: stays on it.
                        let p = new - plane.z * (new - plane.origin).dot(plane.z);
                        out.push((*v, p));
                    } else if !moved_set.contains(other) {
                        out.push((*other, m.point(new)));
                    }
                }
            }
        }
        FormSymmetry::Circular {
            origin,
            axis,
            count,
        } => {
            let (o, d) = (
                Point3::from_array(*origin),
                Vec3::from_array(*axis).normalize_or_zero(),
            );
            let lookup = sf::VertexLookup::new(&cage.positions, tol);
            for v in moved {
                let new = t.point(cage.positions[*v as usize]);
                for k in 1..*count {
                    let r = Transform::rotation_about(
                        o,
                        d,
                        std::f64::consts::TAU * k as f64 / *count as f64,
                    );
                    let q = r.point(cage.positions[*v as usize]);
                    if let Some(j) = lookup.find(q)
                        && !moved_set.contains(&j)
                    {
                        out.push((j, r.point(new)));
                    }
                }
            }
        }
    }
    out
}

/// The parameter `mode` among `allowed` (the first is the default).
fn mode_arg(args: &Value, key: &str, allowed: &[&'static str]) -> ApiResult<&'static str> {
    match str_opt(args, key)?.map(|m| m.trim().to_ascii_lowercase()) {
        None => Ok(allowed[0]),
        Some(m) => allowed.iter().copied().find(|a| *a == m).ok_or_else(|| {
            ApiError::InvalidParam(format!("'{key}' is {}, not '{m}'", allowed.join(" or ")))
        }),
    }
}

/// The closest point on the triangles of a body (tessellated finely).
fn target_triangles(s: &Session, args: &Value) -> ApiResult<Vec<[Point3; 3]>> {
    let target = bodies_opt(args, "target")?;
    let Some(tb) = target.first().and_then(|b| s.document.body(*b)).cloned() else {
        return Err(ApiError::InvalidParam(
            "'target': the body to pull onto".into(),
        ));
    };
    let mesh = cad_brep::tessellate(&tb, &cad_geom::TessTol::fine());
    let tris: Vec<[Point3; 3]> = mesh
        .faces
        .iter()
        .flat_map(|f| {
            f.indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(move |t| [0, 1, 2].map(|k| f.positions[t[k] as usize]))
        })
        .collect();
    if tris.is_empty() {
        return Err(ApiError::InvalidParam(
            "the target body has no faces".into(),
        ));
    }
    Ok(tris)
}

fn closest_on(tris: &[[Point3; 3]], p: Point3) -> Option<Point3> {
    tris.iter()
        .map(|t| closest_on_triangle(p, t))
        .min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)))
}

fn edit(s: &mut Session, name: &str, args: &Value, preview: bool) -> ApiResult<Value> {
    let id = form_req(s, args)?;
    not_frozen(s, id)?;
    let mut fm = form_of(s, id);
    let bi = body_index(&fm, args)?;
    let old = fm.cages[bi].clone();
    let mut cage = cad_doc::form::to_cage(&old);
    let verts = ids(args, "vertices")?;
    let edges = edge_list(args)?;
    // Bridge's `faces` is how many faces go across, not face numbers.
    let faces = if name == "form.bridge" {
        vec![]
    } else {
        ids(args, "faces")?
    };
    sf::check_refs(&cage, &verts, &edges, &faces)
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    let frozen: std::collections::HashSet<u32> = old.frozen.iter().copied().collect();
    let selected = sf::vertices_of(&cage, &verts, &edges, &faces);
    let movable: Vec<u32> = selected
        .iter()
        .copied()
        .filter(|v| !frozen.contains(v))
        .collect();
    let fail = |e: cad_subd::SubdError| ApiError::InvalidParam(e.to_string());
    let need = |what: &str, ok: bool| -> ApiResult<()> {
        if ok {
            Ok(())
        } else {
            Err(ApiError::InvalidParam(format!("select {what}")))
        }
    };
    let mut note: Option<String> = None;
    let mut symmetry = old.symmetry.clone();
    let mut frozen_out: Option<Vec<u32>> = None;
    match name {
        "form.edit" => {
            need("vertices, edges or faces to edit", !selected.is_empty())?;
            if let Some(d) = f64_opt(args, "extrude")? {
                if d.abs() <= s.document.def().tol.linear {
                    return Err(ApiError::InvalidParam("'extrude' must not be zero".into()));
                }
                if !faces.is_empty() {
                    sf::extrude_faces(&mut cage, &faces, d).map_err(fail)?;
                } else {
                    need("faces or open edges to extrude", !edges.is_empty())?;
                    let off = vec3_arg(args, "translate")?.unwrap_or(Vec3::Z * d);
                    sf::extrude_edges(&mut cage, &edges, off).map_err(fail)?;
                }
            } else {
                let center = movable
                    .iter()
                    .fold(Vec3::ZERO, |a, v| a + cage.positions[*v as usize])
                    / movable.len().max(1) as f64;
                let mut t = Transform::IDENTITY;
                if let Some(sc) = f64_opt(args, "scale")? {
                    if sc <= 0.0 {
                        return Err(ApiError::InvalidParam("'scale' must be positive".into()));
                    }
                    t = Transform::scale_about(center, sc) * t;
                }
                if let Some(a) = f64_opt(args, "rotate")? {
                    let ax = dir_arg(args, "rotate_axis", Vec3::Z)?;
                    t = Transform::rotation_about(center, ax, a.to_radians()) * t;
                }
                if let Some(d) = vec3_arg(args, "translate")? {
                    t = Transform::translation(d) * t;
                }
                let extra = match &symmetry {
                    Some(sym) => symmetric_moves(&cage, sym, &movable, &t),
                    None => vec![],
                };
                sf::transform_vertices(&mut cage, &movable, &t);
                for (v, p) in extra {
                    if !frozen.contains(&v) {
                        cage.positions[v as usize] = p;
                    }
                }
            }
            if movable.len() < selected.len() {
                note = Some(format!(
                    "{} frozen vertices kept",
                    selected.len() - movable.len()
                ));
            }
        }
        "form.insert_edge" => {
            need("edges", !edges.is_empty())?;
            let t = f64_opt(args, "position")?.unwrap_or(0.5);
            let flip = bool_opt(args, "other_side", false)?;
            for [a, b] in &edges {
                sf::insert_edge_beside(&mut cage, *a, *b, t, flip).map_err(fail)?;
            }
        }
        "form.insert_point" => {
            need("edges", !edges.is_empty())?;
            let t = f64_opt(args, "position")?.unwrap_or(0.5);
            for [a, b] in &edges {
                sf::insert_edge_loop(&mut cage, *a, *b, t).map_err(fail)?;
            }
        }
        "form.subdivide" => {
            let mode = mode_arg(args, "mode", &["exact", "simple"])?;
            let levels = match f64_opt(args, "levels")? {
                None => 1,
                Some(l) if (1.0..=4.0).contains(&l.round()) => l.round() as usize,
                Some(l) => {
                    return Err(ApiError::InvalidParam(format!(
                        "'levels' is 1 to 4, not {l}"
                    )));
                }
            };
            if !faces.is_empty() {
                // Picked faces are split by edge loops through them (Simple),
                // once: Exact works on the whole body.
                if levels > 1 {
                    return Err(ApiError::InvalidParam(
                        "picked faces are split once: 'levels' works on the whole body".into(),
                    ));
                }
                if get(args, "mode").is_some() && mode == "exact" {
                    return Err(ApiError::InvalidParam(
                        "Exact subdivides the whole body: pick no faces, or use mode simple \
                         to split the picked faces"
                            .into(),
                    ));
                }
                sf::subdivide(&mut cage, &faces).map_err(fail)?;
                note = Some("the picked faces are split by edge loops (Simple)".into());
            } else {
                // Refuse before building a cage that would be too big.
                let after = cage.quads.len().saturating_mul(4usize.pow(levels as u32));
                if after > MAX_FORM_FACES {
                    return Err(ApiError::InvalidParam(format!(
                        "that would make a form body of {after} faces; the most is \
                         {MAX_FORM_FACES}"
                    )));
                }
                for _ in 0..levels {
                    if mode == "exact" {
                        cage = cad_subd::refine::catmull_clark(&cage).map_err(fail)?;
                    } else {
                        sf::subdivide(&mut cage, &[]).map_err(fail)?;
                    }
                }
            }
        }
        "form.crease" | "form.uncrease" => {
            need("edges", !edges.is_empty())?;
            sf::set_creases(&mut cage, &edges, name == "form.crease").map_err(fail)?;
        }
        "form.delete" => {
            need(
                "vertices, edges or faces to delete",
                !verts.is_empty() || !edges.is_empty() || !faces.is_empty(),
            )?;
            sf::delete(&mut cage, &verts, &edges, &faces).map_err(fail)?;
        }
        "form.fill_hole" => {
            let v = selected
                .first()
                .copied()
                .or_else(|| sf::boundary_loops(&cage).first().map(|l| l[0]))
                .ok_or_else(|| ApiError::InvalidParam("the form has no hole".into()))?;
            sf::fill_hole(&mut cage, v).map_err(fail)?;
        }
        "form.erase_fill" => {
            need("a vertex or faces", !verts.is_empty() || !faces.is_empty())?;
            sf::erase_and_fill(&mut cage, &verts, &faces).map_err(fail)?;
        }
        "form.weld" | "form.merge_edge" => {
            let mode = mode_arg(args, "mode", &["midpoint", "to_second"])?;
            if verts.len() == 1 {
                return Err(ApiError::InvalidParam(
                    "pick vertices in pairs (or none, to weld every open-edge pair within \
                     'tolerance')"
                        .into(),
                ));
            }
            if verts.len() >= 2 {
                if verts.len() % 2 == 1 {
                    return Err(ApiError::InvalidParam(
                        "'vertices' are welded in pairs: give an even number".into(),
                    ));
                }
                let pairs: Vec<[u32; 2]> = verts.as_chunks::<2>().0.to_vec();
                sf::weld_to(&mut cage, &pairs, mode == "to_second").map_err(fail)?;
            } else {
                let tol = f64_opt(args, "tolerance")?.unwrap_or(0.1);
                if tol <= 0.0 {
                    return Err(ApiError::InvalidParam(
                        "'tolerance' must be positive".into(),
                    ));
                }
                let n = sf::weld_within(&mut cage, tol).map_err(fail)?;
                note = Some(format!("{n} vertex pairs welded"));
            }
        }
        "form.unweld" => {
            need("edges", !edges.is_empty())?;
            sf::unweld(&mut cage, &edges).map_err(fail)?;
        }
        "form.bridge" => {
            need("a vertex on each of two openings", verts.len() >= 2)?;
            let segs = faces_count(args, "faces", 1)?;
            sf::bridge(&mut cage, verts[0], verts[1], segs).map_err(fail)?;
        }
        "form.bevel" => {
            need("edges", !edges.is_empty())?;
            sf::bevel_edges(
                &mut cage,
                &edges,
                f64_opt(args, "position")?.unwrap_or(0.25),
            )
            .map_err(fail)?;
        }
        "form.slide" => {
            need("edges", !edges.is_empty())?;
            sf::slide_edges(&mut cage, &edges, f64_opt(args, "amount")?.unwrap_or(0.25))
                .map_err(fail)?;
        }
        "form.pull" | "form.match" => {
            need("vertices", !movable.is_empty())?;
            let kind = mode_arg(args, "pull_type", &["control_points", "surface_points"])?;
            let tris = target_triangles(s, args)?;
            if kind == "control_points" {
                let n = sf::pull(&mut cage, &movable, |p| closest_on(&tris, p));
                note = Some(format!("{n} vertices moved"));
            } else {
                // The surface onto the target: its points at the vertices
                // moved there, the cage solved to pass through them.
                let lim = sf::limit_points(&cage).map_err(fail)?;
                let targets: Vec<Point3> = movable
                    .par_iter()
                    .map(|v| closest_on(&tris, lim[*v as usize]).unwrap_or(lim[*v as usize]))
                    .collect();
                sf::interpolate_to(&mut cage, &movable, &targets).map_err(fail)?;
                note = Some(format!("{} surface points moved", movable.len()));
            }
        }
        "form.flatten" => {
            need("three or more vertices", movable.len() >= 3)?;
            let plane = match get(args, "plane") {
                Some(p) => {
                    let pr = plane_of(s, Some(p))?;
                    Some(
                        s.document
                            .plane_frame(&pr)
                            .ok_or_else(|| ApiError::InvalidParam("no such plane".into()))?,
                    )
                }
                None => None,
            };
            sf::flatten(&mut cage, &movable, plane).map_err(fail)?;
        }
        "form.interpolate" => {
            let mode = mode_arg(args, "mode", &["surface_to_points", "points_to_surface"])?;
            if mode == "surface_to_points" {
                sf::interpolate(&mut cage, &movable).map_err(fail)?;
            } else {
                sf::points_to_surface(&mut cage, &movable).map_err(fail)?;
            }
        }
        "form.thicken" => {
            sf::thicken(&mut cage, nonzero(s, args, "thickness", 2.0)?).map_err(fail)?
        }
        "form.freeze" | "form.unfreeze" => {
            need("vertices, edges or faces", !selected.is_empty())?;
            let mut f: std::collections::BTreeSet<u32> = old.frozen.iter().copied().collect();
            for v in &selected {
                if name == "form.freeze" {
                    f.insert(*v);
                } else {
                    f.remove(v);
                }
            }
            frozen_out = Some(f.into_iter().collect());
        }
        "form.mirror_internal" | "form.mirror_duplicate" => {
            let plane = match get(args, "plane") {
                Some(p) => {
                    let pr = plane_of(s, Some(p))?;
                    s.document
                        .plane_frame(&pr)
                        .ok_or_else(|| ApiError::InvalidParam("no such plane".into()))?
                }
                None => Frame::from_normal(Point3::ZERO, Vec3::X),
            };
            if name == "form.mirror_duplicate" {
                sf::mirror_duplicate(&mut cage, &plane, 1e-6).map_err(fail)?;
            } else {
                let pairs = sf::mirror_pairs(&cage, &plane, 1e-6);
                let unmatched = cage.positions.len()
                    - pairs
                        .iter()
                        .map(|p| if p[0] == p[1] { 1 } else { 2 })
                        .sum::<usize>();
                if unmatched > 0 {
                    note = Some(format!(
                        "{unmatched} vertices have no mirror partner: they are not mirrored"
                    ));
                }
            }
            symmetry = Some(FormSymmetry::Mirror {
                origin: plane.origin.to_array(),
                normal: plane.z.to_array(),
            });
        }
        "form.circular_internal" | "form.circular_duplicate" => {
            let o = vec3_arg(args, "origin")?.unwrap_or(Vec3::ZERO);
            let d = dir_arg(args, "axis", Vec3::Z)?;
            let n = count_arg(args, "count", 4, 2, 64)?;
            if name == "form.circular_duplicate" {
                sf::circular_duplicate(&mut cage, (o, d), n, 1e-6).map_err(fail)?;
            }
            symmetry = Some(FormSymmetry::Circular {
                origin: o.to_array(),
                axis: d.to_array(),
                count: n as u32,
            });
        }
        "form.clear_symmetry" => symmetry = None,
        "form.isolate_symmetry" => {
            // The selected half becomes free: symmetry off for the body.
            symmetry = None;
            note = Some("symmetry removed from this body".into());
        }
        "form.repair" => {
            let n = sf::repair(&mut cage);
            note = Some(format!("{n} faces repaired"));
        }
        "form.make_uniform" => {
            let n = count_arg(args, "iterations", 4, 1, 100)?;
            sf::make_uniform(&mut cage, n);
        }
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    }
    if cage.quads.is_empty() {
        return Err(ApiError::InvalidParam(
            "that would leave the form body with no faces".into(),
        ));
    }
    sf::check(&cage).map_err(|e| ApiError::Failed(format!("the form would break: {e}")))?;
    size_ok(&cage)?;
    let mut fc = cad_doc::form::from_cage(&cage, Some(&old));
    fc.symmetry = symmetry;
    if let Some(f) = frozen_out {
        fc.frozen = f;
    }
    fm.cages[bi] = fc;
    if preview {
        s.document
            .edit_feature(id, |f| f.kind = FeatureKind::Form(fm))
            .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
        s.revision += 1;
        return Ok(json!({"ok": true}));
    }
    let mut out = store(s, id, fm)?;
    if let Some(n) = note {
        out["note"] = json!(n);
    }
    Ok(out)
}

/// The point of a triangle nearest `p`.
fn closest_on_triangle(p: Point3, t: &[Point3; 3]) -> Point3 {
    let (a, b, c) = (t[0], t[1], t[2]);
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let den = 1.0 / (va + vb + vc);
    a + ab * (vb * den) + ac * (vc * den)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_that_would_not_regenerate_is_put_back_with_no_undo_step() {
        let mut s = Session::new();
        let r = execute(&mut s, "form.box", &json!({})).unwrap();
        let id = FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
        let body = s.document.result(id).unwrap().created[0].0;
        let before = form_of(&s, id);
        let depth = s.document.undo_depth();
        // A face turned the wrong way: the cage cannot be evaluated, so the
        // regeneration fails (the commands check cages before they store
        // them; this is the last line of defence).
        let mut bad = before.clone();
        let q = bad.cages[0].quads[0];
        bad.cages[0].quads[0] = [q[0], q[3], q[2], q[1]];
        let e = store(&mut s, id, bad).unwrap_err().to_string();
        assert!(e.contains("would not regenerate"), "{e}");
        assert!(e.contains("left as it was"), "{e}");
        assert_eq!(form_of(&s, id), before);
        assert_eq!(s.document.undo_depth(), depth);
        assert_eq!(s.document.status(id), FeatureStatus::Ok);
        assert!(s.document.body(body).is_some(), "the body is back");
    }
}
