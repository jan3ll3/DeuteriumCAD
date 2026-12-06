//! Design variants and dependencies: configurations (named sets of
//! parameter values and suppressed features), sensors (measured quantities
//! watched against a limit) and the parents and children of a feature.

use super::*;
use cad_doc::{Sensor, SensorQuantity};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "config.create" => {
            let n = str_req(args, "name")?;
            s.document
                .capture_configuration(n)
                .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
            Ok(list(s))
        }
        "config.list" => Ok(list(s)),
        "config.activate" => {
            let n = str_req(args, "name")?.to_string();
            s.document
                .activate_configuration(&n)
                .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
            let regen = s.regenerate();
            Ok(json!({"active": n, "regeneration": regen, "sensors": sensors_json(s)}))
        }
        "config.set" => {
            let n = str_req(args, "name")?.to_string();
            let p = str_req(args, "parameter")?.to_string();
            let e = expr_req(args, "expression")?;
            if !s.document.def().parameters.items.contains_key(&p) {
                return Err(ApiError::InvalidParam(format!("no user parameter '{p}'")));
            }
            cad_doc::expr::Expr::parse(&e)
                .map_err(|err| ApiError::InvalidParam(err.to_string()))?;
            let mut found = false;
            s.document.edit_configurations(|cs| {
                if let Some(c) = cs.iter_mut().find(|c| c.name == n) {
                    c.parameters.insert(p.clone(), e.clone());
                    found = true;
                }
            });
            if !found {
                return Err(ApiError::InvalidParam(format!("no configuration '{n}'")));
            }
            Ok(list(s))
        }
        "config.suppress" => {
            let n = str_req(args, "name")?.to_string();
            let f = feature_req(args, "feature")?;
            let on = bool_opt(args, "suppressed", true)?;
            let mut found = false;
            s.document.edit_configurations(|cs| {
                if let Some(c) = cs.iter_mut().find(|c| c.name == n) {
                    c.suppressed.retain(|x| *x != f);
                    if on {
                        c.suppressed.push(f);
                    }
                    found = true;
                }
            });
            if !found {
                return Err(ApiError::InvalidParam(format!("no configuration '{n}'")));
            }
            Ok(list(s))
        }
        "config.delete" => {
            let n = str_req(args, "name")?.to_string();
            s.document
                .edit_configurations(|cs| cs.retain(|c| c.name != n));
            Ok(list(s))
        }
        "config.table" => Ok(json!({"csv": table_csv(s)})),
        "config.import" => import(s, args),
        "config.export" => export_all(s, args),
        "sensor.add" => sensor_add(s, args),
        "sensor.list" => Ok(json!({"sensors": sensors_json(s)})),
        "sensor.delete" => {
            let n = str_req(args, "name")?.to_string();
            if !s.document.def().sensors.iter().any(|x| x.name == n) {
                return Err(ApiError::InvalidParam(format!("no sensor '{n}'")));
            }
            s.document.edit_sensors(|v| v.retain(|x| x.name != n));
            Ok(json!({"sensors": sensors_json(s)}))
        }
        "feature.dependencies" => {
            let id = feature_req(args, "id")?;
            if s.document.feature(id).is_none() {
                return Err(ApiError::InvalidParam(format!("no feature {}", id.0)));
            }
            let row = |(f, why): (FeatureId, &str)| {
                json!({
                    "id": f.0,
                    "name": s.document.feature(f).map(|f| f.name.clone()).unwrap_or_default(),
                    "why": why,
                })
            };
            let parents: Vec<Value> = s
                .document
                .feature_parents(id)
                .into_iter()
                .map(row)
                .collect();
            let children: Vec<Value> = s
                .document
                .feature_children(id)
                .into_iter()
                .map(row)
                .collect();
            Ok(json!({"id": id.0, "parents": parents, "children": children}))
        }
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

// ----- configurations -----

fn list(s: &Session) -> Value {
    let d = s.document.def();
    let params: Vec<&String> = d.parameters.items.keys().collect();
    let cs: Vec<Value> = d
        .configurations
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "parameters": c.parameters,
                "suppressed": c.suppressed.iter().map(|f| f.0).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({"configurations": cs, "active": d.active_configuration, "parameters": params})
}

