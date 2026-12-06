//! Exact trimming of a cylinder's two overlapping rim blends. Building the
//! radial section first avoids coincident cylindrical tool faces and the
//! periodic seam ambiguities of a three-dimensional boolean.

use super::{Blend, name_after};
use crate::{ModelResult, RevolveParams, revolve};
use cad_brep::{Body, EdgeId, TopoName};
use cad_geom::{Curve3, Surface};
use cad_math::{Frame, Vec2};
use cad_sketch::{Sketch, extract_profiles};
use std::f64::consts::TAU;

pub(super) fn resolve(
    body: &Body,
    edges: &[EdgeId],
    blend: &Blend,
    feature: u32,
) -> Option<ModelResult<Body>> {
    if body.faces.len() != 3 || edges.len() != 2 {
        return None;
    }
    let (_, wall) = body
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))?;
    let Surface::Cylinder(cylinder) = &wall.surface else {
        return None;
    };
    if !wall.same_sense {
        return None;
    }
    let axis = cylinder.frame.z;
    let mut heights = Vec::new();
    for &e in edges {
        let edge = &body.edges[e];
        let Curve3::Circle(circle) = &edge.curve else {
            return None;
        };
        let delta = circle.frame.origin - cylinder.frame.origin;
        if (edge.interval.length() - TAU).abs() > body.tol.param
            || (circle.radius - cylinder.radius).abs() > body.tol.linear
            || circle.frame.z.cross(axis).length() > body.tol.angular
            || delta.cross(axis).length() > body.tol.linear
        {
            return None;
        }
        heights.push(delta.dot(axis));
    }
    heights.sort_by(f64::total_cmp);
    let (lo, hi) = (heights[0], heights[1]);
    let height = hi - lo;
    let size = match blend {
        Blend::Fillet(r) => *r,
        Blend::Chamfer(a, b) if (a - b).abs() <= body.tol.linear => *a,
        _ => return None,
    };
    if height <= body.tol.linear
        || size <= height / 2.0
        || size >= cylinder.radius - body.tol.linear
    {
        return None;
    }
    let caps: Vec<_> = body
        .faces
        .iter()
        .filter(|(_, f)| matches!(f.surface, Surface::Plane(_)))
        .collect();
    if caps.len() != 2 || caps.iter().any(|(_, f)| {
        f.loops.len() != 1 || !body.loops[f.loops[0]].outer
            || !matches!(&f.surface, Surface::Plane(p) if p.frame.z.cross(axis).length() <= body.tol.angular)
    }) {
        return None;
    }
    let radius = cylinder.radius;
    let bottom = Vec2::new(radius - size, 0.0);
    let top = Vec2::new(radius - size, height);
    let middle = Vec2::new(
        match blend {
            Blend::Fillet(_) => {
                radius - size + (size * size - (size - height / 2.0).powi(2)).sqrt()
            }
            _ => radius - size + height / 2.0,
        },
        height / 2.0,
    );
    let mut sketch = Sketch::new();
    sketch.add_line(Vec2::ZERO, bottom);
    match blend {
        Blend::Fillet(_) => {
            sketch.add_arc(Vec2::new(radius - size, size), bottom, middle);
            sketch.add_arc(Vec2::new(radius - size, height - size), middle, top);
        }
        _ => {
            sketch.add_line(bottom, middle);
            sketch.add_line(middle, top);
        }
    }
    sketch.add_line(top, Vec2::new(0.0, height));
    sketch.add_line(Vec2::new(0.0, height), Vec2::ZERO);
    let profiles = extract_profiles(&sketch, &body.tol);
    if profiles.len() != 1 {
        return None;
    }
    let frame = Frame {
        origin: cylinder.frame.origin + axis * lo,
        x: cylinder.frame.x,
        y: axis,
        z: cylinder.frame.x.cross(axis),
    };
    let result = revolve(
        &profiles[0],
        &frame,
        &RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle: TAU,
        },
        feature,
        body.tol,
    )
    .map(|out| {
        let parents: Vec<_> = edges.iter().map(|&e| body.edges[e].name).collect();
        let mut out = name_after(
            out,
            TopoName::derived(feature, "rim_overlap", &parents),
            feature,
        );
        // The planar caps survive the operation and keep their names.
        for (_, f) in out.faces.iter_mut() {
            if let Surface::Plane(p) = &f.surface {
                for (_, old) in &caps {
                    if let Surface::Plane(q) = &old.surface
                        && (p.frame.origin - q.frame.origin).dot(axis).abs() <= body.tol.linear
                    {
                        f.name = old.name;
                    }
                }
            }
        }
        out.dissolved.clone_from(&body.dissolved);
        let replacement = out
            .faces
            .iter()
            .find(|(_, f)| !matches!(f.surface, Surface::Plane(_)))
            .unwrap()
            .1
            .name;
        out.dissolved.push((wall.name, replacement));
        out
    });
    Some(result)
}
