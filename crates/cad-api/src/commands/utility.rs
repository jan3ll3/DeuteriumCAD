//! UTILITIES > UTILITY > Validate and Compare, and Scripts (UTILITIES >
//! ADD-INS > Scripts and Add-Ins): checks of bodies and a runner for lists
//! of commands.

use super::*;

/// `inspect.validate`: the topology and geometry checks of bodies
/// (`bodies`, else the selected ones, else all): `cad_brep`'s
/// `validate_solid`, closed shells, and for mesh bodies their edges.
pub(super) fn validate(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let ids: Vec<BodyId> =
        if get(args, "bodies").is_some() || !s.selection.bodies_or_owners().is_empty() {
            bodies_or_selection(s, args, "bodies")?
        } else {
            s.document.bodies().keys().copied().collect()
        };
    let mut out = Vec::with_capacity(ids.len());
    let mut all_ok = true;
    for id in ids {
        let body = s.document.body(id).cloned().ok_or_else(|| {
            ApiError::State(format!("body {} does not exist", body_id_to_string(id)))
        })?;
        let mut problems: Vec<String> = Vec::new();
        if body.is_mesh() {
            if let Some(m) = body.mesh.as_ref() {
                let p = m.props();
                if p.boundary_edges > 0 {
                    problems.push(format!("{} open (boundary) edges", p.boundary_edges));
                }
                if p.nonmanifold_edges > 0 {
                    problems.push(format!("{} non-manifold edges", p.nonmanifold_edges));
                }
                if p.degenerate > 0 {
                    problems.push(format!("{} degenerate triangles", p.degenerate));
                }
            }
        } else {
            problems.extend(
                cad_brep::validate::validate_solid(&body)
                    .iter()
                    .map(|i| i.message(&body)),
            );
            let open = body.shells.iter().filter(|(_, sh)| !sh.closed).count();
            if open > 0 && !body.is_sheet() {
                problems.push(format!("{open} open shells"));
            }
        }
        all_ok &= problems.is_empty();
        out.push(json!({
            "id": body_id_to_string(id),
            "name": s.body_name(id),
            "ok": problems.is_empty(),
            "problems": problems,
        }));
    }
    Ok(json!({"ok": all_ok, "bodies": out}))
}

/// `inspect.compare`: how body `b` differs from body `a`: the volume only
/// in `b` (added), only in `a` (removed), and whether they match.
pub(super) fn compare(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let pick = |key: &str, i: usize| -> ApiResult<BodyId> {
        match get(args, key) {
            Some(_) => body_req(args, key),
            None => s
                .selection
                .bodies_or_owners()
                .get(i)
                .copied()
                .ok_or_else(|| {
                    ApiError::InvalidParam(
                        "select two bodies to compare (or pass 'a' and 'b')".into(),
                    )
                }),
        }
    };
    let (ia, ib) = (pick("a", 0)?, pick("b", 1)?);
    let a = s
        .document
        .body(ia)
        .cloned()
        .ok_or_else(|| ApiError::State("no body 'a'".into()))?;
    let b = s
        .document
        .body(ib)
        .cloned()
        .ok_or_else(|| ApiError::State("no body 'b'".into()))?;
    if a.is_mesh() || b.is_mesh() {
        return Err(ApiError::InvalidParam(
            "compare B-rep bodies (convert meshes first)".into(),
        ));
    }
    let tol = s.document.tol();
    let vol = |body: &cad_brep::Body| -> f64 {
        if body.faces.is_empty() {
            return 0.0;
        }
        let (mesh, _) = tessellate_with_cache(body, &cad_geom::TessTol::default());
        cad_brep::mass_props(&mesh).volume
    };
    let diff = |x: &cad_brep::Body, y: &cad_brep::Body| {
        cad_model::boolean(x, y, cad_model::BoolOp::Subtract, 0)
            .map_err(|e| ApiError::State(format!("the bodies cannot be compared: {e}")))
    };
    let added = diff(&b, &a)?;
    let removed = diff(&a, &b)?;
    let (va, vb) = (vol(&a), vol(&b));
    let (vadd, vrem) = (vol(&added), vol(&removed));
    let small = tol.linear * va.max(vb).max(1.0);
    Ok(json!({
        "a": body_id_to_string(ia),
        "b": body_id_to_string(ib),
        "volume_a": round6(va),
        "volume_b": round6(vb),
        "added": round6(vadd),
        "removed": round6(vrem),
        "same": vadd.abs() <= small && vrem.abs() <= small,
    }))
}

