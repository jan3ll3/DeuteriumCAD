//! What the analyses of the Analysis folder add to a frame
//! (`docs/behaviour/solid-modify-construct.md` 3.3 to 3.12): colour
//! maps replace the meshes of the bodies they cover, Zebra and Environment
//! Map shade them per pixel, Isocurve, Curvature Comb and Center of Mass
//! draw lines, and Section cuts the view with a plane and fills the cut.
//! Results are cached per body version and analysis settings.

use crate::app::{CadApp, push_line, push_polyline};
use crate::render::{FrameData, LineVertex, MeshDraw, MeshUpload, MeshVertex, ObjectUniform};
use cad_brep::analysis as an;
use cad_doc::analysis::{Analysis, AnalysisKind, CurvatureMode, IsoLines};
use cad_math::{DVec3, Plane};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

/// Cached results, by key (body version × analysis settings).
#[derive(Default)]
pub struct Cache {
    /// Overlay lines by key.
    lines: HashMap<u64, Vec<LineVertex>>,
    /// Keys of meshes uploaded (colour maps, section caps).
    meshes: HashSet<u64>,
    /// Closest-point queries against the references of Deviation analyses,
    /// by reference version.
    proximity: HashMap<u64, std::sync::Arc<cad_mesh::Proximity>>,
}

impl Cache {
    fn retain(&mut self, used: &HashSet<u64>) {
        self.lines.retain(|k, _| used.contains(k));
        self.meshes.retain(|k| used.contains(k));
        self.proximity.retain(|k, _| used.contains(k));
    }
}

/// A mesh key that cannot clash with body keys.
fn key_of(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish() | (1 << 63)
}

fn settings_key(a: &Analysis) -> String {
    format!("{}:{:?}", a.id.0, a.kind)
}

const GREEN: [f32; 3] = [0.2, 0.78, 0.32];
const RED: [f32; 3] = [0.9, 0.22, 0.2];
const BLUE: [f32; 3] = [0.25, 0.45, 0.95];

/// Colour ramp of a value in -1..1: blue/violet negative, green zero,
/// yellow/red positive.
fn ramp(t: f64) -> [f32; 3] {
    let t = t.clamp(-1.0, 1.0) as f32;
    if t >= 0.0 {
        if t < 0.5 {
            let s = t / 0.5;
            [0.2 + 0.75 * s, 0.78 + 0.1 * s, 0.32 - 0.12 * s]
        } else {
            let s = (t - 0.5) / 0.5;
            [0.95, 0.88 - 0.66 * s, 0.2]
        }
    } else {
        let s = -t;
        if s < 0.5 {
            let q = s / 0.5;
            [0.2 - 0.05 * q, 0.78 - 0.08 * q, 0.32 + 0.6 * q]
        } else {
            let q = (s - 0.5) / 0.5;
            [0.15 + 0.4 * q, 0.7 - 0.5 * q, 0.92]
        }
    }
}

