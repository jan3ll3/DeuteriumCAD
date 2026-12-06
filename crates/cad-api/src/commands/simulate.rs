//! Simulation studies on a body (the voxel finite-element solver of
//! `cad_sim`): static stress, modal frequencies, steady thermal, and
//! topology optimisation. Constraints and loads name faces ('body/name');
//! mechanical and thermal properties come from the body's physical
//! material. The last result is kept in the session and drawn as a colour
//! map on its body; it is not saved with the design.

use super::*;
use crate::SimView;
use cad_brep::TopoName;
use cad_sim::{Convection, Elastic, Grid, Load, Tri};
use std::collections::HashMap;

pub(crate) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "simulate.clear" => {
            s.simulation = None;
            s.revision += 1;
            Ok(json!({"cleared": true}))
        }
        "simulate.static" => static_study(s, args),
        "simulate.modal" => modal_study(s, args),
        "simulate.thermal" => thermal_study(s, args),
        "simulate.topology" => topology(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

/// The study body, its tessellation by face name and the voxel grid.
struct Setup {
    body: BodyId,
    faces: HashMap<TopoName, Vec<Tri>>,
    grid: Grid,
    material: cad_doc::material::Material,
}

fn setup(s: &Session, args: &Value) -> ApiResult<Setup> {
    let body = bodies_or_selection(s, args, "body")?[0];
    let b = s.document.body(body).ok_or_else(|| {
        ApiError::State(format!("body {} does not exist", body_id_to_string(body)))
    })?;
    if b.is_mesh() || b.is_sheet() {
        return Err(ApiError::InvalidParam(
            "simulation needs a solid body".into(),
        ));
    }
    let mesh = tessellate(b, &s.tess);
    let mut faces: HashMap<TopoName, Vec<Tri>> = HashMap::new();
    let mut all: Vec<Tri> = Vec::new();
    for f in &mesh.faces {
        let tris: Vec<Tri> = f
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                [
                    f.positions[t[0] as usize],
                    f.positions[t[1] as usize],
                    f.positions[t[2] as usize],
                ]
            })
            .collect();
        all.extend_from_slice(&tris);
        if let Some(fid) = f.face {
            faces.entry(b.faces[fid].name).or_default().extend(tris);
        }
    }
    let resolution = f64_opt(args, "resolution")?
        .unwrap_or(32.0)
        .clamp(4.0, 96.0) as usize;
    let grid = Grid::voxelize(&all, resolution).map_err(|e| ApiError::Failed(e.to_string()))?;
    Ok(Setup {
        body,
        faces,
        grid,
        material: s.document.body_material(body),
    })
}

impl Setup {
    fn elastic(&self) -> Elastic {
        Elastic {
            youngs: self.material.youngs_modulus,
            poisson: self.material.poisson,
            density: self.material.density,
            yield_strength: self.material.yield_strength,
        }
    }

    /// Triangles of the faces a list names.
    fn triangles(&self, v: &Value, key: &str) -> ApiResult<Vec<Tri>> {
        let list = v
            .as_array()
            .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' is a list of faces")))?;
        let mut out = Vec::new();
        for f in list {
            let name = match sketch_project::parse_topo_ref(f) {
                Ok((b, n)) => {
                    if b != self.body {
                        return Err(ApiError::InvalidParam(format!(
                            "face {} is not on the study's body",
                            name_to_string(n)
                        )));
                    }
                    n
                }
                Err(_) => parse_name(f)?,
            };
            let tris = self.faces.get(&name).ok_or_else(|| {
                ApiError::InvalidParam(format!("no face {} on the body", name_to_string(name)))
            })?;
            out.extend_from_slice(tris);
        }
        Ok(out)
    }

    /// Surface nodes of the named faces.
    fn nodes(&self, v: &Value, key: &str) -> ApiResult<Vec<usize>> {
        let tris = self.triangles(v, key)?;
        let nodes = self.grid.nodes_near(&tris, 0.75 * self.grid.h());
        if nodes.is_empty() {
            return Err(ApiError::InvalidParam(format!(
                "the faces in '{key}' touch no element; raise the resolution"
            )));
        }
        Ok(nodes)
    }

    fn fixed(&self, args: &Value) -> ApiResult<Vec<usize>> {
        let v = req(args, "fixed")?;
        self.nodes(v, "fixed")
    }

