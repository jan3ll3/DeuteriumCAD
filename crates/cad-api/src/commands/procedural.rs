//! Procedural shapes: lattice infills (gyroid, Schwarz P, diamond, cubic
//! struts) clipped to a body, made as mesh bodies.

use super::*;

pub(super) fn run(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let body = bodies_or_selection(s, args, "body")?[0];
    let b = s.document.body(body).ok_or_else(|| {
        ApiError::State(format!("body {} does not exist", body_id_to_string(body)))
    })?;
    if b.is_mesh() || b.is_sheet() {
        return Err(ApiError::InvalidParam(
            "a lattice fills a solid body".into(),
        ));
    }
    let kind_name = str_opt(args, "type")?.unwrap_or("gyroid");
    let kind = cad_sim::LatticeKind::parse(kind_name).ok_or_else(|| {
        ApiError::InvalidParam(format!(
            "unknown lattice '{kind_name}' (gyroid, schwarz_p, diamond, cubic)"
        ))
    })?;
    let cell = f64_opt(args, "cell")?.unwrap_or(10.0);
    let thickness = f64_opt(args, "thickness")?.unwrap_or(cell * 0.15);
    if cell <= 0.0 || thickness <= 0.0 || thickness >= cell {
        return Err(ApiError::InvalidParam(
            "the cell and thickness must be positive, the thickness below the cell".into(),
        ));
    }
    let mesh = tessellate(b, &s.tess);
    let tris: Vec<cad_sim::Tri> = mesh
        .faces
        .iter()
        .flat_map(|f| {
            f.indices.as_chunks::<3>().0.iter().map(move |t| {
                [
                    f.positions[t[0] as usize],
                    f.positions[t[1] as usize],
                    f.positions[t[2] as usize],
                ]
            })
        })
        .collect();
    // About three nodes across a wall, within a budget of nodes.
    let longest = b.bbox().size().max_element();
    let wanted = (longest / (thickness / 3.0)).ceil();
    let resolution = f64_opt(args, "resolution")?
        .unwrap_or(wanted)
        .clamp(16.0, 160.0) as usize;
    let grid =
        cad_sim::Grid::voxelize(&tris, resolution).map_err(|e| ApiError::Failed(e.to_string()))?;
    let field = cad_sim::lattice_field(&grid, kind, cell, thickness);
    let (verts, idx) = cad_sim::iso_mesh(&grid, &field, 0.0);
    if idx.is_empty() {
        return Err(ApiError::Failed(
            "the lattice is empty: make the cell smaller or the walls thicker".into(),
        ));
    }
    let name = format!("{} ({kind_name})", s.body_name(body));
    let m = cad_mesh::Mesh::from_f64(&verts, &idx);
    let id = s.document.add_import("Lattice", vec![], vec![(name, m)]);
    let mut done = finish_feature(s, id)?;
    done["lattice"] = json!({
        "type": kind_name,
        "cell": cell,
        "thickness": thickness,
        "resolution": resolution,
        "triangles": idx.len() / 3,
    });
    Ok(done)
}