/// The configurations as CSV: a name column, a column per user parameter
/// and `suppressed` (feature ids separated by `;`).
fn table_csv(s: &Session) -> String {
    let d = s.document.def();
    let params: Vec<&String> = d.parameters.items.keys().collect();
    let quote = |t: &str| {
        if t.contains([',', '"', '\n']) {
            format!("\"{}\"", t.replace('"', "\"\""))
        } else {
            t.to_string()
        }
    };
    let mut out = String::from("name");
    for p in &params {
        out.push(',');
        out.push_str(&quote(p));
    }
    out.push_str(",suppressed\n");
    for c in &d.configurations {
        out.push_str(&quote(&c.name));
        for p in &params {
            out.push(',');
            let e = c
                .parameters
                .get(*p)
                .cloned()
                .or_else(|| d.parameters.items.get(*p).map(|x| x.expression.clone()))
                .unwrap_or_default();
            out.push_str(&quote(&e));
        }
        out.push(',');
        out.push_str(
            &c.suppressed
                .iter()
                .map(|f| f.0.to_string())
                .collect::<Vec<_>>()
                .join(";"),
        );
        out.push('\n');
    }
    out
}

/// Splits one CSV line (quotes allowed).
fn csv_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut cur)),
            (c, _) => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|f| f.trim().to_string()).collect()
}

/// `config.import`: configurations from a CSV table (`csv` text or `path`).
fn import(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let text = match (str_opt(args, "csv")?, str_opt(args, "path")?) {
        (Some(t), _) => t.to_string(),
        (None, Some(p)) => std::fs::read_to_string(p)
            .map_err(|e| ApiError::InvalidParam(format!("cannot read '{p}': {e}")))?,
        _ => return Err(ApiError::InvalidParam("'csv' text or 'path'".into())),
    };
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = csv_fields(
        lines
            .next()
            .ok_or_else(|| ApiError::InvalidParam("empty table".into()))?,
    );
    if header.first().map(|h| h.to_ascii_lowercase()) != Some("name".into()) {
        return Err(ApiError::InvalidParam(
            "the first column must be 'name'".into(),
        ));
    }
    let known = &s.document.def().parameters.items;
    for h in &header[1..] {
        if h != "suppressed" && !known.contains_key(h) {
            return Err(ApiError::InvalidParam(format!("no user parameter '{h}'")));
        }
    }
    let mut rows: Vec<cad_doc::Configuration> = Vec::new();
    for line in lines {
        let f = csv_fields(line);
        let mut c = cad_doc::Configuration {
            name: f.first().cloned().unwrap_or_default(),
            ..Default::default()
        };
        if c.name.is_empty() {
            continue;
        }
        for (h, v) in header.iter().zip(&f).skip(1) {
            if h == "suppressed" {
                c.suppressed = v
                    .split(';')
                    .filter_map(|x| x.trim().parse::<u32>().ok())
                    .map(FeatureId)
                    .collect();
            } else if !v.is_empty() {
                cad_doc::expr::Expr::parse(v)
                    .map_err(|e| ApiError::InvalidParam(format!("{}: '{v}': {e}", c.name)))?;
                c.parameters.insert(h.clone(), v.clone());
            }
        }
        rows.push(c);
    }
    s.document.edit_configurations(|cs| {
        for r in rows {
            match cs.iter_mut().find(|c| c.name == r.name) {
                Some(c) => *c = r,
                None => cs.push(r),
            }
        }
    });
    Ok(list(s))
}

/// `config.export`: every configuration exported to `directory` as
/// `<name>.<format>`; the design is left as it was.
fn export_all(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let dir = std::path::PathBuf::from(str_req(args, "directory")?);
    let fmt = str_opt(args, "format")?
        .unwrap_or("step")
        .to_ascii_lowercase();
    if !["step", "stp", "stl", "obj", "3mf"].contains(&fmt.as_str()) {
        return Err(ApiError::InvalidParam(format!("unknown format '{fmt}'")));
    }
    let names: Vec<String> = s
        .document
        .def()
        .configurations
        .iter()
        .map(|c| c.name.clone())
        .collect();
    if names.is_empty() {
        return Err(ApiError::State("there are no configurations".into()));
    }
    std::fs::create_dir_all(&dir)
        .map_err(|e| ApiError::InvalidParam(format!("cannot make '{}': {e}", dir.display())))?;
    let depth = s.document.undo_depth();
    let mut files = Vec::new();
    let mut failed = Vec::new();
    for n in &names {
        let _ = s.document.activate_configuration(n);
        s.regenerate();
        let safe: String = n
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = dir.join(format!("{safe}.{fmt}"));
        match execute(s, "io.export", &json!({"path": path.display().to_string()})) {
            Ok(_) => files.push(path.display().to_string()),
            Err(e) => failed.push(format!("{n}: {e}")),
        }
    }
    s.document.rollback_to(depth);
    s.regenerate();
    Ok(json!({"files": files, "failed": failed}))
}

// ----- sensors -----

