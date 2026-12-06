//! CONSTRUCT in the viewport: what the Construction Geometry dialog's
//! fields take (filled from the current selection, then by clicking planes,
//! faces, edges, vertices, axes and points; the dialog itself is a tool
//! dialog, `crate::tool_dialog`), and the drawing and picking of
//! construction axes and points.

use crate::app::{CadApp, push_line};
use crate::pick::Hit;
use crate::render::LineVertex;
use cad_api::{body_id_to_string, name_to_string};
use cad_doc::{FeatureId, FeatureKind, PlaneRef};
use cad_geom::Curve3;
use cad_math::{DVec2, DVec3};
use serde_json::{Value, json};

/// What a selection field accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// Plane, construction plane or planar face.
    Plane,
    /// Plane or face, recording where it was clicked (`at`).
    PlaneAt,
    /// Straight edge or axis.
    Line,
    /// Any edge or axis.
    Path,
    /// Vertex or point.
    Point,
    /// Curved face.
    Face,
    /// Circular edge or round face.
    Round,
    /// A joint origin: a vertex, edge, face, plane, axis, point or joint
    /// origin.
    Origin,
}

impl Want {
    /// What to select, for the field's hint.
    pub fn noun(self) -> &'static str {
        match self {
            Want::Plane | Want::PlaneAt => "a plane or face",
            Want::Line => "a straight edge or axis",
            Want::Path => "an edge or axis",
            Want::Point => "a vertex or point",
            Want::Face => "a cylinder, cone, sphere or torus face",
            Want::Round => "a circular edge or a round face",
            Want::Origin => "a face, edge, vertex or joint origin",
        }
    }
}

/// One selection field.
#[derive(Clone, Debug)]
pub struct Slot {
    /// Command parameter.
    pub key: &'static str,
    /// Label in the dialog.
    pub label: &'static str,
    /// What it takes.
    pub want: Want,
}

const fn slot(key: &'static str, label: &'static str, want: Want) -> Slot {
    Slot { key, label, want }
}

/// The fields of a construction command.
pub fn slots(command: &str) -> Option<(&'static str, Vec<Slot>)> {
    use Want::*;
    Some(match command {
        "model.plane_angled" => ("Plane at Angle", vec![slot("line", "Line", Line)]),
        "model.plane_tangent" => ("Tangent Plane", vec![slot("face", "Face", Face)]),
        "model.plane_midplane" => (
            "Midplane",
            vec![
                slot("a", "First plane", Plane),
                slot("b", "Second plane", Plane),
            ],
        ),
        "model.plane_perpendicular" => (
            "Perpendicular Plane",
            vec![slot("face", "Face / plane", PlaneAt)],
        ),
        "model.plane_two_edges" => (
            "Plane Through Two Edges",
            vec![
                slot("a", "First edge", Line),
                slot("b", "Second edge", Line),
            ],
        ),
        "model.plane_three_points" => (
            "Plane Through Three Points",
            vec![
                slot("points", "Point 1", Point),
                slot("points", "Point 2", Point),
                slot("points", "Point 3", Point),
            ],
        ),
        "model.plane_along_path" => ("Plane Along Path", vec![slot("path", "Path", Path)]),
        "model.axis_cylinder" => (
            "Axis Through Cylinder/Cone/Torus",
            vec![slot("face", "Face", Round)],
        ),
        "model.axis_perpendicular" => (
            "Axis Perpendicular to Face",
            vec![slot("face", "Face / plane", PlaneAt)],
        ),
        "model.axis_two_planes" => (
            "Axis Through Two Planes",
            vec![
                slot("a", "First plane", Plane),
                slot("b", "Second plane", Plane),
            ],
        ),
        "model.axis_two_points" => (
            "Axis Through Two Points",
            vec![slot("a", "Point 1", Point), slot("b", "Point 2", Point)],
        ),
        "model.axis_edge" => ("Axis Through Edge", vec![slot("edge", "Edge", Line)]),
        "model.point_vertex" => ("Point at Vertex", vec![slot("point", "Point", Point)]),
        "model.point_two_edges" => (
            "Point Through Two Edges",
            vec![
                slot("a", "First edge", Line),
                slot("b", "Second edge", Line),
            ],
        ),
        "model.point_three_planes" => (
            "Point Through Three Planes",
            vec![
                slot("planes", "Plane 1", Plane),
                slot("planes", "Plane 2", Plane),
                slot("planes", "Plane 3", Plane),
            ],
        ),
        "model.point_center" => (
            "Point at Center of Circle/Sphere/Torus",
            vec![slot("entity", "Circle / sphere / torus", Round)],
        ),
        "model.point_edge_plane" => (
            "Point at Edge and Plane",
            vec![slot("edge", "Edge", Line), slot("plane", "Plane", Plane)],
        ),
        "model.point_along_path" => ("Point Along Path", vec![slot("path", "Path", Path)]),
        "model.ucs" => (
            "User Coordinate System",
            vec![slot("origin", "Origin", Point)],
        ),
        "assemble.joint" => (
            "Joint",
            vec![
                slot("origin", "Component 1 (moves)", Origin),
                slot("target", "Component 2", Origin),
            ],
        ),
        "assemble.as_built_joint" => ("As-built Joint", vec![slot("target", "Position", Origin)]),
        "assemble.joint_origin" => ("Joint Origin", vec![slot("at", "Position", Origin)]),
        _ => return None,
    })
}

