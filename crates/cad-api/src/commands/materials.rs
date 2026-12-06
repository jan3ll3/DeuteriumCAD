//! Physical materials and appearances (MODIFY > Physical Material
//! and Appearance): the library, assignment to bodies, materials defined in
//! the design. Mass follows the material in `body.info`.

use super::*;
use cad_doc::material::{self, Appearance, Material};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "material.list" => Ok(list(s, str_opt(args, "category")?)),
        "material.assign" => {
            let bodies = bodies_or_selection(s, args, "bodies")?;
            let key = match get(args, "material") {
                None | Some(Value::Null) => None,
                Some(Value::String(k)) if k.trim().is_empty() || k.trim() == "default" => None,
                Some(Value::String(k)) => {
                    let m = s.document.find_material(k).ok_or_else(|| {
                        ApiError::InvalidParam(format!(
                            "no material '{k}'{} (material.list lists them)",
                            did_you_mean(s, k, false)
                        ))
                    })?;
                    Some(m.key)
                }
                Some(_) => {
                    return Err(ApiError::InvalidParam(
                        "'material' is a material key or name".into(),
                    ));
                }
            };
            check_bodies(s, &bodies)?;
            s.document.set_body_material(&bodies, key.as_deref());
            s.revision += 1;
            Ok(json!({
                "bodies": bodies.iter().map(|b| body_id_to_string(*b)).collect::<Vec<_>>(),
                "material": s.document.body_material(bodies[0]).name,
            }))
        }
        "material.appearance" => {
            let bodies = bodies_or_selection(s, args, "bodies")?;
            let key = match get(args, "appearance") {
                None | Some(Value::Null) => None,
                Some(Value::String(k)) if k.trim().is_empty() || k.trim() == "default" => None,
                Some(Value::String(k)) => Some(appearance_key(s, k)?),
                Some(_) => {
                    return Err(ApiError::InvalidParam(
                        "'appearance' is an appearance key or name".into(),
                    ));
                }
            };
            check_bodies(s, &bodies)?;
            s.document.set_body_appearance(&bodies, key.as_deref());
            s.revision += 1;
            Ok(json!({
                "bodies": bodies.iter().map(|b| body_id_to_string(*b)).collect::<Vec<_>>(),
                "appearance": key,
            }))
        }
        "material.define" => define(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

fn check_bodies(s: &Session, bodies: &[BodyId]) -> ApiResult<()> {
    for b in bodies {
        if s.document.body(*b).is_none() {
            return Err(ApiError::State(format!(
                "body {} does not exist",
                body_id_to_string(*b)
            )));
        }
    }
    Ok(())
}

/// The key of an appearance given by key or name: a paint, a material of
/// the design or of the library.
fn appearance_key(s: &Session, k: &str) -> ApiResult<String> {
    let k = k.trim();
    if let Some((key, _, _)) = material::paints()
        .iter()
        .find(|(key, name, _)| *key == k || name.eq_ignore_ascii_case(k))
    {
        return Ok(key.to_string());
    }
    s.document.find_material(k).map(|m| m.key).ok_or_else(|| {
        ApiError::InvalidParam(format!(
            "no appearance '{k}'{} (material.list lists them)",
            did_you_mean(s, k, true)
        ))
    })
}

/// ": did you mean …?" with the keys whose key or name contains `k`
/// (case-insensitive) or has a word a typo away from it (one edit for up
/// to seven letters, two for longer), the paints too for an appearance,
/// each key once; empty when none do.
fn did_you_mean(s: &Session, k: &str, paints: bool) -> String {
    let needle = k.trim().to_lowercase().replace(' ', "_");
    if needle.is_empty() {
        return String::new();
    }
    // A typo is a word (or the whole key) one or two edits away.
    let allowed = match needle.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    let close = |text: &str| {
        let text = text.to_lowercase().replace(' ', "_");
        text.contains(&needle)
            || (allowed > 0
                && std::iter::once(text.as_str())
                    .chain(text.split(['_', '-']))
                    .any(|w| edit_distance(w, &needle) <= allowed))
    };
    let hit = |key: &str, name: &str| close(key) || close(name);
    let mut keys: Vec<String> = s
        .document
        .custom_materials()
        .iter()
        .chain(material::library())
        .filter(|m| hit(&m.key, &m.name))
        .map(|m| m.key.clone())
        .collect();
    if paints {
        keys.extend(
            material::paints()
                .iter()
                .filter(|(key, name, _)| hit(key, name))
                .map(|(key, _, _)| key.to_string()),
        );
    }
    // Each key once, in order (a custom material may share a library key).
    let mut seen = std::collections::HashSet::new();
    keys.retain(|k| seen.insert(k.clone()));
    if keys.is_empty() {
        String::new()
    } else {
        format!(": did you mean {}?", keys.join(", "))
    }
}

/// The Levenshtein distance between two strings (by characters).
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (prev + usize::from(ca != *cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

fn appearance_json(a: &Appearance) -> Value {
    json!({
        "color": a.color,
        "metallic": a.metallic,
        "roughness": a.roughness,
        "opacity": a.opacity,
    })
}

/// A material as JSON (units in the keys).
pub(super) fn material_json(m: &Material) -> Value {
    json!({
        "key": m.key,
        "name": m.name,
        "category": m.category,
        "density_g_cm3": m.density,
        "youngs_modulus_mpa": m.youngs_modulus,
        "poisson": m.poisson,
        "yield_strength_mpa": m.yield_strength,
        "tensile_strength_mpa": m.tensile_strength,
        "conductivity_w_mk": m.conductivity,
        "specific_heat_j_kgk": m.specific_heat,
        "expansion_per_k": m.expansion,
        "appearance": appearance_json(&m.appearance),
    })
}

fn list(s: &Session, category: Option<&str>) -> Value {
    let keep = |m: &Material| category.is_none_or(|c| m.category.eq_ignore_ascii_case(c));
    json!({
        "default": material::DEFAULT_MATERIAL,
        "materials": material::library().iter().filter(|m| keep(m)).map(material_json).collect::<Vec<_>>(),
        "design_materials": s.document.custom_materials().iter().filter(|m| keep(m)).map(material_json).collect::<Vec<_>>(),
        "appearances": material::paints()
            .iter()
            .map(|(k, n, a)| {
                let mut v = appearance_json(a);
                v["key"] = json!(k);
                v["name"] = json!(n);
                v
            })
            .collect::<Vec<_>>(),
    })
}

fn define(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let name = str_req(args, "name")?.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::InvalidParam("'name' must not be empty".into()));
    }
    let base = match str_opt(args, "base")? {
        Some(b) => s
            .document
            .find_material(b)
            .ok_or_else(|| ApiError::InvalidParam(format!("no material '{b}'")))?,
        None => material::find(material::DEFAULT_MATERIAL).unwrap().clone(),
    };
    let key = match str_opt(args, "key")? {
        Some(k) => k.trim().to_string(),
        None => name
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect(),
    };
    if material::find(&key).is_some_and(|m| m.key == key) {
        return Err(ApiError::InvalidParam(format!(
            "'{key}' is a library material; pick another key"
        )));
    }
    let num = |k: &str, old: f64, positive: bool| -> ApiResult<f64> {
        match f64_opt(args, k)? {
            None => Ok(old),
            Some(v) if v.is_finite() && (!positive || v > 0.0) => Ok(v),
            Some(_) => Err(ApiError::InvalidParam(format!("'{k}' is out of range"))),
        }
    };
    let mut appearance = base.appearance;
    if let Some(c) = get(args, "color") {
        let c: Vec<f64> = c
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        if c.len() != 3 || c.iter().any(|x| !(0.0..=1.0).contains(x)) {
            return Err(ApiError::InvalidParam(
                "'color' is [r, g, b] with components 0 to 1".into(),
            ));
        }
        appearance.color = [c[0] as f32, c[1] as f32, c[2] as f32];
    }
    let unit = |k: &str, old: f32| -> ApiResult<f32> {
        match f64_opt(args, k)? {
            None => Ok(old),
            Some(v) if (0.0..=1.0).contains(&v) => Ok(v as f32),
            Some(_) => Err(ApiError::InvalidParam(format!("'{k}' is between 0 and 1"))),
        }
    };
    appearance.metallic = unit("metallic", appearance.metallic)?;
    appearance.roughness = unit("roughness", appearance.roughness)?.max(0.02);
    appearance.opacity = unit("opacity", appearance.opacity)?;
    let poisson = num("poisson", base.poisson, false)?;
    if !(0.0..0.5).contains(&poisson) {
        return Err(ApiError::InvalidParam(
            "'poisson' is between 0 and 0.5".into(),
        ));
    }
    let m = Material {
        key: key.clone(),
        name,
        category: str_opt(args, "category")?
            .map(str::to_string)
            .unwrap_or(base.category.clone()),
        density: num("density", base.density, true)?,
        youngs_modulus: num("youngs_modulus", base.youngs_modulus, true)?,
        poisson,
        yield_strength: num("yield_strength", base.yield_strength, true)?,
        tensile_strength: num("tensile_strength", base.tensile_strength, true)?,
        conductivity: num("conductivity", base.conductivity, true)?,
        specific_heat: num("specific_heat", base.specific_heat, true)?,
        expansion: num("expansion", base.expansion, false)?,
        appearance,
    };
    let v = material_json(&m);
    s.document.define_material(m);
    s.revision += 1;
    Ok(v)
}
