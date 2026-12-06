//! What the study window shows on the canvas while it is open, colour-coded
//! the way the Generative Design study draws its setup
//! (`docs/behaviour/generative.md`): preserve bodies green, obstacle
//! bodies red (tints over the shaded bodies, [`decorate`]), fixed faces
//! with padlocks and loaded faces with blue arrows along the force and its
//! magnitude ([`draw`], over the viewport).

use super::{Along, FaceSet, SimDialog, Study};
use crate::app::CadApp;
use crate::render::{FrameData, MeshDraw, ObjectUniform};
use cad_brep::TopoName;
use cad_doc::BodyId;
use cad_math::DVec3;
use egui::{Color32, Painter, Pos2, Rect, Stroke};

/// Preserve geometry: green.
pub const PRESERVE: [f32; 3] = [0.18, 0.74, 0.3];
/// Obstacle geometry: red.
pub const OBSTACLE: [f32; 3] = [0.88, 0.2, 0.17];
/// Fixed faces: amber (with padlocks).
pub const FIXED: [f32; 3] = [0.96, 0.62, 0.12];
/// Loaded faces and their arrows: blue.
pub const LOAD: [f32; 3] = [0.2, 0.45, 0.98];
/// Heat inputs: orange red.
pub const HEAT: [f32; 3] = [0.95, 0.35, 0.2];
/// Convection: cyan.
pub const CONVECTION: [f32; 3] = [0.15, 0.75, 0.85];

fn color32(c: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (c[0] * 255.0) as u8,
        (c[1] * 255.0) as u8,
        (c[2] * 255.0) as u8,
    )
}

/// The triangles of the faces 'body/name' (as the scene draws them).
pub fn face_triangles(app: &CadApp, faces: &[String]) -> Vec<[DVec3; 3]> {
    let mut out = Vec::new();
    for r in faces {
        let Some((body, name)) = super::fields::parse_ref(r) else {
            continue;
        };
        out.extend(triangles_of(app, body, name));
    }
    out
}

fn triangles_of(app: &CadApp, body: BodyId, name: TopoName) -> Vec<[DVec3; 3]> {
    let Some(c) = app.scene.bodies.get(&body) else {
        return Vec::new();
    };
    let Some(fid) = c.body.face_by_name(name) else {
        return Vec::new();
    };
    let Some((_, range)) = c.faces.iter().find(|(f, _)| *f == fid) else {
        return Vec::new();
    };
    c.indices[range.start as usize..range.end as usize]
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| c.positions[i as usize]))
        .collect()
}

/// Σ area × outward normal of triangles.
fn area_normal(tris: &[[DVec3; 3]]) -> DVec3 {
    tris.iter()
        .map(|t| (t[1] - t[0]).cross(t[2] - t[0]) * 0.5)
        .sum()
}

/// The unit direction of a planar face's outward normal or a straight edge
/// 'body/name'.
pub fn reference_direction(app: &CadApp, r: &str) -> Option<DVec3> {
    let (body, name) = super::fields::parse_ref(r)?;
    let b = app.session.document.body(body)?;
    if let Some(f) = b.face_by_name(name) {
        b.faces[f].surface.as_plane()?;
        let n = b.face_normal_at(f, cad_math::Vec2::ZERO);
        return (n.length() > 1e-12).then(|| n.normalize());
    }
    let e = &b.edges[b.edge_by_name(name)?];
    let d = b.vertices[e.end].point - b.vertices[e.start].point;
    (d.length() > 1e-12).then(|| d.normalize())
}

/// The force of a load set (N) as the study will apply it: its components,
/// or its magnitude normal to its faces (into them) or along its
/// reference, flipped. `None` while it cannot be told (no faces, no
/// reference picked).
pub fn force_of(app: &CadApp, set: &FaceSet) -> Option<DVec3> {
    let unit = match &set.along {
        Along::Vectors => {
            let v = DVec3::from_array(set.value);
            return (v.length() > 0.0).then_some(v);
        }
        Along::Normal => {
            let n = area_normal(&face_triangles(app, &set.faces));
            if n.length() < 1e-12 {
                return None;
            }
            -n.normalize()
        }
        Along::Reference(Some(r)) => reference_direction(app, r)?,
        Along::Reference(None) => return None,
    };
    Some(
        unit * if set.flip {
            -set.magnitude
        } else {
            set.magnitude
        },
    )
}