/// Does a field wanting `want` take an item of kind `have`?
pub(crate) fn accepts(want: Want, have: Want) -> bool {
    match want {
        Want::Plane | Want::PlaneAt => have == Want::Plane,
        Want::Line => have == Want::Line,
        Want::Path => matches!(have, Want::Line | Want::Round | Want::Path),
        Want::Point => have == Want::Point,
        Want::Face => have == Want::Face,
        Want::Round => matches!(have, Want::Round | Want::Face),
        Want::Origin => true,
    }
}

/// The construction axes and points the viewport shows.
fn shown(app: &CadApp) -> (Vec<(FeatureId, [DVec3; 2])>, Vec<(FeatureId, DVec3)>) {
    let doc = &app.session.document;
    let (mut axes, mut points) = (vec![], vec![]);
    for f in doc.features() {
        if doc.is_feature_hidden(f.id) {
            continue;
        }
        if let Some(a) = doc.axis_of(f.id) {
            axes.push((f.id, a));
        }
        if let Some(p) = doc.point_of(f.id) {
            points.push((f.id, p));
        }
    }
    (axes, points)
}

fn screen_distance_to_segment(app: &CadApp, px: DVec2, a: DVec3, b: DVec3) -> Option<f64> {
    let (pa, _) = app.camera.project(a)?;
    let (pb, _) = app.camera.project(b)?;
    Some(crate::pick::point_segment_distance(px, pa, pb).0)
}

fn screen_distance(app: &CadApp, px: DVec2, p: DVec3) -> Option<f64> {
    Some(app.camera.project(p)?.0.distance(px))
}