    /// Loads: `{faces, force: [x, y, z]}` (N), `{faces, pressure}` (MPa,
    /// pushing into the faces) or `{faces, magnitude, direction, flip}` (N;
    /// "normal" into the faces, [x, y, z], or a planar face's normal or a
    /// straight edge 'body/name').
    fn loads(&self, s: &Session, args: &Value) -> ApiResult<Vec<Load>> {
        let Some(list) = get(args, "loads") else {
            return Ok(vec![]);
        };
        let list = list
            .as_array()
            .ok_or_else(|| ApiError::InvalidParam("'loads' is a list".into()))?;
        let mut out = Vec::with_capacity(list.len());
        for l in list {
            let faces = req(l, "faces")?;
            let nodes = self.nodes(faces, "loads")?;
            let force = if let Some(f) = vec3_opt(l, "force")? {
                f
            } else if let Some(p) = f64_opt(l, "pressure")? {
                // Σ area · outward normal over the faces, pushed inwards.
                let an = cad_sim::area_normal(&self.triangles(faces, "loads")?);
                -an * p
            } else if let Some(m) = f64_opt(l, "magnitude")? {
                // A force normal to the faces (pushing into them) or along a
                // vector, reversed by 'flip'.
                let unit = match get(l, "direction") {
                    None => None,
                    Some(Value::String(t)) if t.trim().eq_ignore_ascii_case("normal") => None,
                    Some(Value::Array(_)) => Some(vec3_req(l, "direction")?),
                    Some(r) => Some(reference_direction(s, r)?),
                };
                let unit = match unit {
                    Some(d) if d.length() > 1e-12 => d.normalize(),
                    Some(_) => {
                        return Err(ApiError::InvalidParam(
                            "'direction' is a non-zero vector".into(),
                        ));
                    }
                    None => {
                        let an = cad_sim::area_normal(&self.triangles(faces, "loads")?);
                        if an.length() < 1e-9 {
                            return Err(ApiError::InvalidParam(
                                "the loaded faces have no mean normal: give a 'direction'".into(),
                            ));
                        }
                        -an.normalize()
                    }
                };
                unit * if bool_opt(l, "flip", false)? { -m } else { m }
            } else {
                return Err(ApiError::InvalidParam(
                    "a load needs 'force' [x, y, z] N, 'pressure' MPa or a 'magnitude' N".into(),
                ));
            };
            out.push(Load { nodes, force });
        }
        Ok(out)
    }

    fn area(&self, v: &Value, key: &str) -> ApiResult<f64> {
        Ok(self
            .triangles(v, key)?
            .iter()
            .map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5)
            .sum())
    }
}

/// The unit outward normal of a planar face or the direction of a straight
/// edge (start to end), named 'body/name'.
pub(super) fn reference_direction(s: &Session, r: &Value) -> ApiResult<Vec3> {
    let refused = || {
        ApiError::InvalidParam(
            "'direction' is \"normal\", [x, y, z] or a planar face or straight edge 'body/name'"
                .into(),
        )
    };
    let (body, name) = sketch_project::parse_topo_ref(r).map_err(|_| refused())?;
    let b = s.document.body(body).ok_or_else(|| {
        ApiError::State(format!("body {} does not exist", body_id_to_string(body)))
    })?;
    if let Some(f) = b.face_by_name(name) {
        if b.faces[f].surface.as_plane().is_none() {
            return Err(refused());
        }
        return Ok(b.face_normal_at(f, Vec2::ZERO).normalize());
    }
    let e = b
        .edge_by_name(name)
        .map(|e| &b.edges[e])
        .ok_or_else(refused)?;
    let d = b.vertices[e.end].point - b.vertices[e.start].point;
    if !matches!(e.curve, cad_geom::Curve3::Line(_)) || d.length() < 1e-9 {
        return Err(refused());
    }
    Ok(d.normalize())
}

fn range(grid: &Grid, values: &[f64]) -> (f64, f64) {
    let solid = values
        .iter()
        .zip(&grid.solid)
        .filter(|(_, s)| **s)
        .map(|(v, _)| *v);
    solid.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
        (a.min(v), b.max(v))
    })
}

/// Mean of a per-node field over each element.
fn element_mean(grid: &Grid, node: impl Fn(usize) -> f64) -> Vec<f64> {
    (0..grid.element_count())
        .map(|e| {
            if grid.solid[e] {
                grid.element_nodes(e).iter().map(|&n| node(n)).sum::<f64>() / 8.0
            } else {
                0.0
            }
        })
        .collect()
}

fn show(
    s: &mut Session,
    st: &Setup,
    title: &str,
    unit: &'static str,
    values: Vec<f64>,
    summary: &Value,
) {
    let (min, max) = range(&st.grid, &values);
    s.simulation = Some(SimView {
        body: st.body,
        title: title.into(),
        unit,
        grid: st.grid.clone(),
        values,
        min,
        max,
        summary: summary.clone(),
    });
    s.revision += 1;
}

fn r4(x: f64) -> f64 {
    (x * 1e4).round() / 1e4
}

fn static_study(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let st = setup(s, args)?;
    let fixed = st.fixed(args)?;
    let loads = st.loads(s, args)?;
    let gravity = bool_opt(args, "gravity", false)?.then_some(Vec3::new(0.0, 0.0, -9810.0));
    if loads.is_empty() && gravity.is_none() {
        return Err(ApiError::InvalidParam(
            "add 'loads' or 'gravity': nothing loads the body".into(),
        ));
    }
    let mat = st.elastic();
    let r = cad_sim::solve_static(&st.grid, &mat, &fixed, &loads, gravity)
        .map_err(|e| ApiError::Failed(e.to_string()))?;
    let summary = json!({
        "body": body_id_to_string(st.body),
        "material": st.material.name,
        "elements": st.grid.solid_count(),
        "element_size_mm": r4(st.grid.h()),
        "max_von_mises_mpa": r4(r.max_von_mises),
        "max_displacement_mm": r.max_displacement,
        "safety_factor": r4(r.safety_factor),
        "reaction_n": [r4(r.reaction.x), r4(r.reaction.y), r4(r.reaction.z)],
        "iterations": r.iterations,
    });
    let displacement = str_opt(args, "show")? == Some("displacement");
    if displacement {
        let u = &r.displacement;
        let values = element_mean(&st.grid, |n| {
            Vec3::new(u[3 * n], u[3 * n + 1], u[3 * n + 2]).length()
        });
        show(s, &st, "Displacement", "mm", values, &summary);
    } else {
        show(s, &st, "Von Mises stress", "MPa", r.von_mises, &summary);
    }
    Ok(summary)
}

