//! INSPECT analyses (Zebra, Draft, Curvature Map, Isocurve,
//! Curvature Comb, Accessibility, Minimum Radius, Section, Center of Mass,
//! Environment Map) as items of the design's Analysis folder, and
//! Interference. Each creating command stores an analysis and answers with
//! what it shows in numbers (areas by colour, the curvature range, the
//! centre of mass…), so an agent can use an analysis without a screen.
//! The geometry is `cad_brep::analysis`.

use super::*;
use cad_brep::analysis as an;
use cad_doc::analysis::{AnalysisId, AnalysisKind, CurvatureMode, IsoLines};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "inspect.analysis_list" => Ok(list(s)),
        "inspect.analysis_edit" => edit(s, args),
        "inspect.analysis_delete" => {
            let id = analysis_id(args)?;
            s.document.remove_analysis(id)?;
            s.revision += 1;
            Ok(json!({"deleted": id.0}))
        }
        "inspect.analysis_visibility" => {
            let id = analysis_id(args)?;
            if s.document.analysis(id).is_none() {
                return Err(ApiError::InvalidParam(format!("no analysis {}", id.0)));
            }
            let visible = bool_opt(args, "visible", true)?;
            s.document.set_analysis_visible(id, visible);
            s.revision += 1;
            Ok(json!({"analysis": id.0, "visible": visible}))
        }
        "inspect.interference" => interference(s, args),
        _ => create(s, name, args),
    }
}

fn analysis_id(args: &Value) -> ApiResult<AnalysisId> {
    let n = int_req(args, "analysis")?;
    u32::try_from(n)
        .map(AnalysisId)
        .map_err(|_| ApiError::InvalidParam("'analysis' must be an analysis id".into()))
}

/// The bodies argument: given, else the selected bodies, else all (empty).
fn bodies_arg(s: &Session, args: &Value) -> ApiResult<Vec<BodyId>> {
    match get(args, "bodies") {
        Some(Value::Array(a)) => a.iter().map(parse_body_id).collect(),
        Some(_) => Err(ApiError::InvalidParam(
            "'bodies' is a list of body ids".into(),
        )),
        None => Ok(s.selection.bodies_or_owners()),
    }
}

fn unit_dir(v: Vec3, key: &str) -> ApiResult<[f64; 3]> {
    let d = v
        .try_normalize()
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' must not be zero")))?;
    Ok([d.x, d.y, d.z])
}

/// `opacity` is a percentage, 0 to 100 (stored as a fraction). 1 means one
/// percent, not fully opaque: the dialog's slider sends its percent as is.
fn opacity(args: &Value, old: f64) -> ApiResult<f64> {
    match f64_opt(args, "opacity")? {
        None => Ok(old),
        Some(v) if (0.0..=100.0).contains(&v) => Ok(v / 100.0),
        Some(_) => Err(ApiError::InvalidParam(
            "opacity is a percentage from 0 to 100".into(),
        )),
    }
}

/// A body id no body has (an unset Deviation reference).
const NO_BODY: BodyId = BodyId {
    feature: FeatureId(u32::MAX),
    index: u32::MAX,
};