/// One command of a script: `name {json}` or `name` alone per line, or a
/// JSON list of {"command", "args"}.
fn parse_script(text: &str) -> ApiResult<Vec<(String, Value)>> {
    let t = text.trim();
    if t.starts_with('[') {
        let v: Value = serde_json::from_str(t)
            .map_err(|e| ApiError::InvalidParam(format!("the script is not valid JSON: {e}")))?;
        return v
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| {
                let name = c["command"].as_str().ok_or_else(|| {
                    ApiError::InvalidParam("each entry needs a \"command\"".into())
                })?;
                Ok((
                    name.to_string(),
                    c.get("args").cloned().unwrap_or(json!({})),
                ))
            })
            .collect();
    }
    let mut out = Vec::new();
    for (n, line) in t.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let (name, rest) = match line.find(char::is_whitespace) {
            Some(i) => (&line[..i], line[i..].trim()),
            None => (line, ""),
        };
        let args = if rest.is_empty() {
            json!({})
        } else {
            serde_json::from_str(rest).map_err(|e| {
                ApiError::InvalidParam(format!("line {}: the arguments are not JSON: {e}", n + 1))
            })?
        };
        out.push((name.to_string(), args));
    }
    Ok(out)
}

/// `script.run`: runs the commands of a script (`text`, or the file at
/// `path`) in order; stops at the first error and says where.
pub(super) fn run_script(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let text = match (str_opt(args, "text")?, str_opt(args, "path")?) {
        (Some(t), _) => t.to_string(),
        (None, Some(p)) => std::fs::read_to_string(p)
            .map_err(|e| ApiError::State(format!("cannot read {p}: {e}")))?,
        (None, None) => {
            return Err(ApiError::InvalidParam(
                "'text' or 'path': the script".into(),
            ));
        }
    };
    let steps = parse_script(&text)?;
    if steps.is_empty() {
        return Err(ApiError::InvalidParam("the script has no commands".into()));
    }
    let mut results = Vec::with_capacity(steps.len());
    for (i, (name, a)) in steps.iter().enumerate() {
        if name == "script.run" {
            return Err(ApiError::InvalidParam(format!(
                "step {}: a script cannot run scripts",
                i + 1
            )));
        }
        match execute(s, name, a) {
            Ok(v) => results.push(json!({"command": name, "result": v})),
            Err(e) => {
                return Ok(json!({
                    "ok": false,
                    "ran": i,
                    "failed": {"step": i + 1, "command": name, "error": e.to_string()},
                    "results": results,
                }));
            }
        }
    }
    Ok(json!({"ok": true, "ran": steps.len(), "results": results}))
}

/// `inspect.feature_stats`: regeneration time per feature, slowest first.
pub(super) fn feature_stats(s: &mut Session) -> ApiResult<Value> {
    let doc = &s.document;
    let mut rows: Vec<(f64, Value)> = doc
        .features()
        .iter()
        .map(|f| {
            let ms = doc.result(f.id).map_or(0.0, |r| r.elapsed_ms);
            (
                ms,
                json!({
                    "id": f.id.0,
                    "name": f.name,
                    "kind": f.kind_label(),
                    "elapsed_ms": (ms * 100.0).round() / 100.0,
                    "status": format!("{:?}", doc.status(f.id)).to_lowercase(),
                    "suppressed": f.suppressed,
                    "frozen": doc.is_frozen(f.id),
                }),
            )
        })
        .collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let total: f64 = rows.iter().map(|r| r.0).sum();
    Ok(json!({
        "features": rows.into_iter().map(|r| r.1).collect::<Vec<_>>(),
        "total_ms": (total * 100.0).round() / 100.0,
        "frozen": doc.def().frozen,
    }))
}

/// `timeline.freeze`: moves the freeze bar.
pub(super) fn freeze(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let count = if bool_opt(args, "off", false)? {
        None
    } else if let Some(f) = feature_opt(args, "feature")? {
        let i = s
            .document
            .def()
            .index_of(f)
            .ok_or_else(|| ApiError::InvalidParam(format!("no feature {}", f.0)))?;
        Some(i + 1)
    } else if let Some(n) = f64_opt(args, "count")? {
        Some(n.max(0.0) as usize)
    } else {
        return Err(ApiError::InvalidParam(
            "'feature' (freeze up to it), 'count' or 'off'".into(),
        ));
    };
    s.document
        .set_frozen(count)
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    let regen = s.regenerate();
    Ok(json!({"frozen": s.document.def().frozen, "regeneration": regen}))
}