fn modal_study(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let st = setup(s, args)?;
    let fixed = st.fixed(args)?;
    let modes = f64_opt(args, "modes")?.unwrap_or(6.0).clamp(1.0, 20.0) as usize;
    let r = cad_sim::solve_modal(&st.grid, &st.elastic(), &fixed, modes)
        .map_err(|e| ApiError::Failed(e.to_string()))?;
    let summary = json!({
        "body": body_id_to_string(st.body),
        "material": st.material.name,
        "elements": st.grid.solid_count(),
        "frequencies_hz": r.frequencies.iter().map(|f| r4(*f)).collect::<Vec<_>>(),
    });
    let shape = &r.shapes[0];
    let values = element_mean(&st.grid, |n| {
        Vec3::new(shape[3 * n], shape[3 * n + 1], shape[3 * n + 2]).length()
    });
    show(
        s,
        &st,
        "Mode 1 (relative displacement)",
        "",
        values,
        &summary,
    );
    Ok(summary)
}

fn thermal_study(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let st = setup(s, args)?;
    let list = |key: &str| -> ApiResult<Vec<Value>> {
        Ok(match get(args, key) {
            None => vec![],
            Some(Value::Array(a)) => a.clone(),
            Some(_) => return Err(ApiError::InvalidParam(format!("'{key}' is a list"))),
        })
    };
    let mut temps = Vec::new();
    for t in list("temperatures")? {
        temps.push((
            st.nodes(req(&t, "faces")?, "temperatures")?,
            f64_req(&t, "value")?,
        ));
    }
    let mut heat = Vec::new();
    for h in list("heat")? {
        heat.push((st.nodes(req(&h, "faces")?, "heat")?, f64_req(&h, "power")?));
    }
    let mut conv = Vec::new();
    for c in list("convection")? {
        let faces = req(&c, "faces")?;
        conv.push(Convection {
            nodes: st.nodes(faces, "convection")?,
            area: st.area(faces, "convection")?,
            coefficient: f64_req(&c, "coefficient")?,
            ambient: f64_opt(&c, "ambient")?.unwrap_or(20.0),
        });
    }
    let k = f64_opt(args, "conductivity")?.unwrap_or(st.material.conductivity);
    let r = cad_sim::solve_thermal(&st.grid, k, &temps, &heat, &conv)
        .map_err(|e| ApiError::Failed(e.to_string()))?;
    let summary = json!({
        "body": body_id_to_string(st.body),
        "material": st.material.name,
        "conductivity_w_mk": k,
        "elements": st.grid.solid_count(),
        "min_temperature": r4(r.min),
        "max_temperature": r4(r.max),
        "iterations": r.iterations,
    });
    show(s, &st, "Temperature", "°C", r.element_temperature, &summary);
    Ok(summary)
}

fn topology(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let st = setup(s, args)?;
    let fixed = st.fixed(args)?;
    let loads = st.loads(s, args)?;
    let params = cad_sim::TopoParams {
        volume_fraction: f64_opt(args, "volume_fraction")?.unwrap_or(0.4),
        iterations: f64_opt(args, "iterations")?
            .unwrap_or(30.0)
            .clamp(1.0, 200.0) as usize,
        ..Default::default()
    };
    let r = cad_sim::optimize(&st.grid, &st.elastic(), &fixed, &loads, &params)
        .map_err(|e| ApiError::Failed(e.to_string()))?;
    let (verts, tris) = cad_sim::density_mesh(&st.grid, &r.density, 0.5);
    if tris.is_empty() {
        return Err(ApiError::Failed("the optimised shape is empty".into()));
    }
    let mesh = cad_mesh::Mesh::from_f64(&verts, &tris);
    let name = format!("{} (optimised)", s.body_name(st.body));
    let id = s
        .document
        .add_import("Topology Optimization", vec![], vec![(name, mesh)]);
    let mut done = finish_feature(s, id)?;
    let summary = json!({
        "body": body_id_to_string(st.body),
        "elements": st.grid.solid_count(),
        "volume_fraction": r4(r.volume_fraction),
        "compliance": r.compliance.iter().map(|c| r4(*c)).collect::<Vec<_>>(),
        "triangles": tris.len() / 3,
    });
    show(s, &st, "Density", "", r.density, &summary);
    done["optimization"] = summary;
    Ok(done)
}
