//! Procedural surface textures as geometry (knurling, ribs, hexagonal and
//! Voronoi cells, noise), made as a mesh body from a solid (for printing
//! or rendering), optionally only on some faces.

use super::*;
use cad_brep::TopoName;
use cad_math::Vec3;

pub(super) fn run(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let body = bodies_or_selection(s, args, "body")?[0];
    let b = s.document.body(body).cloned().ok_or_else(|| {
        ApiError::State(format!("body {} does not exist", body_id_to_string(body)))
    })?;
    if b.is_mesh() || b.is_sheet() {
        return Err(ApiError::InvalidParam(
            "textures apply to solid bodies".into(),
        ));
    }
    let pattern_name = str_opt(args, "pattern")?.unwrap_or("knurl");
    let pattern = cad_mesh::TexturePattern::parse(pattern_name).ok_or_else(|| {
        ApiError::InvalidParam(format!(
            "unknown pattern '{pattern_name}' (knurl, ribs, hex, voronoi, noise)"
        ))
    })?;
    let period = f64_opt(args, "period")?.unwrap_or(2.0);
    let depth = f64_opt(args, "depth")?.unwrap_or(period * 0.2);
    if period <= 0.0 || depth == 0.0 || !depth.is_finite() {
        return Err(ApiError::InvalidParam(
            "the period must be positive and the depth not zero".into(),
        ));
    }
    let edge = f64_opt(args, "edge")?
        .unwrap_or(period / 6.0)
        .max(period / 20.0);
    // Keep the remeshed surface within a few million triangles.
    let area = mass_props(&tessellate(&b, &s.tess)).area;
    if area / (edge * edge * 0.433) > 4.0e6 {
        return Err(ApiError::InvalidParam(format!(
            "too fine for this body ({:.0} mm²): use a larger period or edge",
            area
        )));
    }
    let tess = cad_brep::tessellate(&b, &cad_geom::TessTol::fine());
    let tri = cad_io::mesh::TriMesh::from_body_mesh(&tess).welded(b.tol.linear * 10.0);
    let mesh = cad_mesh::Mesh::from_f64(&tri.positions, &tri.indices);
    // Faces to texture (default all): their triangles and the others'.
    let mask_faces: Vec<TopoName> = match get(args, "faces") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| sketch_project::parse_topo_ref(v).map(|(_, n)| n))
            .collect::<ApiResult<_>>()?,
        _ => vec![],
    };
    let (mut textured, mut others): (Vec<[Vec3; 3]>, Vec<[Vec3; 3]>) = (vec![], vec![]);
    if !mask_faces.is_empty() {
        for f in &tess.faces {
            let on = f
                .face
                .is_some_and(|id| mask_faces.contains(&b.faces[id].name));
            for t in f.indices.as_chunks::<3>().0 {
                let tri = [
                    f.positions[t[0] as usize],
                    f.positions[t[1] as usize],
                    f.positions[t[2] as usize],
                ];
                if on {
                    textured.push(tri);
                } else {
                    others.push(tri);
                }
            }
        }
        if textured.is_empty() {
            return Err(ApiError::InvalidParam(
                "none of the faces is on the body".into(),
            ));
        }
    }
    let opts = cad_mesh::TextureOptions {
        pattern,
        period,
        depth,
        edge,
        seed: f64_opt(args, "seed")?.unwrap_or(1.0) as u32,
    };
    let mask = (!mask_faces.is_empty()).then(|| cad_mesh::TextureMask {
        textured: &textured,
        others: &others,
    });
    let out = cad_mesh::texture(&mesh, mask, &opts);
    let name = format!("{} ({pattern_name})", s.body_name(body));
    let triangles = out.triangle_count();
    let id = s.document.add_import("Texture", vec![], vec![(name, out)]);
    let mut done = finish_feature(s, id)?;
    done["texture"] =
        json!({"pattern": pattern_name, "period": period, "depth": depth, "triangles": triangles});
    Ok(done)
}