/// The kind a creating command makes, with its defaults.
fn default_kind(name: &str) -> Option<AnalysisKind> {
    Some(match name {
        "inspect.zebra" => AnalysisKind::Zebra {
            horizontal: false,
            repeats: 20,
            opacity: 1.0,
            locked: false,
        },
        "inspect.draft" => AnalysisKind::Draft {
            direction: [0.0, 0.0, 1.0],
            low: -2.0,
            high: 2.0,
            opacity: 1.0,
        },
        "inspect.curvature_map" => AnalysisKind::CurvatureMap {
            mode: CurvatureMode::Gaussian,
            scale: 0.01,
            opacity: 1.0,
        },
        "inspect.isocurve" => AnalysisKind::Isocurve {
            lines: IsoLines::Both,
            count: 8,
        },
        "inspect.curvature_comb" => AnalysisKind::CurvatureComb {
            edges: Vec::new(),
            density: 30,
            scale: 50.0,
        },
        "inspect.accessibility" => AnalysisKind::Accessibility {
            direction: [0.0, 0.0, 1.0],
            both: false,
            opacity: 1.0,
        },
        "inspect.minimum_radius" => AnalysisKind::MinimumRadius {
            radius: 1.0,
            opacity: 1.0,
        },
        "inspect.section" => AnalysisKind::Section {
            origin: [0.0, 0.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            hatch: true,
        },
        "inspect.center_of_mass" => AnalysisKind::CenterOfMass,
        "inspect.deviation" => AnalysisKind::Deviation {
            // Filled in by `create` when 'reference' is not given.
            reference: NO_BODY,
            tolerance: 0.0,
            opacity: 1.0,
        },
        "inspect.environment_map" => AnalysisKind::EnvironmentMap,
        _ => return None,
    })
}

/// Applies the arguments that are present to `kind`.
fn apply_args(s: &Session, kind: &mut AnalysisKind, args: &Value) -> ApiResult<()> {
    match kind {
        AnalysisKind::Zebra {
            horizontal,
            repeats,
            opacity: o,
            locked,
        } => {
            if let Some(d) = str_opt(args, "direction")? {
                *horizontal = match d.to_ascii_lowercase().as_str() {
                    "horizontal" => true,
                    "vertical" => false,
                    other => {
                        return Err(ApiError::InvalidParam(format!(
                            "direction '{other}': vertical or horizontal"
                        )));
                    }
                };
            }
            if let Some(n) = int_opt(args, "repeats")? {
                if !(1..=100).contains(&n) {
                    return Err(ApiError::InvalidParam("repeats: 1 to 100 stripes".into()));
                }
                *repeats = n as u32;
            }
            *o = opacity(args, *o)?;
            if get(args, "locked").is_some() {
                *locked = bool_opt(args, "locked", false)?;
            }
        }
        AnalysisKind::Draft {
            direction,
            low,
            high,
            opacity: o,
        } => {
            if let Some(v) = vec3_opt(args, "direction")? {
                *direction = unit_dir(v, "direction")?;
            }
            if let Some(v) = f64_opt(args, "low")? {
                *low = v;
            }
            if let Some(v) = f64_opt(args, "high")? {
                *high = v;
            }
            if *low > *high || low.abs() > 90.0 || high.abs() > 90.0 {
                return Err(ApiError::InvalidParam(
                    "draft angles: low <= high, both between -90 and 90 degrees".into(),
                ));
            }
            *o = opacity(args, *o)?;
        }
        AnalysisKind::CurvatureMap {
            mode,
            scale,
            opacity: o,
        } => {
            if let Some(m) = str_opt(args, "mode")? {
                *mode = match m.to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
                    "gaussian" => CurvatureMode::Gaussian,
                    "principal_minimum" | "minimum" | "min" => CurvatureMode::PrincipalMinimum,
                    "principal_maximum" | "maximum" | "max" => CurvatureMode::PrincipalMaximum,
                    other => {
                        return Err(ApiError::InvalidParam(format!(
                            "mode '{other}': gaussian, principal_minimum or principal_maximum"
                        )));
                    }
                };
            }
            if let Some(v) = f64_opt(args, "scale")? {
                if !(v > 0.0 && v.is_finite()) {
                    return Err(ApiError::InvalidParam("scale must be positive".into()));
                }
                *scale = v;
            }
            *o = opacity(args, *o)?;
        }
        AnalysisKind::Isocurve { lines, count } => {
            if let Some(l) = str_opt(args, "lines")? {
                *lines = match l.to_ascii_lowercase().as_str() {
                    "both" | "u and v" | "uv" => IsoLines::Both,
                    "u" => IsoLines::U,
                    "v" => IsoLines::V,
                    other => {
                        return Err(ApiError::InvalidParam(format!(
                            "lines '{other}': both, u or v"
                        )));
                    }
                };
            }
            if let Some(n) = int_opt(args, "count")? {
                if !(1..=100).contains(&n) {
                    return Err(ApiError::InvalidParam("count: 1 to 100 lines".into()));
                }
                *count = n as u32;
            }
        }
        AnalysisKind::CurvatureComb {
            edges,
            density,
            scale,
        } => {
            if let Some(v) = get(args, "edges") {
                let list = v.as_array().ok_or_else(|| {
                    ApiError::InvalidParam("'edges' is a list of 'body/name' edges".into())
                })?;
                let mut out = Vec::new();
                for e in list {
                    let (b, n) = sketch_project::parse_topo_ref(e)?;
                    let body = s.document.body(b).ok_or_else(|| {
                        ApiError::InvalidParam(format!("no body {}", body_id_to_string(b)))
                    })?;
                    if body.edge_by_name(n).is_none() {
                        return Err(ApiError::InvalidParam(format!(
                            "the body has no edge {}",
                            name_to_string(n)
                        )));
                    }
                    out.push(format!("{}/{}", body_id_to_string(b), name_to_string(n)));
                }
                *edges = out;
            }
            if let Some(n) = int_opt(args, "density")? {
                if !(2..=100).contains(&n) {
                    return Err(ApiError::InvalidParam("density: 2 to 100 teeth".into()));
                }
                *density = n as u32;
            }
            if let Some(v) = f64_opt(args, "scale")? {
                if !(v > 0.0 && v.is_finite()) {
                    return Err(ApiError::InvalidParam("scale must be positive".into()));
                }
                *scale = v;
            }
        }
        AnalysisKind::Accessibility {
            direction,
            both,
            opacity: o,
        } => {
            if let Some(v) = vec3_opt(args, "direction")? {
                *direction = unit_dir(v, "direction")?;
            }
            if get(args, "both").is_some() {
                *both = bool_opt(args, "both", false)?;
            }
            *o = opacity(args, *o)?;
        }
        AnalysisKind::MinimumRadius { radius, opacity: o } => {
            if let Some(v) = f64_opt(args, "radius")? {
                if !(v > 0.0 && v.is_finite()) {
                    return Err(ApiError::InvalidParam("radius must be positive".into()));
                }
                *radius = v;
            }
            *o = opacity(args, *o)?;
        }
        AnalysisKind::Section {
            origin,
            normal,
            hatch,
        } => {
            if let Some(p) = str_opt(args, "plane")? {
                let n = match p.to_ascii_uppercase().as_str() {
                    "XY" => [0.0, 0.0, 1.0],
                    "XZ" | "ZX" => [0.0, 1.0, 0.0],
                    "YZ" => [1.0, 0.0, 0.0],
                    other => {
                        return Err(ApiError::InvalidParam(format!(
                            "plane '{other}': XY, XZ (or ZX) or YZ (or give origin and normal)"
                        )));
                    }
                };
                *normal = n;
                *origin = [0.0; 3];
            }
            if let Some(v) = vec3_opt(args, "origin")? {
                *origin = [v.x, v.y, v.z];
            }
            if let Some(v) = vec3_opt(args, "normal")? {
                *normal = unit_dir(v, "normal")?;
            }
            if let Some(d) = f64_opt(args, "offset")? {
                for k in 0..3 {
                    origin[k] += normal[k] * d;
                }
            }
            if get(args, "flip").is_some() && bool_opt(args, "flip", false)? {
                for v in normal.iter_mut() {
                    *v = -*v;
                }
            }
            if get(args, "hatch").is_some() {
                *hatch = bool_opt(args, "hatch", true)?;
            }
        }
        AnalysisKind::Deviation {
            reference,
            tolerance,
            opacity: o,
        } => {
            if get(args, "reference").is_some() {
                let r = body_req(args, "reference")?;
                if s.document.body(r).is_none() {
                    return Err(ApiError::InvalidParam(format!(
                        "no body {}",
                        body_id_to_string(r)
                    )));
                }
                *reference = r;
            }
            if let Some(t) = f64_opt(args, "tolerance")? {
                if !(t > 0.0 && t.is_finite()) {
                    return Err(ApiError::InvalidParam(
                        "tolerance must be a positive length".into(),
                    ));
                }
                *tolerance = t;
            }
            *o = opacity(args, *o)?;
        }
        AnalysisKind::CenterOfMass | AnalysisKind::EnvironmentMap => {}
    }
    Ok(())
}