/// A tint of colour `c` over the triangles `range` of mesh `key`.
fn tint(frame: &mut FrameData, key: u64, range: Option<std::ops::Range<u32>>, c: [f32; 3], a: f32) {
    let object = frame.objects.len() as u32;
    frame
        .objects
        .push(ObjectUniform::plain([c[0], c[1], c[2], a], 0.35));
    frame.highlights.push(MeshDraw { key, object, range });
}

/// The window's bodies and faces tinted in their colours.
pub fn decorate(app: &CadApp, frame: &mut FrameData) {
    let Some(d) = &app.sim_dialog else {
        return;
    };
    let doc = &app.session.document;
    let body_tint = |frame: &mut FrameData, ids: &[String], c: [f32; 3]| {
        for id in ids {
            let Ok(b) = cad_api::parse_body_id(&serde_json::json!(id)) else {
                continue;
            };
            if doc.is_body_hidden(b) {
                continue;
            }
            if let Some(cb) = app.scene.bodies.get(&b) {
                tint(frame, cb.key, None, c, 0.55);
            }
        }
    };
    body_tint(frame, &d.preserves, PRESERVE);
    body_tint(frame, &d.obstacles, OBSTACLE);
    let face_tint = |frame: &mut FrameData, faces: &[String], c: [f32; 3]| {
        for r in faces {
            let Some((b, name)) = super::fields::parse_ref(r) else {
                continue;
            };
            let Some(cb) = app.scene.bodies.get(&b) else {
                continue;
            };
            if doc.is_body_hidden(b) {
                continue;
            }
            let Some(fid) = cb.body.face_by_name(name) else {
                continue;
            };
            if let Some((_, range)) = cb.faces.iter().find(|(f, _)| *f == fid) {
                tint(frame, cb.key, Some(range.clone()), c, 0.7);
            }
        }
    };
    face_tint(frame, &d.fixed, FIXED);
    let load_color = if d.study == Study::Thermal {
        HEAT
    } else {
        LOAD
    };
    for l in &d.loads {
        face_tint(frame, &l.faces, load_color);
    }
    for l in &d.heat {
        face_tint(frame, &l.faces, HEAT);
    }
    for l in &d.convection {
        face_tint(frame, &l.faces, CONVECTION);
    }
}

