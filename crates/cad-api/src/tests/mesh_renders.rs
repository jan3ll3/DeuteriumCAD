//! Mesh to CAD on real files, with pictures (needs the user's files, so
//! ignored by default):
//!
//! ```text
//! DEUTERIUMCAD_PREVIEW_DIR=target/mesh-preview DEUTERIUMCAD_MESH_DIR=<folder of STLs> \
//!     cargo test --release -p cad-api mesh_renders -- --ignored --nocapture
//! ```

use super::run;
use crate::Session;
use cad_render::{BODY_COLOR, Image, Item, Options, View, render};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Instant;

const OCARINA: &str =
    r"C:\Users\jnlx16\Downloads\Updated 12 Hole Ocarina - 2755765\files\ella_oc_a015R.stl";

fn out_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var("DEUTERIUMCAD_PREVIEW_DIR").ok()?);
    let d = if d.is_relative() {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(d)
    } else {
        d
    };
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

fn created(r: &serde_json::Value) -> Vec<String> {
    r["feature"]["created"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v["id"].as_str().or(v.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Pictures of `bodies` side by side: each list one panel.
fn picture(s: &Session, panels: &[(&[String], bool)], view: View, size: usize) -> Image {
    let images: Vec<Image> = panels
        .iter()
        .map(|(ids, edges)| {
            let meshes: Vec<_> = ids
                .iter()
                .filter_map(|id| s.document.body(crate::parse_body_id(&json!(id)).ok()?))
                .map(|b| cad_brep::tess::tessellate(b, &s.tess))
                .collect();
            let items: Vec<Item> = meshes
                .iter()
                .map(|m| Item {
                    mesh: m,
                    color: BODY_COLOR,
                    edges: *edges,
                    vertex_colors: None,
                })
                .collect();
            render(
                &items,
                &Options {
                    width: size,
                    height: size * 3 / 4,
                    view,
                    ..Options::default()
                },
            )
        })
        .collect();
    // Side by side.
    let h = images[0].height;
    let w: usize = images.iter().map(|i| i.width).sum();
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for img in &images {
            rgba.extend_from_slice(&img.rgba[y * img.width * 4..(y + 1) * img.width * 4]);
        }
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

fn save(img: &Image, name: &str) {
    if let Some(d) = out_dir() {
        let p = d.join(name);
        std::fs::write(&p, img.to_png()).unwrap();
        eprintln!("wrote {}", p.display());
    }
}

fn convert(s: &mut Session, body: &str, method: &str) -> Vec<String> {
    let t = Instant::now();
    let r = run(s, "mesh.convert", json!({"body": body, "method": method}));
    let ids = created(&r);
    let info = run(s, "body.info", json!({"body": ids[0]}));
    eprintln!(
        "  {method}: {:?}, {} faces, {} edges, {} validation issues, {:?}",
        t.elapsed(),
        info["faces"],
        info["edges"],
        info["validation_issues"].as_array().map_or(0, |a| a.len()),
        r["feature"]["messages"]
    );
    if let Some(issues) = info["validation_issues"].as_array() {
        for i in issues.iter().take(6) {
            eprintln!("    {i}");
        }
    }
    if std::env::var("DEUTERIUMCAD_MESH_DEBUG").is_ok() {
        let b = s
            .document
            .body(crate::parse_body_id(&json!(ids[0])).unwrap())
            .unwrap()
            .clone();
        for issue in cad_brep::validate::validate(&b).iter().take(3) {
            eprintln!("    issue {issue:?}");
            let text = format!("{issue:?}");
            for (fid, f) in b.faces.iter() {
                if text.contains(&format!("face: {fid:?}")) {
                    for &l in &f.loops {
                        for &c in &b.loops[l].coedges {
                            let e = &b.edges[b.coedges[c].edge];
                            eprintln!(
                                "      {:?} {:?} -> {:?} fwd {}",
                                b.coedges[c].edge,
                                b.vertices[e.start].point,
                                b.vertices[e.end].point,
                                b.coedges[c].forward
                            );
                        }
                    }
                }
            }
            for (eid, e) in b.edges.iter() {
                if text.contains(&format!("({eid:?})")) {
                    eprintln!(
                        "      edge {:?} -> {:?}, coedges {}",
                        b.vertices[e.start].point,
                        b.vertices[e.end].point,
                        e.coedges.len()
                    );
                    for &c in &e.coedges {
                        let l = b.coedges[c].owner;
                        let f = b.loops[l].face;
                        if let cad_geom::Surface::Plane(p) = &b.faces[f].surface {
                            eprintln!(
                                "        face {f:?} normal {:?} fwd {}",
                                p.frame.z, b.coedges[c].forward
                            );
                        }
                    }
                }
            }
        }
    }
    ids
}

#[test]
#[ignore = "needs the user's mesh files; see the module documentation"]
fn ocarina_to_cad() {
    if !Path::new(OCARINA).exists() {
        eprintln!("{OCARINA} not found; skipped");
        return;
    }
    let mut s = Session::new();
    let t = Instant::now();
    let r = run(&mut s, "io.import", json!({"path": OCARINA}));
    let mesh = created(&r);
    eprintln!("ocarina import {:?}", t.elapsed());
    eprintln!("{}", run(&mut s, "mesh.info", json!({"body": mesh[0]})));
    let view = View::along(cad_math::Vec3::new(-1.0, 1.2, -0.9));
    if std::env::var("DEUTERIUMCAD_ORGANIC_ONLY").is_err() {
        let prismatic = convert(&mut s, &mesh[0], "prismatic");
        let img = picture(&s, &[(&mesh, false), (&prismatic, true)], view, 900);
        save(&img, "ocarina_mesh_vs_prismatic.png");
    }
    for (method, patches, name) in [
        ("subdivision", 400, "ocarina_subdivision_400"),
        ("patches", 400, "ocarina_patches_400"),
        ("subdivision", 1500, "ocarina_subdivision_1500"),
    ] {
        let t = Instant::now();
        let r = run(
            &mut s,
            "mesh.convert",
            json!({"body": mesh[0], "method": method, "patches": patches}),
        );
        let ids = created(&r);
        let info = run(&mut s, "body.info", json!({"body": ids[0]}));
        eprintln!(
            "{name}: {:?}, {} faces, {} validation issues, volume {} (mesh 80730), {}",
            t.elapsed(),
            info["faces"],
            info["validation_issues"].as_array().map_or(0, |a| a.len()),
            info["volume"],
            r["feature"]["messages"]
        );
        let img = picture(&s, &[(&mesh, false), (&ids, true)], view, 900);
        save(&img, &format!("{name}.png"));
        let img = picture(&s, &[(&ids, false)], view, 1200);
        save(&img, &format!("{name}_shaded.png"));
    }
}

#[test]
#[ignore = "needs the user's mesh files; see the module documentation"]
fn mobile_home_to_cad() {
    let Ok(dir) = std::env::var("DEUTERIUMCAD_MESH_DIR") else {
        eprintln!("DEUTERIUMCAD_MESH_DIR not set; skipped");
        return;
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|e| e == "stl") && !p.to_string_lossy().contains("No_Glass")
        })
        .collect();
    files.sort();
    let mut s = Session::new();
    let mut meshes = Vec::new();
    let mut solids = Vec::new();
    for f in &files {
        let t = Instant::now();
        let r = run(&mut s, "io.import", json!({"path": f.to_str().unwrap()}));
        let ids = created(&r);
        let info = run(&mut s, "mesh.info", json!({"body": ids[0]}));
        eprintln!(
            "{}: {} triangles, closed {}, import {:?}",
            f.file_name().unwrap().to_string_lossy(),
            info["triangles"],
            info["closed"],
            t.elapsed()
        );
        let method = std::env::var("DEUTERIUMCAD_METHOD").unwrap_or_else(|_| "prismatic".into());
        solids.extend(convert(&mut s, &ids[0], &method));
        meshes.extend(ids);
    }
    let view = View::along(cad_math::Vec3::new(-1.0, 1.4, -0.8));
    let img = picture(&s, &[(&meshes, false), (&solids, true)], view, 1000);
    save(&img, "mobile_home_mesh_vs_prismatic.png");
    let img = picture(&s, &[(&solids, true)], view, 1600);
    save(&img, "mobile_home_prismatic.png");
    // Close-ups: each converted part on its own.
    for (f, id) in files.iter().zip(&solids) {
        let name = f.file_stem().unwrap().to_string_lossy();
        let img = picture(&s, &[(std::slice::from_ref(id), true)], view, 700);
        let method = std::env::var("DEUTERIUMCAD_METHOD").unwrap_or_else(|_| "prismatic".into());
        save(&img, &format!("part_{name}_{method}.png"));
    }
}

/// A mesh body drawn with a colour per face group.
fn group_picture(s: &Session, body: &str, view: View, size: usize) -> Image {
    let b = s
        .document
        .body(crate::parse_body_id(&json!(body)).unwrap())
        .unwrap();
    let mesh = b.mesh.as_ref().unwrap();
    let groups = b.mesh_groups.as_ref().unwrap();
    let d = mesh.display(cad_brep::tess::MESH_CREASE_ANGLE);
    let f = |p: [f32; 3]| cad_math::Vec3::new(p[0] as f64, p[1] as f64, p[2] as f64);
    let positions: Vec<_> = d.positions.iter().map(|&p| f(p)).collect();
    let normals: Vec<_> = d.normals.iter().map(|&p| f(p)).collect();
    let mut per_group: Vec<Vec<u32>> = vec![Vec::new(); groups.count as usize];
    for (t, &g) in groups.of_triangle.iter().enumerate() {
        per_group[g as usize].extend_from_slice(&d.indices[t * 3..t * 3 + 3]);
    }
    let meshes: Vec<cad_brep::tess::BodyMesh> = per_group
        .into_iter()
        .map(|indices| cad_brep::tess::BodyMesh {
            faces: vec![cad_brep::tess::FaceMesh {
                face: None,
                positions: positions.clone(),
                normals: normals.clone(),
                uvs: Vec::new(),
                indices,
            }],
            edges: Vec::new(),
            bbox: mesh.bbox(),
        })
        .collect();
    // Well-separated hues (golden angle).
    let color = |g: usize| {
        let h = (g as f32 * 0.618_034).fract() * 6.0;
        let x = 1.0 - (h % 2.0 - 1.0).abs();
        let (r, gr, b) = match h as u32 {
            0 => (1.0, x, 0.0),
            1 => (x, 1.0, 0.0),
            2 => (0.0, 1.0, x),
            3 => (0.0, x, 1.0),
            4 => (x, 0.0, 1.0),
            _ => (1.0, 0.0, x),
        };
        [0.35 + 0.55 * r, 0.35 + 0.55 * gr, 0.35 + 0.55 * b]
    };
    let items: Vec<Item> = meshes
        .iter()
        .enumerate()
        .map(|(g, m)| Item {
            mesh: m,
            color: color(g),
            edges: false,
            vertex_colors: None,
        })
        .collect();
    render(
        &items,
        &Options {
            width: size,
            height: size * 3 / 4,
            view,
            ..Options::default()
        },
    )
}

#[test]
#[ignore = "needs the user's mesh files; see the module documentation"]
fn face_groups_pictures() {
    if !Path::new(OCARINA).exists() {
        eprintln!("{OCARINA} not found; skipped");
        return;
    }
    let mut s = Session::new();
    let r = run(&mut s, "io.import", json!({"path": OCARINA}));
    let mesh = created(&r);
    let view = View::along(cad_math::Vec3::new(-1.0, 1.2, -0.9));
    for (angle, min) in [(20.0, 0.1), (8.0, 0.05)] {
        let t = Instant::now();
        let r = run(
            &mut s,
            "mesh.face_groups",
            json!({"body": mesh[0], "angle": angle, "min_size": min}),
        );
        eprintln!(
            "ocarina fast groups angle {angle} min {min}%: {} groups in {:?}",
            r["groups"],
            t.elapsed()
        );
        save(
            &group_picture(&s, &mesh[0], view, 900),
            &format!("ocarina_groups_{angle}.png"),
        );
    }
    if let Ok(dir) = std::env::var("DEUTERIUMCAD_MESH_DIR") {
        for name in ["Walls", "Electric_Meter", "Gutters_and_Downspouts"] {
            let path = Path::new(&dir).join(format!("{name}.stl"));
            let mut s = Session::new();
            let r = run(&mut s, "io.import", json!({"path": path.to_str().unwrap()}));
            let mesh = created(&r);
            let r = run(&mut s, "mesh.face_groups", json!({"body": mesh[0]}));
            eprintln!("{name}: {} groups", r["groups"]);
            let view = View::along(cad_math::Vec3::new(-1.0, 1.4, -0.8));
            save(
                &group_picture(&s, &mesh[0], view, 900),
                &format!("groups_{name}.png"),
            );
        }
    }
}

#[test]
#[ignore = "needs the user's mesh files; diagnostics"]
fn ocarina_reduce_counts() {
    if !Path::new(OCARINA).exists() {
        return;
    }
    let mut s = Session::new();
    let r = run(&mut s, "io.import", json!({"path": OCARINA}));
    let id = crate::parse_body_id(&json!(created(&r)[0])).unwrap();
    let mut m = (**s.document.body(id).unwrap().mesh.as_ref().unwrap()).clone();
    m.orient();
    let topo = m.topology();
    eprintln!(
        "closed {} components {} boundary loops {}",
        topo.is_closed_manifold(),
        topo.components().iter().count(),
        topo.boundary_loops().count()
    );
    let p = m.props();
    eprintln!(
        "euler V-E+F: {}",
        m.vertex_count() as i64 - (m.triangle_count() as i64 * 3 / 2) + m.triangle_count() as i64
    );
    eprintln!("{p:?}");
    for (target, feature) in [(200, Some(40f64.to_radians())), (200, None), (2000, None)] {
        let t = Instant::now();
        let r = cad_mesh::reduce::reduce(
            &m,
            &topo,
            &cad_mesh::ReduceOptions {
                target_triangles: target,
                feature_angle: feature,
                ..Default::default()
            },
        );
        eprintln!(
            "target {target} feature {feature:?}: {} triangles in {:?}",
            r.mesh.triangle_count(),
            t.elapsed()
        );
    }
}

/// The mesh coloured by each vertex's distance (green within `tol`, red at
/// three times it).
fn deviation_picture(
    mesh: &cad_mesh::Mesh,
    dist: &[f64],
    tol: f64,
    view: View,
    size: usize,
) -> Image {
    let d = mesh.display(cad_brep::tess::MESH_CREASE_ANGLE);
    let mut colors = vec![[0.5f32; 3]; d.positions.len()];
    for (t, tri) in mesh.triangles.iter().enumerate() {
        for k in 0..3 {
            let di = d.indices[t * 3 + k] as usize;
            colors[di] = cad_render::deviation_color(dist[tri[k] as usize], tol);
        }
    }
    let f = |p: [f32; 3]| cad_math::Vec3::new(p[0] as f64, p[1] as f64, p[2] as f64);
    let bm = cad_brep::tess::BodyMesh {
        faces: vec![cad_brep::tess::FaceMesh {
            face: None,
            positions: d.positions.iter().map(|&p| f(p)).collect(),
            normals: d.normals.iter().map(|&p| f(p)).collect(),
            uvs: Vec::new(),
            indices: d.indices.clone(),
        }],
        edges: Vec::new(),
        bbox: mesh.bbox(),
    };
    render(
        &[Item {
            mesh: &bm,
            color: BODY_COLOR,
            edges: false,
            vertex_colors: Some(&colors),
        }],
        &Options {
            width: size,
            height: size * 3 / 4,
            view,
            ..Options::default()
        },
    )
}

#[test]
#[ignore = "needs the user's mesh files; see the module documentation"]
fn ocarina_deviation_map() {
    if !Path::new(OCARINA).exists() {
        return;
    }
    let mut s = Session::new();
    let r = run(&mut s, "io.import", json!({"path": OCARINA}));
    let id = crate::parse_body_id(&json!(created(&r)[0])).unwrap();
    let mesh = (**s.document.body(id).unwrap().mesh.as_ref().unwrap()).clone();
    let controls: usize = std::env::var("DEUTERIUMCAD_CONTROLS")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(6);
    let aligned = std::env::var("DEUTERIUMCAD_ALIGNED").is_ok();
    let patches: usize = std::env::var("DEUTERIUMCAD_PATCHES")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(if aligned { 4000 } else { 400 });
    let t = Instant::now();
    let (body, report) = cad_model::organic_body(
        &mesh,
        1,
        cad_math::Tolerance::default(),
        &cad_model::OrganicOptions {
            patches,
            controls,
            tolerance: Some(0.1),
            aligned,
        },
    )
    .unwrap();
    eprintln!(
        "organic aligned {aligned} patches {} controls {controls}: {:?} {:?}, {} validation issues",
        report.patches,
        t.elapsed(),
        report.deviation,
        cad_brep::validate::validate(&body).len()
    );
    let tag = if aligned { "auto" } else { "decimated" };
    let view = View::along(cad_math::Vec3::new(-1.0, 1.2, -0.9));
    let bm = cad_brep::tess::tessellate(&body, &s.tess);
    let img = render(
        &[Item {
            mesh: &bm,
            color: BODY_COLOR,
            edges: true,
            vertex_colors: None,
        }],
        &Options {
            width: 1000,
            height: 750,
            view,
            ..Options::default()
        },
    );
    save(&img, &format!("ocarina_body_{tag}_{controls}.png"));
    save(
        &deviation_picture(&mesh, &report.distances, 0.1, view, 1000),
        &format!("ocarina_deviation_{tag}_{controls}.png"),
    );
    let back = View::along(cad_math::Vec3::new(1.0, -1.2, -0.9));
    save(
        &deviation_picture(&mesh, &report.distances, 0.1, back, 1000),
        &format!("ocarina_deviation_{tag}_{controls}_back.png"),
    );
}