/// Fills a Deviation analysis' defaults: the first mesh body as the
/// reference and 0.1 % of its size as the tolerance.
fn deviation_defaults(s: &Session, kind: &mut AnalysisKind) -> ApiResult<()> {
    if let AnalysisKind::Deviation {
        reference,
        tolerance,
        ..
    } = kind
    {
        if *reference == NO_BODY {
            *reference = s
                .document
                .bodies()
                .iter()
                .find(|(_, b)| b.is_mesh())
                .map(|(id, _)| *id)
                .ok_or_else(|| {
                    ApiError::InvalidParam(
                        "pass 'reference': the body to measure from (there is no mesh body)".into(),
                    )
                })?;
        }
        if *tolerance <= 0.0 {
            let b = s.document.body(*reference).ok_or_else(|| {
                ApiError::InvalidParam(format!("no body {}", body_id_to_string(*reference)))
            })?;
            *tolerance = match &b.mesh {
                Some(m) => cad_model::deviation_tolerance(m),
                None => {
                    let bb = cad_brep::tessellate(b, &analysis_tol()).bbox;
                    ((bb.max - bb.min).length() * 1e-3).max(1e-6)
                }
            };
        }
    }
    Ok(())
}

fn create(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let mut kind = default_kind(name).ok_or_else(|| ApiError::UnknownCommand(name.into()))?;
    apply_args(s, &mut kind, args)?;
    if let AnalysisKind::CurvatureComb { edges, .. } = &kind
        && edges.is_empty()
    {
        // The selected edges.
        let picked: Vec<String> = s
            .selection
            .edges
            .iter()
            .map(|e| format!("{}/{}", body_id_to_string(e.body), name_to_string(e.name)))
            .collect();
        if picked.is_empty() {
            return Err(ApiError::InvalidParam(
                "select edges first (or pass 'edges')".into(),
            ));
        }
        kind = match kind {
            AnalysisKind::CurvatureComb { density, scale, .. } => AnalysisKind::CurvatureComb {
                edges: picked,
                density,
                scale,
            },
            k => k,
        };
    }
    deviation_defaults(s, &mut kind)?;
    let bodies = bodies_arg(s, args)?;
    for b in &bodies {
        if s.document.body(*b).is_none() {
            return Err(ApiError::InvalidParam(format!(
                "no body {}",
                body_id_to_string(*b)
            )));
        }
    }
    if s.document.bodies().is_empty() {
        return Err(ApiError::State("there are no bodies to analyse".into()));
    }
    let id = s.document.add_analysis(kind, bodies);
    s.revision += 1;
    let a = s.document.analysis(id).cloned().expect("just added");
    let mut out = json!({"analysis": id.0, "name": a.name});
    if let Value::Object(m) = summary(s, &a)
        && let Value::Object(o) = &mut out
    {
        o.extend(m);
    }
    Ok(out)
}