/// Points spread over triangles: the area centroid and, for a large set,
/// up to `n - 1` triangle centres far from each other, pulled a little in.
fn spread(tris: &[[DVec3; 3]], n: usize) -> Vec<DVec3> {
    let centre = |t: &[DVec3; 3]| (t[0] + t[1] + t[2]) / 3.0;
    let area = |t: &[DVec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5;
    let total: f64 = tris.iter().map(area).sum();
    if tris.is_empty() || total <= 0.0 {
        return Vec::new();
    }
    let c: DVec3 = tris.iter().map(|t| centre(t) * area(t)).sum::<DVec3>() / total;
    let mut out = vec![c];
    let centres: Vec<DVec3> = tris.iter().map(centre).collect();
    while out.len() < n {
        let far = centres
            .iter()
            .copied()
            .map(|p| {
                (
                    p,
                    out.iter().map(|q| p.distance(*q)).fold(f64::MAX, f64::min),
                )
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match far {
            Some((p, d)) if d > total.sqrt() * 0.25 => out.push(c + (p - c) * 0.7),
            _ => break,
        }
    }
    out
}

/// A model point on the screen, in points.
fn to_screen(app: &CadApp, p: DVec3, rect: Rect, ppp: f32) -> Option<Pos2> {
    let (px, _) = app.camera.project(p)?;
    let s = Pos2::new(
        rect.min.x + px.x as f32 / ppp,
        rect.min.y + px.y as f32 / ppp,
    );
    s.is_finite().then_some(s)
}

/// An arrow from `tail` to `tip` with a filled head.
fn arrow(painter: &Painter, tail: Pos2, tip: Pos2, color: Color32) {
    let v = tip - tail;
    let len = v.length();
    if len < 4.0 {
        return;
    }
    let dir = v / len;
    let side = egui::vec2(-dir.y, dir.x);
    let head = 10.0_f32.min(len * 0.5);
    let base = tip - dir * head;
    let outline = Stroke::new(4.0, Color32::from_black_alpha(140));
    painter.line_segment([tail, base], outline);
    painter.line_segment([tail, base], Stroke::new(2.0, color));
    painter.add(egui::Shape::convex_polygon(
        vec![tip, base + side * head * 0.45, base - side * head * 0.45],
        color,
        Stroke::new(1.0, Color32::from_black_alpha(160)),
    ));
}

/// A padlock glyph centred at `at`.
fn padlock(painter: &Painter, at: Pos2, color: Color32) {
    let body = Rect::from_center_size(at + egui::vec2(0.0, 3.0), egui::vec2(12.0, 9.0));
    let dark = Stroke::new(1.0, Color32::from_black_alpha(190));
    // The shackle: a U over the body.
    let (l, r, top) = (body.left() + 3.0, body.right() - 3.0, body.top() - 6.0);
    let shackle = vec![
        egui::pos2(l, body.top()),
        egui::pos2(l, top + 2.0),
        egui::pos2(l + 1.5, top),
        egui::pos2(r - 1.5, top),
        egui::pos2(r, top + 2.0),
        egui::pos2(r, body.top()),
    ];
    painter.add(egui::Shape::line(
        shackle.clone(),
        Stroke::new(3.5, Color32::from_black_alpha(160)),
    ));
    painter.add(egui::Shape::line(shackle, Stroke::new(2.0, color)));
    painter.rect_filled(body, 2.0, color);
    painter.rect_stroke(body, 2.0, dark, egui::StrokeKind::Outside);
}

/// "1000 N", "1.2 kN".
fn newtons(f: f64) -> String {
    if f.abs() >= 10_000.0 {
        format!("{:.1} kN", f / 1000.0)
    } else {
        format!("{} N", crate::sim_ui::trim(f))
    }
}

/// Is the body of face 'body/name' shown? (The glyphs of hidden bodies
/// are hidden with them.)
fn shown(app: &CadApp, r: &str) -> bool {
    super::fields::ref_body(r).is_some_and(|b| !app.session.document.is_body_hidden(b))
}

/// The padlocks and load arrows of the open study window, over the
/// viewport.
pub fn draw(app: &CadApp, painter: &Painter, rect: Rect, ppp: f32) {
    let Some(d) = &app.sim_dialog else {
        return;
    };
    if d.study == Study::Thermal {
        return;
    }
    let lock = color32(FIXED);
    for r in d.fixed.iter().filter(|r| shown(app, r)) {
        let tris = face_triangles(app, std::slice::from_ref(r));
        if let Some(c) = spread(&tris, 1).first()
            && let Some(s) = to_screen(app, *c, rect, ppp)
        {
            padlock(painter, s, lock);
        }
    }
    let blue = color32(LOAD);
    for (i, l) in d.loads.iter().enumerate() {
        draw_load(app, d, i, l, painter, rect, ppp, blue);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_load(
    app: &CadApp,
    d: &SimDialog,
    i: usize,
    l: &FaceSet,
    painter: &Painter,
    rect: Rect,
    ppp: f32,
    color: Color32,
) {
    let Some(f) = force_of(app, l) else {
        return;
    };
    let dir = f.normalize();
    let mut label_at = None;
    for face in l.faces.iter().filter(|r| shown(app, r)) {
        let tris = face_triangles(app, std::slice::from_ref(face));
        let n = area_normal(&tris);
        let outward = n.length() > 1e-12 && n.dot(dir) > 0.0;
        for p in spread(&tris, 5) {
            let len = 48.0 * app.camera.pixel_size_at(p) * ppp as f64;
            // A push ends on the face, a pull starts from it.
            let (tail, tip) = if outward {
                (p, p + dir * len)
            } else {
                (p - dir * len, p)
            };
            let (Some(a), Some(b)) = (
                to_screen(app, tail, rect, ppp),
                to_screen(app, tip, rect, ppp),
            ) else {
                continue;
            };
            arrow(painter, a, b, color);
            label_at.get_or_insert(if outward { b } else { a });
        }
    }
    if let Some(at) = label_at {
        let text = if d.loads.len() > 1 {
            format!("Load {}: {}", i + 1, newtons(f.length()))
        } else {
            newtons(f.length())
        };
        let font = egui::FontId::proportional(12.0);
        let galley = painter.layout_no_wrap(text, font, Color32::WHITE);
        let r = Rect::from_min_size(at + egui::vec2(6.0, -18.0), galley.size()).expand(3.0);
        painter.rect_filled(r, 3.0, Color32::from_black_alpha(170));
        painter.galley(r.min + egui::vec2(3.0, 3.0), galley, Color32::WHITE);
    }
}