fn sensor_add(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let bodies = bodies_or_selection(s, args, "bodies")?;
    for b in &bodies {
        if s.document.body(*b).is_none() {
            return Err(ApiError::InvalidParam(format!(
                "no body {}",
                body_id_to_string(*b)
            )));
        }
    }
    let (min, max) = (f64_opt(args, "min")?, f64_opt(args, "max")?);
    if let (Some(lo), Some(hi)) = (min, max)
        && lo > hi
    {
        return Err(ApiError::InvalidParam(format!(
            "the limits are the wrong way round: min {lo} is above max {hi}"
        )));
    }
    let q = str_opt(args, "quantity")?.unwrap_or("mass");
    let quantity = match q {
        "mass" => SensorQuantity::Mass(BodyRef(bodies[0])),
        "volume" => SensorQuantity::Volume(BodyRef(bodies[0])),
        "area" => SensorQuantity::Area(BodyRef(bodies[0])),
        "distance" => {
            let [a, b, ..] = bodies.as_slice() else {
                return Err(ApiError::InvalidParam(
                    "a distance sensor needs two bodies".into(),
                ));
            };
            SensorQuantity::Distance(BodyRef(*a), BodyRef(*b))
        }
        other => {
            return Err(ApiError::InvalidParam(format!(
                "unknown quantity '{other}' (mass | volume | area | distance)"
            )));
        }
    };
    let name = match str_opt(args, "name")? {
        Some(n) => n.to_string(),
        None => {
            let base = match q {
                "mass" => "Mass",
                "volume" => "Volume",
                "area" => "Area",
                _ => "Distance",
            };
            let mut k = 1;
            while s
                .document
                .def()
                .sensors
                .iter()
                .any(|x| x.name == format!("{base}{k}"))
            {
                k += 1;
            }
            format!("{base}{k}")
        }
    };
    let sensor = Sensor {
        name: name.clone(),
        quantity,
        min,
        max,
    };
    s.document.edit_sensors(|v| {
        v.retain(|x| x.name != name);
        v.push(sensor);
    });
    Ok(json!({"sensors": sensors_json(s)}))
}

/// Every sensor's value now and whether it is out of its limits.
pub(super) fn sensors_json(s: &Session) -> Vec<Value> {
    let doc = &s.document;
    // Each body watched is tessellated once, all of them in parallel (a
    // sensor on a torus used to cost the tessellation of the torus, once per
    // sensor, every time the list was asked for).
    let mut watched: Vec<BodyId> = Vec::new();
    for x in &doc.def().sensors {
        let (a, b) = match &x.quantity {
            SensorQuantity::Mass(b) | SensorQuantity::Volume(b) | SensorQuantity::Area(b) => {
                (b.0, None)
            }
            SensorQuantity::Distance(a, b) => (a.0, Some(b.0)),
        };
        for id in std::iter::once(a).chain(b) {
            if !watched.contains(&id) && doc.body(id).is_some() {
                watched.push(id);
            }
        }
    }
    let bodies: Vec<&cad_brep::Body> = watched
        .iter()
        .filter_map(|id| doc.body(*id).map(|b| &**b))
        .collect();
    let meshes: std::collections::HashMap<BodyId, cad_brep::BodyMesh> = watched
        .iter()
        .copied()
        .zip(cad_brep::tess::tessellate_all(&bodies, &s.tess))
        .collect();
    let props = |b: &BodyRef| meshes.get(&b.0).map(cad_brep::mass_props);
    doc.def()
        .sensors
        .iter()
        .map(|x| {
            let (value, unit) = match &x.quantity {
                SensorQuantity::Mass(b) => (
                    props(b).map(|p| doc.body_material(b.0).mass_g(p.volume)),
                    "g",
                ),
                SensorQuantity::Volume(b) => (props(b).map(|p| p.volume), "mm³"),
                SensorQuantity::Area(b) => (props(b).map(|p| p.area), "mm²"),
                SensorQuantity::Distance(a, b) => {
                    let shape = |r: &BodyRef| {
                        meshes.get(&r.0).map(|m| {
                            let mut sh = cad_brep::measure::Shape::default();
                            for f in &m.faces {
                                sh.add_mesh(f);
                            }
                            sh
                        })
                    };
                    let d = match (shape(a), shape(b)) {
                        (Some(x), Some(y)) => {
                            cad_brep::measure::min_distance(&x, &y).map(|c| c.distance)
                        }
                        _ => None,
                    };
                    (d, "mm")
                }
            };
            let alert =
                value.is_some_and(|v| x.min.is_some_and(|m| v < m) || x.max.is_some_and(|m| v > m));
            json!({
                "name": x.name,
                "value": value.map(|v| (v * 1e4).round() / 1e4),
                "unit": unit,
                "min": x.min,
                "max": x.max,
                "alert": alert,
                "missing": value.is_none(),
            })
        })
        .collect()
}