fn edit(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = analysis_id(args)?;
    let mut a = s
        .document
        .analysis(id)
        .cloned()
        .ok_or_else(|| ApiError::InvalidParam(format!("no analysis {}", id.0)))?;
    apply_args(s, &mut a.kind, args)?;
    if get(args, "bodies").is_some() {
        a.bodies = bodies_arg(s, args)?;
    }
    let (kind, bodies) = (a.kind.clone(), a.bodies.clone());
    s.document.edit_analysis(id, |x| {
        x.kind = kind;
        x.bodies = bodies;
    })?;
    s.revision += 1;
    let mut out = json!({"analysis": id.0, "name": a.name});
    if let Value::Object(m) = summary(s, &a)
        && let Value::Object(o) = &mut out
    {
        o.extend(m);
    }
    Ok(out)
}

fn list(s: &Session) -> Value {
    let items: Vec<Value> = s
        .document
        .analyses()
        .iter()
        .map(|a| {
            json!({
                "analysis": a.id.0,
                "name": a.name,
                "kind": a.kind.title(),
                "visible": a.visible,
                "bodies": a.bodies.iter().map(|b| body_id_to_string(*b)).collect::<Vec<_>>(),
                "settings": serde_json::to_value(&a.kind).unwrap_or(Value::Null),
            })
        })
        .collect();
    json!({"analyses": items})
}

