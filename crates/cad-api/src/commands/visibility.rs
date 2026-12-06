//! Showing and hiding, with light bulbs:
//!
//! - `sketch.visibility` and `feature.visibility` show or hide a sketch or a
//!   construction plane next to `body.visibility` for bodies. A hidden
//!   feature stays in the model; the viewport does not draw it and sketch
//!   snapping ignores it, except for the sketch being edited, which is always
//!   shown. It is display state: saved with the document, no undo step (the
//!   same as for bodies).
//! - Auto hide ("Auto hide sketch on feature creation"): the first
//!   extrude or revolve built on a sketch hides it, unless the preference is
//!   off. After that the sketch's light bulb decides, so a sketch the user
//!   shows again stays shown when a second feature uses it.
//! - `preferences.set` changes the session preferences.

use super::*;

/// The required `visible` argument of the visibility commands.
fn visible_req(args: &Value) -> ApiResult<bool> {
    req(args, "visible")?;
    bool_opt(args, "visible", true)
}

fn set_hidden(s: &mut Session, id: FeatureId, args: &Value) -> ApiResult<Value> {
    let visible = visible_req(args)?;
    s.document.set_feature_hidden(id, !visible)?;
    s.revision += 1;
    Ok(json!({"id": id.0, "visible": visible, "hidden": !visible}))
}

/// `sketch.visibility {sketch?, visible}`.
pub(super) fn sketch_visibility(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    // `sketch_target` takes an explicit id on trust.
    s.document.sketch(id)?;
    let mut done = set_hidden(s, id, args)?;
    done["sketch"] = json!(id.0);
    Ok(done)
}

/// `feature.visibility {id, visible}`.
pub(super) fn feature_visibility(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = feature_req(args, "id")?;
    set_hidden(s, id, args)
}

/// Hides `sketch` after the extrude or revolve `feature` was built on it,
/// when the preference is on and `feature` is the first to use it; records
/// the sketch in `result` as `hid_sketch`.
pub(super) fn auto_hide_sketch(
    s: &mut Session,
    sketch: FeatureId,
    feature: FeatureId,
    result: &mut Value,
) {
    if !s.prefs.auto_hide_sketch || s.document.is_feature_hidden(sketch) {
        return;
    }
    if s.document
        .profile_consumers(sketch)
        .iter()
        .any(|f| *f != feature)
    {
        return;
    }
    // Part of the command's own step: undoing the feature shows it again.
    if s.document.set_feature_hidden_now(sketch, true).is_ok() {
        s.revision += 1;
        result["hid_sketch"] = json!(sketch.0);
    }
}

/// The preferences as JSON.
pub(super) fn preferences_json(s: &Session) -> Value {
    json!({
        "auto_hide_sketch": s.prefs.auto_hide_sketch,
        "marking_gestures": s.prefs.marking_gestures,
        "marking_slots": s.prefs.marking_slots,
    })
}

/// The `marking_slots` argument: eight slot ids or command names, or an empty
/// list for the defaults.
fn marking_slots(args: &Value) -> ApiResult<Option<Vec<String>>> {
    let Some(v) = get(args, "marking_slots") else {
        return Ok(None);
    };
    let bad = || ApiError::InvalidParam("'marking_slots' must be a list of 8 strings".into());
    let list = v.as_array().ok_or_else(bad)?;
    if list.is_empty() {
        return Ok(Some(
            crate::MARKING_BUILTINS
                .iter()
                .map(|s| s.to_string())
                .collect(),
        ));
    }
    if list.len() != 8 {
        return Err(bad());
    }
    let mut out = Vec::with_capacity(8);
    for item in list {
        let name = item.as_str().ok_or_else(bad)?;
        if !crate::MARKING_BUILTINS.contains(&name) && find_command(name).is_none() {
            return Err(ApiError::InvalidParam(format!(
                "'{name}' is neither a marking menu item ({}) nor a command",
                crate::MARKING_BUILTINS.join(", ")
            )));
        }
        out.push(name.to_string());
    }
    Ok(Some(out))
}

/// `preferences.set {auto_hide_sketch?, marking_gestures?, marking_slots?}`:
/// returns all the preferences.
pub(super) fn preferences_set(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let hide = bool_opt(args, "auto_hide_sketch", s.prefs.auto_hide_sketch)?;
    let gestures = bool_opt(args, "marking_gestures", s.prefs.marking_gestures)?;
    let slots = marking_slots(args)?;
    s.prefs.auto_hide_sketch = hide;
    s.prefs.marking_gestures = gestures;
    if let Some(slots) = slots {
        s.prefs.marking_slots = slots;
    }
    Ok(json!({"preferences": preferences_json(s)}))
}
