//! Sketch text (Create > Text): `sketch.text` sets a text in a
//! frame or along a curve, `sketch.text_edit` changes it and
//! `sketch.text_explode` turns it into ordinary curves. The geometry is
//! `cad_sketch::text`; a text's height is driven by a user parameter
//! (`TextHeight1`, …) the command creates with it.
//!
//! A text goes with its frame (or its path) when geometry is copied: Copy and
//! Paste, Move/Copy, Mirror and the patterns make a new text bound to the
//! copied frame. Each copy has a height parameter of its own, with the
//! expression behind the original's (`adopt_texts`). Deleting a text, or the
//! frame it is set in, releases its parameter (`delete_texts`,
//! `release_dead`).

use super::*;
use cad_sketch::text::{HAlign, SketchText, TextFont, TextId, TextPlacement, VAlign};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "sketch.text" => create(s, args),
        "sketch.text_edit" => edit(s, args),
        "sketch.text_explode" => explode(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

fn text_id(args: &Value) -> ApiResult<TextId> {
    let n = int_req(args, "text")?;
    u32::try_from(n)
        .map(TextId)
        .map_err(|_| ApiError::InvalidParam("'text' must be a text id".into()))
}

/// The height argument: a number of millimetres or an expression.
fn height_arg(s: &Session, args: &Value) -> ApiResult<Option<(f64, String)>> {
    let Some(v) = get(args, "height") else {
        return Ok(None);
    };
    let (value, text) = match v {
        Value::Number(n) => {
            let h = n.as_f64().unwrap_or(f64::NAN);
            (h, format!("{h} mm"))
        }
        Value::String(t) => {
            let t = t.trim();
            if let Ok(x) = t.parse::<f64>() {
                (x, format!("{x} mm"))
            } else {
                let env = cad_doc::expr::map_env(s.document.parameter_values());
                let val = cad_doc::eval_expr(t, &env)
                    .map_err(|e| ApiError::InvalidParam(format!("height: {e}")))?;
                if val.unit == cad_doc::Unit::Angle {
                    return Err(ApiError::InvalidParam(format!(
                        "the height must be a length, '{t}' is an angle"
                    )));
                }
                (val.value, t.to_string())
            }
        }
        _ => {
            return Err(ApiError::InvalidParam(
                "'height' must be a number or an expression".into(),
            ));
        }
    };
    if !(value > 0.0 && value < 1e6) {
        return Err(ApiError::InvalidParam(
            "the text height must be positive".into(),
        ));
    }
    Ok(Some((value, text)))
}

/// Applies the style arguments that are present to `t`. A font that is not
/// installed is kept by name (the text falls back to Ubuntu Light) and
/// reported in the warnings that are returned.
fn style(t: &mut SketchText, args: &Value) -> ApiResult<Vec<String>> {
    let mut warnings = Vec::new();
    if let Some(c) = str_opt(args, "content")? {
        if c.trim().is_empty() {
            return Err(ApiError::InvalidParam("the text is empty".into()));
        }
        t.content = c.to_string();
    }
    if let Some(f) = str_opt(args, "font")? {
        if f.trim().is_empty() {
            return Err(ApiError::InvalidParam("the font name is empty".into()));
        }
        t.font = TextFont::from_name_or_missing(f);
        if !t.font.is_available() {
            warnings.push(format!(
                "the font '{}' is not installed: the text is set in {} until it is",
                t.font.name(),
                TextFont::Sans.name()
            ));
        }
    }
    if let Some(v) = f64_opt(args, "spacing")? {
        if !(-90.0..=1000.0).contains(&v) {
            return Err(ApiError::InvalidParam(
                "character spacing is a percentage from -90 to 1000".into(),
            ));
        }
        t.spacing = v;
    }
    for (key, field) in [
        ("italic", &mut t.italic),
        ("bold", &mut t.bold),
        ("flip_h", &mut t.flip_h),
        ("flip_v", &mut t.flip_v),
    ] {
        if get(args, key).is_some() {
            *field = bool_opt(args, key, false)?;
        }
    }
    if let Some(a) = str_opt(args, "align")? {
        t.align = match a.to_ascii_lowercase().as_str() {
            "left" => HAlign::Left,
            "center" | "centre" => HAlign::Center,
            "right" => HAlign::Right,
            other => {
                return Err(ApiError::InvalidParam(format!(
                    "align '{other}': left, center or right"
                )));
            }
        };
    }
    if let Some(a) = str_opt(args, "valign")? {
        t.valign = match a.to_ascii_lowercase().as_str() {
            "top" => VAlign::Top,
            "middle" => VAlign::Middle,
            "bottom" => VAlign::Bottom,
            other => {
                return Err(ApiError::InvalidParam(format!(
                    "valign '{other}': top, middle or bottom"
                )));
            }
        };
    }
    if let TextPlacement::Path { above, fit, .. } = &mut t.placement {
        if get(args, "above").is_some() {
            *above = bool_opt(args, "above", true)?;
        }
        if get(args, "fit").is_some() {
            *fit = bool_opt(args, "fit", false)?;
        }
    }
    Ok(warnings)
}

/// The first free `TextHeight<n>` name.
fn free_name(s: &Session) -> String {
    (1..)
        .map(|n| format!("TextHeight{n}"))
        .find(|n| !cad_doc::model_params::name_in_use(s.document.def(), n))
        .unwrap_or_else(|| "TextHeight".into())
}

fn create(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let content = str_req(args, "content")?;
    let (height, height_text) = height_arg(s, args)?.unwrap_or((5.0, "5 mm".into()));
    let path = int_opt(args, "path")?;
    let corners = (vec2_opt(args, "corner")?, vec2_opt(args, "corner2")?);
    let sk = &s.document.sketch(id)?.sketch;
    let placement_args = match (path, corners) {
        (Some(p), (None, None)) => {
            let curve = EntityId(p as u32);
            if !sk.is_curve(curve) {
                return Err(ApiError::InvalidParam(format!(
                    "the path {p} is not a curve of the sketch"
                )));
            }
            Ok(curve)
        }
        (None, (Some(a), Some(b))) => {
            if (a.x - b.x).abs() < 1e-6 || (a.y - b.y).abs() < 1e-6 {
                return Err(ApiError::InvalidParam(
                    "the frame corners must be opposite corners of a rectangle".into(),
                ));
            }
            Err((a, b))
        }
        _ => {
            return Err(ApiError::InvalidParam(
                "give the frame ('corner' and 'corner2') or a 'path' curve".into(),
            ));
        }
    };
    // (A frame is made with the text below; its placement stands in until
    // then, so the style is checked before the sketch changes.)
    let placement = match placement_args {
        Ok(curve) => TextPlacement::Path {
            curve,
            above: true,
            fit: false,
        },
        Err(_) => TextPlacement::Frame {
            corners: [EntityId(0); 4],
            lines: [EntityId(0); 4],
        },
    };
    let mut text = SketchText::new(content, height, placement);
    let warnings = style(&mut text, args)?;
    if text.content.trim().is_empty() {
        return Err(ApiError::InvalidParam("the text is empty".into()));
    }
    // The checks of the other creation commands: a frame absurdly far out
    // is refused, a sketch the text leaves solving worse is rolled back.
    let guard = super::sketch_create::CreationGuard::new(s, id)?;
    if let Err((a, b)) = placement_args {
        let mut work = s.document.sketch(id)?.sketch.clone();
        work.add_text_frame(a, b);
        guard.check_extent(&work)?;
    }
    let (tid, frame) = s.document.edit_sketch(id, |sk| {
        let frame = if let Err((a, b)) = placement_args {
            let (corners, lines) = sk.add_text_frame(a, b);
            text.placement = TextPlacement::Frame { corners, lines };
            Some((corners, lines))
        } else {
            None
        };
        (sk.add_text(text), frame)
    })?;
    let parameter = if bool_opt(args, "parameter", true)? {
        let name = free_name(s);
        s.document.set_parameter(&name, &height_text)?;
        s.document
            .edit_sketch_feature(id, |sf| sf.text_expressions.push((tid, name.clone())))?;
        Some(name)
    } else {
        None
    };
    let regeneration = s.regenerate();
    guard.check_solve(s, id)?;
    Ok(json!({
        "sketch": id.0,
        "text": tid.0,
        "parameter": parameter,
        "frame": frame.map(|(_, l)| l.map(|e| e.0)),
        "corners": frame.map(|(c, _)| c.map(|e| e.0)),
        "warnings": warnings,
        "regeneration": regeneration,
    }))
}

fn edit(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let tid = text_id(args)?;
    let mut text = s
        .document
        .sketch(id)?
        .sketch
        .texts
        .get(&tid)
        .cloned()
        .ok_or_else(|| ApiError::InvalidParam(format!("no text {} in the sketch", tid.0)))?;
    let warnings = style(&mut text, args)?;
    let height = height_arg(s, args)?;
    if let Some((h, _)) = &height {
        text.height = *h;
    }
    s.document.edit_sketch(id, |sk| {
        sk.texts.insert(tid, text);
    })?;
    if let Some((_, h_text)) = height {
        // A height parameter of its own takes the new value; otherwise the
        // expression is replaced.
        let bound = s
            .document
            .sketch(id)?
            .text_expressions
            .iter()
            .find(|(t, _)| *t == tid)
            .map(|(_, e)| e.clone());
        match bound {
            Some(name) if s.document.def().parameters.items.contains_key(&name) => {
                if name != h_text {
                    s.document.set_parameter(&name, &h_text)?;
                }
            }
            _ => {
                s.document.edit_sketch_feature(id, |sf| {
                    sf.text_expressions.retain(|(t, _)| *t != tid);
                    sf.text_expressions.push((tid, h_text.clone()));
                })?;
            }
        }
    }
    Ok(json!({"text": tid.0, "warnings": warnings, "regeneration": s.regenerate()}))
}

fn explode(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let tid = text_id(args)?;
    if !s.document.sketch(id)?.sketch.texts.contains_key(&tid) {
        return Err(ApiError::InvalidParam(format!(
            "no text {} in the sketch",
            tid.0
        )));
    }
    // Explode what the user sees: the solved frame and height.
    let solved = s
        .document
        .solved_sketch(id)
        .map(|x| x.sketch.clone())
        .unwrap_or(s.document.sketch(id)?.sketch.clone());
    let height = solved.texts.get(&tid).map(|t| t.height);
    let made = s.document.edit_sketch(id, |sk| {
        if let (Some(h), Some(t)) = (height, sk.texts.get_mut(&tid)) {
            t.height = h;
        }
        // The frame where the solver put it.
        for (pid, e) in &solved.entities {
            if let cad_sketch::Entity::Point { pos } = e
                && sk.entities.contains_key(pid)
            {
                sk.set_point(*pid, *pos);
            }
        }
        sk.explode_text(tid)
    })?;
    let expr = s.document.edit_sketch_feature(id, |sf| {
        let e = sf
            .text_expressions
            .iter()
            .find(|(t, _)| *t == tid)
            .map(|(_, e)| e.clone());
        sf.text_expressions.retain(|(t, _)| *t != tid);
        e
    })?;
    // Its height parameter goes too when nothing else uses it.
    let mut removed = None;
    if let Some(name) = expr
        && s.document.def().parameters.items.contains_key(&name)
        && s.document.remove_parameter(&name).is_ok()
    {
        removed = Some(name);
    }
    Ok(json!({
        "entities": made.iter().map(|e| e.0).collect::<Vec<_>>(),
        "removed_parameter": removed,
        "regeneration": s.regenerate(),
    }))
}

/// Does `expression` read here as a length (or a plain number)?
fn reads_as_length(s: &Session, expression: &str) -> bool {
    let env = cad_doc::expr::map_env(s.document.parameter_values());
    cad_doc::eval_expr(expression, &env).is_ok_and(|v| v.unit != cad_doc::Unit::Angle)
}

/// The height expressions of the texts of a sketch, by text: what a copy of
/// the text gets its height from. A text whose height is a parameter of its
/// own (`TextHeight1`) gives that parameter's expression, so the copy has a
/// parameter of its own with the same definition; a text with another
/// expression gives it; one without gives its height in millimetres.
pub(super) fn height_expressions(s: &Session, sketch: FeatureId) -> Vec<(TextId, String)> {
    let Ok(sf) = s.document.sketch(sketch) else {
        return Vec::new();
    };
    let solved = s
        .document
        .solved_sketch(sketch)
        .map(|x| &x.sketch)
        .unwrap_or(&sf.sketch);
    solved
        .texts
        .iter()
        .map(|(tid, t)| {
            let bound = sf
                .text_expressions
                .iter()
                .find(|(x, _)| x == tid)
                .map(|(_, e)| e.as_str());
            let expr = match bound {
                Some(name) => s
                    .document
                    .def()
                    .parameters
                    .items
                    .get(name)
                    .map_or_else(|| name.to_string(), |p| p.expression.clone()),
                None => format!("{} mm", t.height),
            };
            (*tid, expr)
        })
        .collect()
}

/// Gives each new text (a copy) a height parameter of its own, defined by the
/// expression given with it (as `sketch.text` makes a `TextHeight<n>` for a
/// new text). An expression that does not read here (it names a parameter
/// this document does not have) is replaced by the text's height in
/// millimetres. Returns the new parameter names.
pub(super) fn adopt_texts(
    s: &mut Session,
    sketch: FeatureId,
    copies: &[(TextId, String)],
) -> ApiResult<Vec<String>> {
    let mut names = Vec::new();
    for (tid, expr) in copies {
        let height = s
            .document
            .sketch(sketch)?
            .sketch
            .texts
            .get(tid)
            .map(|t| t.height);
        let Some(height) = height else { continue };
        let expr = if reads_as_length(s, expr) {
            expr.clone()
        } else {
            format!("{height} mm")
        };
        let name = free_name(s);
        s.document.set_parameter(&name, &expr)?;
        s.document
            .edit_sketch_feature(sketch, |sf| sf.text_expressions.push((*tid, name.clone())))?;
        names.push(name);
    }
    Ok(names)
}

/// Gives the copies a modify command made (`ModifyReport::copied_texts`,
/// whose sources are texts of this sketch) height parameters of their own;
/// `before` is [`height_expressions`] taken before the command.
pub(super) fn adopt_copies(
    s: &mut Session,
    sketch: FeatureId,
    before: &[(TextId, String)],
    copied: &[(TextId, TextId)],
) -> ApiResult<Vec<String>> {
    let wanted: Vec<(TextId, String)> = copied
        .iter()
        .filter_map(|(from, copy)| {
            let e = before.iter().find(|(t, _)| t == from)?.1.clone();
            Some((*copy, e))
        })
        .collect();
    adopt_texts(s, sketch, &wanted)
}

/// The height parameters bound to texts (`(text, parameter)`), to be kept
/// for [`release_dead`] before an edit that may delete texts.
pub(super) fn bindings(s: &Session, sketch: FeatureId) -> Vec<(TextId, String)> {
    s.document
        .sketch(sketch)
        .map(|sf| sf.text_expressions.clone())
        .unwrap_or_default()
}

/// Deletes the height parameters of texts that are gone (see [`bindings`]),
/// unless something else uses them. Returns the names removed.
pub(super) fn release_dead(
    s: &mut Session,
    sketch: FeatureId,
    before: &[(TextId, String)],
) -> Vec<String> {
    let alive: Vec<TextId> = s
        .document
        .sketch(sketch)
        .map(|sf| sf.sketch.texts.keys().copied().collect())
        .unwrap_or_default();
    let mut removed = Vec::new();
    for (tid, name) in before {
        if alive.contains(tid) {
            continue;
        }
        let _ = s.document.edit_sketch_feature(sketch, |sf| {
            sf.text_expressions.retain(|(t, _)| t != tid);
        });
        if s.document.def().parameters.items.contains_key(name)
            && s.document.remove_parameter(name).is_ok()
        {
            removed.push(name.clone());
        }
    }
    removed
}

/// Removes texts from a sketch, and the frames of those set in one.
pub(super) fn remove_texts(sk: &mut cad_sketch::Sketch, texts: &[TextId]) {
    for tid in texts {
        if let Some(t) = sk.remove_text(*tid)
            && let TextPlacement::Frame { lines, .. } = t.placement
        {
            for l in lines {
                sk.remove_entity(l);
            }
        }
    }
}

/// The texts of the sketch whose ids are `ids`.
pub(super) fn existing_texts(s: &Session, sketch: FeatureId, ids: &[u32]) -> Vec<TextId> {
    s.document
        .sketch(sketch)
        .map(|sf| {
            ids.iter()
                .map(|n| TextId(*n))
                .filter(|t| sf.sketch.texts.contains_key(t))
                .collect()
        })
        .unwrap_or_default()
}

/// The texts of a sketch for `sketch.info`.
pub(super) fn texts_json(sk: &cad_sketch::Sketch, sf: &cad_doc::SketchFeature) -> Value {
    let out: Vec<Value> = sk
        .texts
        .iter()
        .map(|(id, t)| {
            let placement = match &t.placement {
                TextPlacement::Frame { corners, lines } => json!({
                    "frame": lines.map(|e| e.0),
                    "corners": corners.map(|e| e.0),
                }),
                TextPlacement::Path { curve, above, fit } => {
                    json!({"path": curve.0, "above": above, "fit": fit})
                }
            };
            let mut v = json!({
                "id": id.0,
                "content": t.content,
                "font": t.font.name(),
                "height": t.height,
                "spacing": t.spacing,
                "italic": t.italic,
                "bold": t.bold,
                "font_available": t.font.is_available(),
                "flip_h": t.flip_h,
                "flip_v": t.flip_v,
                "align": format!("{:?}", t.align).to_lowercase(),
                "valign": format!("{:?}", t.valign).to_lowercase(),
                "height_expression": sf.text_expressions.iter().find(|(x, _)| x == id).map(|(_, e)| e),
                "loops": sk.text_loops(*id).len(),
            });
            if let (Value::Object(m), Value::Object(p)) = (&mut v, placement) {
                m.extend(p);
            }
            v
        })
        .collect();
    Value::Array(out)
}