/// Tessellation fine enough for analysis numbers.
fn analysis_tol() -> cad_geom::TessTol {
    cad_geom::TessTol {
        chord: 0.02,
        angle: 6f64.to_radians(),
        max_len: 0.0,
    }
}

/// The bodies an analysis covers.
fn covered(s: &Session, a: &cad_doc::Analysis) -> Vec<(BodyId, std::sync::Arc<cad_brep::Body>)> {
    s.document
        .bodies()
        .iter()
        .filter(|(id, _)| a.covers(**id) && !s.document.is_body_hidden(**id))
        .map(|(id, b)| (*id, b.clone()))
        .collect()
}

/// The bodies' meshes, tessellated in parallel.
fn tess_all(
    bodies: &[(BodyId, std::sync::Arc<cad_brep::Body>)],
    tol: &cad_geom::TessTol,
) -> Vec<cad_brep::BodyMesh> {
    let refs: Vec<&cad_brep::Body> = bodies.iter().map(|(_, b)| &**b).collect();
    cad_brep::tess::tessellate_all(&refs, tol)
}

/// Areas of triangles by the class of their vertices' mean value.
fn area_by<F: Fn(f64) -> usize>(
    mesh: &cad_brep::BodyMesh,
    values: &[Vec<f64>],
    classes: usize,
    f: F,
) -> Vec<f64> {
    let mut out = vec![0.0; classes];
    for (fm, vals) in mesh.faces.iter().zip(values) {
        for t in fm.indices.as_chunks::<3>().0 {
            let p = [0, 1, 2].map(|k| fm.positions[t[k] as usize]);
            let area = 0.5 * (p[1] - p[0]).cross(p[2] - p[0]).length();
            let v = t.iter().map(|&i| vals[i as usize]).sum::<f64>() / 3.0;
            out[f(v).min(classes - 1)] += area;
        }
    }
    out
}