/// Per-vertex colours (and their weight) of a colour-map analysis for a
/// body's mesh, in the mesh's vertex order. `near` answers distances from
/// the reference of a Deviation analysis.
fn colour_map(
    kind: &AnalysisKind,
    body: &cad_brep::Body,
    mesh: &cad_brep::BodyMesh,
    near: Option<&cad_mesh::Proximity>,
) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    let mut push = |c: [f32; 3], a: f64| out.push([c[0], c[1], c[2], a as f32]);
    match kind {
        AnalysisKind::Draft {
            direction,
            low,
            high,
            opacity,
        } => {
            for f in an::draft_angles(mesh, DVec3::from_array(*direction)) {
                for a in f {
                    let c = if a >= *high {
                        GREEN
                    } else if a <= *low {
                        BLUE
                    } else {
                        RED
                    };
                    push(c, *opacity);
                }
            }
        }
        AnalysisKind::CurvatureMap {
            mode,
            scale,
            opacity,
        } => {
            for f in an::curvatures(body, mesh) {
                for (lo, hi) in f {
                    let c = match mode {
                        CurvatureMode::Gaussian => ramp(lo * hi / scale.max(1e-12)),
                        CurvatureMode::PrincipalMinimum => {
                            if lo.abs() <= *scale {
                                GREEN
                            } else {
                                RED
                            }
                        }
                        CurvatureMode::PrincipalMaximum => {
                            if hi.abs() <= *scale {
                                GREEN
                            } else {
                                RED
                            }
                        }
                    };
                    push(c, *opacity);
                }
            }
        }
        AnalysisKind::Accessibility {
            direction,
            both,
            opacity,
        } => {
            let d = DVec3::from_array(*direction);
            let mut ok = an::accessible(mesh, d);
            if *both {
                for (f, g) in ok.iter_mut().zip(an::accessible(mesh, -d)) {
                    for (x, y) in f.iter_mut().zip(g) {
                        *x |= y;
                    }
                }
            }
            for f in ok {
                for x in f {
                    push(if x { GREEN } else { RED }, *opacity);
                }
            }
        }
        AnalysisKind::MinimumRadius { radius, opacity } => {
            let limit = -1.0 / radius.max(1e-9);
            for f in an::curvatures(body, mesh) {
                for (lo, _) in f {
                    if lo < limit {
                        push(RED, *opacity);
                    } else {
                        push([0.0; 3], 0.0);
                    }
                }
            }
        }
        AnalysisKind::Deviation {
            tolerance, opacity, ..
        } => {
            // Green within the tolerance, warm outside the reference, cold
            // inside it; nothing without a reference.
            for f in &mesh.faces {
                let d = near.map(|n| n.distances(&f.positions)).unwrap_or_default();
                for i in 0..f.positions.len() {
                    match d.get(i) {
                        Some(&x) => push(cad_mesh::deviation_color(x, *tolerance), *opacity),
                        None => push([0.0; 3], 0.0),
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// Adds the visible analyses to `frame` (called at the end of
/// [`CadApp::build_frame`]).
pub fn decorate(app: &mut CadApp, frame: &mut FrameData) {
    let analyses: Vec<Analysis> = app
        .session
        .document
        .analyses()
        .iter()
        .filter(|a| a.visible)
        .cloned()
        .collect();
    let mut used: HashSet<u64> = HashSet::new();
    if analyses.is_empty() {
        app.analysis_cache = Cache::default();
        return;
    }
    let size = app
        .scene
        .bbox()
        .map(|b| b.diagonal())
        .unwrap_or(100.0)
        .max(1e-6);
    let mut cache = std::mem::take(&mut app.analysis_cache);
    let mut centre: Option<(DVec3, f64)> = None;
    for a in &analyses {
        let settings = settings_key(a);
        if let AnalysisKind::Section {
            origin,
            normal,
            hatch,
        } = &a.kind
        {
            section(
                app, frame, &mut cache, &mut used, a, *origin, *normal, *hatch, size,
            );
            continue;
        }
        let mut moment = (DVec3::ZERO, 0.0);
        // Deviation: distances are measured to the reference body, which is
        // not coloured itself.
        let (reference, near, stamp) = match &a.kind {
            AnalysisKind::Deviation { reference, .. } => match app.scene.bodies.get(reference) {
                Some(r) => {
                    let pk = key_of((r.ptr, r.key, "proximity"));
                    let p = cache
                        .proximity
                        .entry(pk)
                        .or_insert_with(|| std::sync::Arc::new(cad_model::proximity_of(&r.body)))
                        .clone();
                    used.insert(pk);
                    (Some(*reference), Some(p), pk)
                }
                None => (Some(*reference), None, 0),
            },
            _ => (None, None, 0),
        };
        for (bid, c) in &app.scene.bodies {
            if !a.covers(*bid)
                || app.session.document.is_body_hidden(*bid)
                || !c.current
                || reference == Some(*bid)
            {
                continue;
            }
            let key = key_of((c.ptr, c.key, &settings, stamp));
            match &a.kind {
                k if k.colours_faces() => {
                    if !cache.meshes.contains(&key) {
                        let colours = colour_map(k, &c.body, &c.mesh, near.as_deref());
                        let mut vertices = Vec::with_capacity(colours.len());
                        let mut i = 0;
                        for f in &c.mesh.faces {
                            for (p, n) in f.positions.iter().zip(&f.normals) {
                                vertices.push(MeshVertex {
                                    pos: [p.x as f32, p.y as f32, p.z as f32],
                                    normal: [n.x as f32, n.y as f32, n.z as f32],
                                    color: colours.get(i).copied().unwrap_or([0.0; 4]),
                                });
                                i += 1;
                            }
                        }
                        frame.uploads.push(MeshUpload {
                            key,
                            vertices,
                            indices: c.indices.clone(),
                            edges: Vec::new(),
                        });
                        cache.meshes.insert(key);
                    }
                    used.insert(key);
                    frame.keep.push(key);
                    for d in frame.draws.iter_mut() {
                        if d.key == c.key && d.range.is_none() {
                            d.key = key;
                        }
                    }
                }
                AnalysisKind::Zebra {
                    horizontal,
                    repeats,
                    opacity,
                    locked,
                } => {
                    for d in frame.draws.iter().filter(|d| d.key == c.key) {
                        if let Some(o) = frame.objects.get_mut(d.object as usize) {
                            o.params[1] = *repeats as f32;
                            o.params[2] = if *horizontal { 1.0 } else { 0.0 };
                            o.params[3] = if *locked { 1.0 } else { 0.0 };
                            o.extra[0] = *opacity as f32;
                        }
                    }
                }
                AnalysisKind::EnvironmentMap => {
                    for d in frame.draws.iter().filter(|d| d.key == c.key) {
                        if let Some(o) = frame.objects.get_mut(d.object as usize) {
                            o.extra[1] = 1.0;
                        }
                    }
                }
                AnalysisKind::Isocurve { lines, count } => {
                    let l = cache.lines.entry(key).or_insert_with(|| {
                        let dir = match lines {
                            IsoLines::Both => an::IsoDirection::Both,
                            IsoLines::U => an::IsoDirection::U,
                            IsoLines::V => an::IsoDirection::V,
                        };
                        let mut out = Vec::new();
                        for (fid, _) in c.body.faces.iter() {
                            for pl in an::isocurves(&c.body, &c.mesh, fid, dir, *count as usize) {
                                push_polyline(&mut out, &pl, [0.15, 0.55, 0.3, 1.0]);
                            }
                        }
                        out
                    });
                    used.insert(key);
                    frame.lines.extend_from_slice(l);
                }
                AnalysisKind::CurvatureComb {
                    edges,
                    density,
                    scale,
                } => {
                    let l = cache.lines.entry(key).or_insert_with(|| {
                        let mut out = Vec::new();
                        let prefix = format!("{}/", cad_api::body_id_to_string(*bid));
                        for e in edges.iter().filter(|e| e.starts_with(&prefix)) {
                            let Ok(name) =
                                cad_api::parse_name(&serde_json::json!(&e[prefix.len()..]))
                            else {
                                continue;
                            };
                            let Some(eid) = c.body.edge_by_name(name) else {
                                continue;
                            };
                            if let Some(comb) =
                                an::edge_comb(&c.body, eid, *density as usize, *scale)
                            {
                                for (foot, tip) in &comb.teeth {
                                    push_line(&mut out, *foot, *tip, [0.75, 0.3, 0.8, 0.8]);
                                }
                                push_polyline(&mut out, &comb.envelope, [0.85, 0.35, 0.9, 1.0]);
                            }
                        }
                        out
                    });
                    used.insert(key);
                    frame.lines.extend_from_slice(l);
                }
                AnalysisKind::CenterOfMass => {
                    let p = cad_brep::mass_props(&c.mesh);
                    moment.0 += p.centroid * p.volume;
                    moment.1 += p.volume;
                }
                _ => {}
            }
        }
        if matches!(a.kind, AnalysisKind::CenterOfMass) && moment.1.abs() > f64::MIN_POSITIVE {
            centre = Some((moment.0 / moment.1, size * 0.03));
        }
    }
    if let Some((c, r)) = centre {
        mass_glyph(&mut frame.lines, c, r);
    }
    cache.retain(&used);
    app.analysis_cache = cache;
}

/// The centre-of-mass glyph: three circles about the point, with the
/// axes through it.
fn mass_glyph(lines: &mut Vec<LineVertex>, c: DVec3, r: f64) {
    let col = [0.95, 0.85, 0.2, 1.0];
    let n = 32;
    for (u, v) in [
        (DVec3::X, DVec3::Y),
        (DVec3::Y, DVec3::Z),
        (DVec3::Z, DVec3::X),
    ] {
        let pts: Vec<DVec3> = (0..=n)
            .map(|i| {
                let t = std::f64::consts::TAU * i as f64 / n as f64;
                c + u * (r * t.cos()) + v * (r * t.sin())
            })
            .collect();
        push_polyline(lines, &pts, col);
    }
    for d in [DVec3::X, DVec3::Y, DVec3::Z] {
        push_line(
            lines,
            c - d * (r * 1.4),
            c + d * (r * 1.4),
            [0.1, 0.1, 0.1, 1.0],
        );
    }
}

/// Section: the clip plane, the cap of every covered body and its hatch.
#[allow(clippy::too_many_arguments)]
fn section(
    app: &CadApp,
    frame: &mut FrameData,
    cache: &mut Cache,
    used: &mut HashSet<u64>,
    a: &Analysis,
    origin: [f64; 3],
    normal: [f64; 3],
    hatch: bool,
    size: f64,
) {
    let n = DVec3::from_array(normal).normalize_or_zero();
    if n == DVec3::ZERO {
        return;
    }
    let o = DVec3::from_array(origin);
    if frame.clip.is_none() {
        frame.clip = Some(([n.x as f32, n.y as f32, n.z as f32], n.dot(o) as f32));
    }
    let plane = Plane::new(o, n);
    let settings = settings_key(a);
    let cap_object = frame.objects.len() as u32;
    frame
        .objects
        .push(ObjectUniform::plain([0.86, 0.45, 0.35, 1.0], 0.0));
    for (bid, c) in &app.scene.bodies {
        if !a.covers(*bid) || app.session.document.is_body_hidden(*bid) || !c.current {
            continue;
        }
        let key = key_of((c.ptr, c.key, &settings, "cap"));
        if !cache.meshes.contains(&key) || !cache.lines.contains_key(&key) {
            let loops = an::mesh_section(&c.mesh, &plane);
            let tris = an::section_cap(&loops, &plane);
            // The cap sits a hair on the kept side so the clip keeps it.
            let shift = -n * (size * 1e-6);
            let mut vertices = Vec::with_capacity(tris.len() * 3);
            for t in &tris {
                for p in t {
                    let q = *p + shift;
                    vertices.push(MeshVertex {
                        pos: [q.x as f32, q.y as f32, q.z as f32],
                        normal: [n.x as f32, n.y as f32, n.z as f32],
                        color: [0.0; 4],
                    });
                }
            }
            let indices: Vec<u32> = (0..vertices.len() as u32).collect();
            frame.uploads.push(MeshUpload {
                key,
                vertices,
                indices,
                edges: Vec::new(),
            });
            cache.meshes.insert(key);
            let mut lines = Vec::new();
            for l in &loops {
                push_polyline(&mut lines, l, [0.35, 0.08, 0.05, 1.0]);
            }
            if hatch {
                hatch_lines(&mut lines, &tris, &plane, size * 0.012);
            }
            cache.lines.insert(key, lines);
        }
        used.insert(key);
        frame.keep.push(key);
        frame.draws.push(MeshDraw {
            key,
            object: cap_object,
            range: None,
        });
        if let Some(l) = cache.lines.get(&key) {
            frame.lines.extend_from_slice(l);
        }
    }
}

/// Diagonal hatch lines across the cap triangles, `step` apart.
fn hatch_lines(out: &mut Vec<LineVertex>, tris: &[[DVec3; 3]], plane: &Plane, step: f64) {
    let f = plane.frame();
    let col = [0.4, 0.12, 0.08, 0.9];
    for t in tris {
        let uv = t.map(|p| f.world_to_uv(p));
        // Lines u + v = k·step.
        let s = uv.map(|p| p.x + p.y);
        let (lo, hi) = (
            s.iter().cloned().fold(f64::MAX, f64::min),
            s.iter().cloned().fold(f64::MIN, f64::max),
        );
        let mut k = (lo / step).ceil();
        while k * step <= hi {
            let c = k * step;
            let mut pts = Vec::with_capacity(2);
            for e in 0..3 {
                let (a, b) = (e, (e + 1) % 3);
                if (s[a] - c) * (s[b] - c) <= 0.0 && (s[a] - s[b]).abs() > 1e-15 {
                    let w = (c - s[a]) / (s[b] - s[a]);
                    pts.push(uv[a] + (uv[b] - uv[a]) * w);
                }
            }
            if pts.len() >= 2 {
                let lift = plane.normal * (-1e-6 * step);
                push_line(
                    out,
                    f.uv_to_world(pts[0]) + lift,
                    f.uv_to_world(pts[1]) + lift,
                    col,
                );
            }
            k += 1.0;
        }
    }
}