/// A construction axis or point under the cursor.
pub fn feature_under(app: &CadApp, px: DVec2) -> Option<FeatureId> {
    let (axes, points) = shown(app);
    let near_point = points
        .iter()
        .filter_map(|(id, p)| Some((*id, screen_distance(app, px, *p)?)))
        .filter(|(_, d)| *d < 10.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((id, _)) = near_point {
        return Some(id);
    }
    axes.iter()
        .filter_map(|(id, [a, b])| Some((*id, screen_distance_to_segment(app, px, *a, *b)?)))
        .filter(|(_, d)| *d < 7.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// A shown joint origin within a few pixels of `px`.
fn joint_origin_under(app: &CadApp, px: DVec2) -> Option<FeatureId> {
    let doc = &app.session.document;
    doc.features()
        .iter()
        .filter(|f| matches!(f.kind, FeatureKind::JointOrigin(_)))
        .filter(|f| !doc.is_feature_hidden(f.id))
        .filter_map(|f| {
            // Where it is drawn: with its component.
            let fr = doc.assembly_frame(f.id)?;
            Some((f.id, screen_distance(app, px, fr.origin)?))
        })
        .filter(|(_, d)| *d < 10.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// What a click at `px` gives a field wanting `want`: the argument, its
/// description and the clicked point.
pub(crate) fn candidate(
    app: &CadApp,
    want: Want,
    hit: Option<Hit>,
    px: DVec2,
) -> Option<(Value, String, Option<DVec3>)> {
    let doc = &app.session.document;
    let name_of = |id: FeatureId| doc.feature(id).map(|f| f.name.clone()).unwrap_or_default();
    let construct = feature_under(app, px).and_then(|id| {
        let kind = match doc.feature(id)?.kind {
            FeatureKind::Axis(_) => Want::Line,
            FeatureKind::Point(_) => Want::Point,
            _ => return None,
        };
        Some((id, kind))
    });
    if let Some((id, kind)) = construct
        && accepts(want, kind)
    {
        return Some((json!(id.0), name_of(id), None));
    }
    let size = app.plane_display_size() * 1.2;
    if want == Want::Origin {
        // A joint origin, then a vertex, an edge, a face or a plane.
        if let Some(id) = joint_origin_under(app, px) {
            return Some((json!(id.0), name_of(id), None));
        }
        for w in [Want::Point, Want::Path, Want::Face, Want::Plane] {
            if let Some(c) = candidate(app, w, hit, px) {
                return Some(c);
            }
        }
        return None;
    }
    match want {
        Want::Point => {
            // A body vertex near the cursor, else the origin.
            let mut best: Option<(f64, Value)> = None;
            for (bid, body) in doc.bodies() {
                if doc.is_body_hidden(*bid) {
                    continue;
                }
                for (_, v) in body.vertices.iter() {
                    if let Some(d) = screen_distance(app, px, v.point)
                        && d < 10.0
                        && best.as_ref().is_none_or(|(bd, _)| d < *bd)
                    {
                        best = Some((
                            d,
                            json!({"vertex": format!("{}/{}", body_id_to_string(*bid), name_to_string(v.name))}),
                        ));
                    }
                }
            }
            if let Some((_, v)) = best {
                return Some((v, "Vertex".into(), None));
            }
            if screen_distance(app, px, DVec3::ZERO).is_some_and(|d| d < 10.0) {
                return Some((json!("origin"), "Origin".into(), None));
            }
            None
        }
        Want::Line | Want::Path | Want::Round => {
            if let Some(h) = hit
                && let Some(eid) = h.edge
                && let Some(body) = doc.body(h.body)
            {
                let edge = &body.edges[eid];
                let straight = matches!(edge.curve, Curve3::Line(_));
                let round = matches!(edge.curve, Curve3::Circle(_) | Curve3::Ellipse(_));
                let ok = match want {
                    Want::Line => straight,
                    Want::Round => round,
                    _ => true,
                };
                if ok {
                    return Some((
                        json!({"edge": format!("{}/{}", body_id_to_string(h.body), name_to_string(edge.name))}),
                        "Edge".into(),
                        None,
                    ));
                }
            }
            if want == Want::Round
                && let Some(h) = hit
                && let Some(fid) = h.face
                && let Some(body) = doc.body(h.body)
            {
                return Some((
                    json!({"face": format!("{}/{}", body_id_to_string(h.body), name_to_string(body.faces[fid].name))}),
                    "Face".into(),
                    None,
                ));
            }
            if want != Want::Round {
                for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
                    let dir = [DVec3::X, DVec3::Y, DVec3::Z][i];
                    if app.origin.axes[i]
                        && screen_distance_to_segment(app, px, DVec3::ZERO, dir * size)
                            .is_some_and(|d| d < 7.0)
                    {
                        return Some((json!(axis), format!("{axis} axis"), None));
                    }
                }
            }
            None
        }
        Want::Face => {
            let h = hit?;
            let body = doc.body(h.body)?;
            let fid = h.face?;
            Some((
                json!({"face": format!("{}/{}", body_id_to_string(h.body), name_to_string(body.faces[fid].name))}),
                "Face".into(),
                Some(h.point),
            ))
        }
        Want::Origin => None,
        Want::Plane | Want::PlaneAt => {
            let (plane, _) = app.pick_plane(px)?;
            let at = match &plane {
                PlaneRef::Face { .. } => hit.map(|h| h.point),
                _ => app
                    .plane_handles()
                    .iter()
                    .find(|h| h.plane == plane)
                    .and_then(|h| {
                        crate::pick::ray_plane(&app.camera.ray(px), h.frame.origin, h.frame.z)
                    }),
            };
            let desc = match &plane {
                PlaneRef::XY => "XY plane".into(),
                PlaneRef::YZ => "YZ plane".into(),
                PlaneRef::ZX => "XZ plane".into(),
                PlaneRef::Plane(f) => name_of(*f),
                PlaneRef::Face { .. } => "Face".into(),
            };
            let v = match &plane {
                PlaneRef::Face { body, name, .. } => {
                    json!({"face": format!("{}/{}", body_id_to_string(body.0), name_to_string(*name))})
                }
                p => CadApp::plane_arg(p),
            };
            Some((v, desc, at))
        }
    }
}

/// Lines of the construction axes (dashed) and points (small crosses).
pub fn lines(app: &CadApp, lines: &mut Vec<LineVertex>) {
    let (axes, points) = shown(app);
    let selected = |id: FeatureId| app.session.selection.features.contains(&id);
    for (id, [a, b]) in axes {
        let col = if selected(id) {
            [0.35, 0.7, 1.0, 1.0]
        } else {
            [0.85, 0.65, 0.2, 1.0]
        };
        let n = 24;
        for i in (0..n).step_by(2) {
            let p = a + (b - a) * (i as f64 / n as f64);
            let q = a + (b - a) * ((i + 1) as f64 / n as f64);
            push_line(lines, p, q, col);
        }
    }
    // Each UCS: its axes in red, green and blue.
    let doc = &app.session.document;
    let len = app.plane_display_size() * 0.3;
    for f in doc.features() {
        if let FeatureKind::Plane(cad_doc::PlaneFeature::Ucs { .. }) = f.kind
            && !doc.is_feature_hidden(f.id)
            && let Some(fr) = doc.plane_of(f.id)
        {
            push_line(
                lines,
                fr.origin,
                fr.origin + fr.x * len,
                [0.9, 0.3, 0.3, 1.0],
            );
            push_line(
                lines,
                fr.origin,
                fr.origin + fr.y * len,
                [0.3, 0.85, 0.3, 1.0],
            );
            push_line(
                lines,
                fr.origin,
                fr.origin + fr.z * len,
                [0.3, 0.5, 1.0, 1.0],
            );
        }
    }
    // Cosmetic threads: their helix in grey.
    for f in doc.features() {
        if matches!(f.kind, FeatureKind::Thread(_)) && !f.suppressed {
            for line in doc.decor_of(f.id) {
                for w in line.windows(2) {
                    push_line(lines, w[0], w[1], [0.55, 0.55, 0.6, 1.0]);
                }
            }
        }
    }
    let s = app.plane_display_size() * 0.03;
    for (id, p) in points {
        let col = if selected(id) {
            [0.35, 0.7, 1.0, 1.0]
        } else {
            [0.85, 0.65, 0.2, 1.0]
        };
        for d in [DVec3::X, DVec3::Y, DVec3::Z] {
            push_line(lines, p - d * s, p + d * s, col);
        }
    }
}