/// What an analysis shows, in numbers.
pub(super) fn summary(s: &Session, a: &cad_doc::Analysis) -> Value {
    let tol = analysis_tol();
    let bodies = covered(s, a);
    match &a.kind {
        AnalysisKind::Draft {
            direction,
            low,
            high,
            ..
        } => {
            let dir = Vec3::from_array(*direction);
            let mut areas = [0.0; 3];
            let meshes = tess_all(&bodies, &tol);
            for (_, m) in bodies.iter().zip(&meshes) {
                let d = an::draft_angles(m, dir);
                let r = area_by(m, &d, 3, |v| {
                    if v >= *high {
                        0
                    } else if v <= *low {
                        2
                    } else {
                        1
                    }
                });
                for k in 0..3 {
                    areas[k] += r[k];
                }
            }
            json!({"positive_draft_area": areas[0], "insufficient_draft_area": areas[1], "negative_draft_area": areas[2]})
        }
        AnalysisKind::CurvatureMap { .. } | AnalysisKind::MinimumRadius { .. } => {
            let (mut kmin, mut kmax, mut gmin, mut gmax) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
            let mut tight_area = 0.0;
            let mut smallest_concave = f64::MAX;
            let meshes = tess_all(&bodies, &tol);
            for ((_, b), m) in bodies.iter().zip(&meshes) {
                let k = an::curvatures(b, m);
                for (lo, hi) in k.iter().flatten() {
                    kmin = kmin.min(*lo);
                    kmax = kmax.max(*hi);
                    gmin = gmin.min(lo * hi);
                    gmax = gmax.max(lo * hi);
                    if *lo < -1e-9 {
                        smallest_concave = smallest_concave.min(-1.0 / lo);
                    }
                }
                if let AnalysisKind::MinimumRadius { radius, .. } = &a.kind {
                    let lows: Vec<Vec<f64>> =
                        k.iter().map(|f| f.iter().map(|x| x.0).collect()).collect();
                    tight_area += area_by(m, &lows, 2, |v| usize::from(v < -1.0 / radius))[1];
                }
            }
            let finite = |v: f64| {
                if v.is_finite() && v.abs() < f64::MAX / 2.0 {
                    json!(v)
                } else {
                    Value::Null
                }
            };
            json!({
                "min_curvature": finite(kmin),
                "max_curvature": finite(kmax),
                "min_gaussian": finite(gmin),
                "max_gaussian": finite(gmax),
                "smallest_concave_radius": finite(smallest_concave),
                "area_tighter_than_radius": tight_area,
            })
        }
        AnalysisKind::Accessibility {
            direction, both, ..
        } => {
            let dir = Vec3::from_array(*direction);
            let (mut reach, mut total) = (0.0, 0.0);
            let meshes = tess_all(&bodies, &tol);
            for (_, m) in bodies.iter().zip(&meshes) {
                let mut ok = an::accessible(m, dir);
                if *both {
                    let back = an::accessible(m, -dir);
                    for (f, g) in ok.iter_mut().zip(back) {
                        for (x, y) in f.iter_mut().zip(g) {
                            *x |= y;
                        }
                    }
                }
                let vals: Vec<Vec<f64>> = ok
                    .iter()
                    .map(|f| f.iter().map(|x| f64::from(u8::from(*x))).collect())
                    .collect();
                let r = area_by(m, &vals, 2, |v| usize::from(v > 0.99));
                reach += r[1];
                total += r[0] + r[1];
            }
            json!({"reachable_area": reach, "unreachable_area": total - reach})
        }
        AnalysisKind::CenterOfMass => {
            let (mut vol, mut moment) = (0.0, Vec3::ZERO);
            let meshes = tess_all(&bodies, &tol);
            for (_, m) in bodies.iter().zip(&meshes) {
                let p = cad_brep::mass_props(m);
                vol += p.volume;
                moment += p.centroid * p.volume;
            }
            if vol.abs() <= f64::MIN_POSITIVE {
                return json!({"center_of_mass": Value::Null});
            }
            let c = moment / vol;
            json!({"center_of_mass": [c.x, c.y, c.z], "volume": vol})
        }
        AnalysisKind::CurvatureComb { edges, .. } => {
            let mut out = Vec::new();
            for e in edges {
                let Ok((bid, name)) = sketch_project::parse_topo_ref(&json!(e)) else {
                    continue;
                };
                let Some(b) = s.document.body(bid) else {
                    continue;
                };
                let Some(eid) = b.edge_by_name(name) else {
                    continue;
                };
                if let Some(c) = an::edge_comb(b, eid, 64, 1.0) {
                    out.push(json!({"edge": e, "max_curvature": c.max_curvature}));
                }
            }
            json!({"edges": out})
        }
        AnalysisKind::Deviation {
            reference,
            tolerance,
            ..
        } => {
            let Some(r) = s.document.body(*reference).cloned() else {
                return json!({"error": "the reference body no longer exists"});
            };
            let near_ref = cad_model::proximity_of(&r);
            let others: Vec<_> = bodies.iter().filter(|(id, _)| id != reference).collect();
            // The covered bodies' points against the reference, and the
            // reference's points against all the covered bodies together.
            let (mut pts, mut tris) = (Vec::new(), Vec::new());
            for (_, b) in &others {
                let m = cad_brep::tessellate(b, &tol);
                for f in &m.faces {
                    let base = pts.len() as u32;
                    pts.extend_from_slice(&f.positions);
                    tris.extend(
                        f.indices
                            .as_chunks::<3>()
                            .0
                            .iter()
                            .map(|t| t.map(|i| i + base)),
                    );
                }
            }
            let to_ref = near_ref.distances(&pts);
            let rp: Vec<Vec3> = match &r.mesh {
                Some(rm) => (0..rm.vertex_count() as u32).map(|i| rm.point(i)).collect(),
                None => cad_brep::tessellate(&r, &tol)
                    .faces
                    .iter()
                    .flat_map(|f| f.positions.iter().copied())
                    .collect(),
            };
            let from_ref = if tris.is_empty() {
                Vec::new()
            } else {
                cad_mesh::Proximity::from_triangles(&pts, &tris).distances(&rp)
            };
            let stats = |d: &[f64]| {
                let x = cad_mesh::Deviation::of(d, *tolerance);
                json!({"max": x.max, "mean": x.mean, "rms": x.rms, "within": x.within, "points": x.points})
            };
            json!({
                "reference": body_id_to_string(*reference),
                "tolerance": tolerance,
                "bodies_from_reference": stats(&to_ref),
                "reference_from_bodies": stats(&from_ref),
            })
        }
        AnalysisKind::Section { origin, normal, .. } => {
            let plane = cad_math::Plane::new(Vec3::from_array(*origin), Vec3::from_array(*normal));
            let mut area = 0.0;
            let meshes = tess_all(&bodies, &tol);
            for (_, m) in bodies.iter().zip(&meshes) {
                let loops = an::mesh_section(m, &plane);
                area += an::section_cap(&loops, &plane)
                    .iter()
                    .map(|t| 0.5 * (t[1] - t[0]).cross(t[2] - t[0]).length())
                    .sum::<f64>();
            }
            json!({"section_area": area})
        }
        _ => json!({}),
    }
}

/// Interference: every pair of the bodies that overlap, with the volume
/// they share (`cad_model::interference`). Without `bodies` and with fewer
/// than two selected, every visible body is checked.
fn interference(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let explicit = get(args, "bodies").is_some();
    let mut ids = bodies_arg(s, args)?;
    if ids.len() < 2 && !explicit {
        ids = s
            .document
            .bodies()
            .keys()
            .copied()
            .filter(|b| !s.document.is_body_hidden(*b))
            .collect();
    }
    // A body listed twice is one body.
    let mut seen = std::collections::HashSet::new();
    ids.retain(|b| seen.insert(*b));
    if ids.len() < 2 {
        return Err(ApiError::InvalidParam(
            "Interference needs two or more bodies".into(),
        ));
    }
    let bodies: Vec<std::sync::Arc<cad_brep::Body>> = ids
        .iter()
        .map(|id| {
            s.document.body(*id).cloned().ok_or_else(|| {
                ApiError::InvalidParam(format!("no body {}", body_id_to_string(*id)))
            })
        })
        .collect::<ApiResult<_>>()?;
    let refs: Vec<&cad_brep::Body> = bodies.iter().map(|b| &**b).collect();
    let opts = cad_model::interference::Options {
        tess: analysis_tol(),
        include_touching: bool_opt(args, "coincident", false)?,
        ..Default::default()
    };
    let report = cad_model::interference::interference(&refs, &opts);
    let pair = |a: usize, b: usize| json!([body_id_to_string(ids[a]), body_id_to_string(ids[b])]);
    let groups: Vec<Value> = report
        .groups
        .iter()
        .map(|g| {
            let mut o = json!({"bodies": pair(g.a, g.b), "volume": g.volume});
            if g.touching {
                o["coincident"] = json!(true);
            }
            o
        })
        .collect();
    let failed: Vec<Value> = report
        .failed
        .iter()
        .map(|f| json!({"bodies": pair(f.a, f.b), "error": f.reason}))
        .collect();
    let mut message = if groups.is_empty() {
        "No interferences detected.".to_string()
    } else {
        "Interference found.".to_string()
    };
    if !failed.is_empty() {
        message = format!(
            "{} {} pair(s) could not be checked.",
            if groups.is_empty() {
                "Not checked:"
            } else {
                &message
            },
            failed.len()
        );
    }
    Ok(json!({
        "interferences": groups,
        "failed": failed,
        "bodies": ids.iter().map(|b| body_id_to_string(*b)).collect::<Vec<_>>(),
        "coincident": opts.include_touching,
        "pairs_checked": report.candidates,
        "message": message,
    }))
}
