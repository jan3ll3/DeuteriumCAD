//! How big documents are on disk (measurements for the file format; needs
//! the user's worst-case SVG and STL, so ignored by default).
//!
//! `cargo test --release -p cad-api file_size -- --ignored --nocapture`

use super::run;
use crate::Session;
use serde_json::json;
use std::time::{Duration, Instant};

const SVG: &str = r"C:\Users\jnlx16\Downloads\Pasted-20261009-142442.svg";
const OCARINA: &str =
    r"C:\Users\jnlx16\Downloads\Updated 12 Hole Ocarina - 2755765\files\ella_oc_a015R.stl";

/// Best of a few runs (the first one warms caches and thread pools).
fn best<T>(runs: usize, mut f: impl FnMut() -> T) -> (T, Duration) {
    let mut out = None;
    let mut best = Duration::MAX;
    for _ in 0..runs {
        let t = Instant::now();
        let v = f();
        best = best.min(t.elapsed());
        out = Some(v);
    }
    (out.unwrap(), best)
}

fn kb(n: usize) -> String {
    format!("{:.1} KB", n as f64 / 1024.0)
}

/// Version 1 text against version 2 container sizes and times.
fn report(label: &str, s: &Session) {
    let (pretty, t_pretty) = best(1, || {
        cad_io::native::document_to_string(&s.document).unwrap()
    });
    let def = s.document.def();
    let compact = ron::to_string(&cad_io::native::NativeFile {
        format: "deuteriumcad".into(),
        version: 1,
        document: def.clone(),
    })
    .unwrap();
    let z_compact = miniz_oxide::deflate::compress_to_vec(compact.as_bytes(), 6);
    let (_, t_parse) = best(1, || cad_io::native::document_from_str(&pretty).unwrap());
    eprintln!(
        "{label}: v1 pretty {} (save {t_pretty:?}, open {t_parse:?}), compact {}, \
         deflate compact {}",
        kb(pretty.len()),
        kb(compact.len()),
        kb(z_compact.len()),
    );
    let (v2, t_save) = best(3, || {
        cad_io::native::document_to_bytes(&s.document).unwrap()
    });
    let (back, t_open) = best(3, || cad_io::native::document_from_bytes(&v2).unwrap());
    assert_eq!(back.def(), s.document.def());
    let m = cad_io::native::read_manifest(&v2).unwrap();
    let blob_bytes: u64 = m.blobs.iter().map(|b| b.size).sum();
    eprintln!(
        "{label}: v2 {} (save {t_save:?}, open {t_open:?}; {} blobs, {} encoded)",
        kb(v2.len()),
        m.blobs.len(),
        kb(blob_bytes as usize),
    );
    // Where the bytes go, and what other deflate levels would give.
    let zip = cad_io::zip::ZipArchive::new(&v2).unwrap();
    for e in zip.entries() {
        let data = zip.read(e).unwrap();
        let levels: Vec<String> = [1u8, 3, 6, 9]
            .iter()
            .map(|&l| {
                let (z, t) = best(1, || miniz_oxide::deflate::compress_to_vec(&data, l));
                format!("L{l} {} {t:?}", kb(z.len()))
            })
            .collect();
        eprintln!(
            "    {}: {} -> {} | {}",
            e.name,
            kb(e.size as usize),
            kb(e.compressed_size as usize),
            levels.join(", ")
        );
    }
    // Through the file system, as document.save / document.open do.
    let dir = std::env::temp_dir().join("deuteriumcad-file-size");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("measure.cadt");
    let (_, t_fsave) = best(3, || cad_io::save_document(&path, &s.document).unwrap());
    let (_, t_fopen) = best(3, || cad_io::load_document(&path).unwrap());
    eprintln!("{label}: v2 file save {t_fsave:?}, open {t_fopen:?}");
}

fn sphere_stl(n_lat: usize, n_lon: usize) -> Vec<u8> {
    use cad_math::Point3;
    let mut mesh = cad_io::TriMesh::default();
    let r = 40.0;
    mesh.positions.push(Point3::new(0.0, 0.0, r));
    for i in 1..n_lat {
        let th = std::f64::consts::PI * i as f64 / n_lat as f64;
        for j in 0..n_lon {
            let ph = std::f64::consts::TAU * j as f64 / n_lon as f64;
            mesh.positions.push(Point3::new(
                r * th.sin() * ph.cos(),
                r * th.sin() * ph.sin(),
                r * th.cos(),
            ));
        }
    }
    mesh.positions.push(Point3::new(0.0, 0.0, -r));
    let south = (mesh.positions.len() - 1) as u32;
    let at = |i: usize, j: usize| (1 + (i - 1) * n_lon + j % n_lon) as u32;
    for j in 0..n_lon {
        mesh.indices.extend([0, at(1, j), at(1, j + 1)]);
        mesh.indices
            .extend([south, at(n_lat - 1, j + 1), at(n_lat - 1, j)]);
    }
    for i in 1..n_lat - 1 {
        for j in 0..n_lon {
            let (a, b, c, d) = (at(i, j), at(i, j + 1), at(i + 1, j), at(i + 1, j + 1));
            mesh.indices.extend([a, c, d, a, d, b]);
        }
    }
    let mut out = Vec::new();
    cad_io::write_stl(&mut out, &mesh, "sphere", cad_io::StlFormat::Binary).unwrap();
    out
}

#[test]
#[ignore = "file size measurements; run with --ignored --nocapture (release)"]
fn document_sizes() {
    // A mesh import: a 100k-triangle sphere (kept as a mesh body).
    let dir = std::env::temp_dir().join("deuteriumcad-file-size");
    std::fs::create_dir_all(&dir).unwrap();
    let stl = dir.join("sphere.stl");
    let bytes = sphere_stl(160, 320);
    eprintln!("sphere.stl: {}", kb(bytes.len()));
    std::fs::write(&stl, &bytes).unwrap();
    let mut s = Session::new();
    let t = Instant::now();
    run(&mut s, "io.import", json!({"path": stl.to_str().unwrap()}));
    eprintln!("import: {:?}", t.elapsed());
    report("100k-triangle sphere mesh", &s);

    if !std::path::Path::new(SVG).exists() {
        eprintln!("{SVG} not found; skipped");
        return;
    }
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    run(
        &mut s,
        "sketch.import_drawing",
        json!({"path": SVG, "fit_width": 200, "anchor": "center"}),
    );
    report("worst-case sketch", &s);
    let sketch = s.active_sketch.unwrap();
    let (pid, pos) = {
        let sk = &s.document.sketch(sketch).unwrap().sketch;
        sk.points().nth(500).unwrap()
    };
    run(
        &mut s,
        "sketch.move_point",
        json!({"point": pid.0, "to": [pos.x + 0.1, pos.y]}),
    );
    let _ = crate::execute(
        &mut s,
        "model.extrude",
        &json!({"distance": 3, "sketch": sketch.0}),
    );
    report("worst-case sketch + extrude all", &s);
}

/// The user's organic STL (176k triangles, 8.8 MB): the mesh acceptance
/// target is a design at most 1.5x the STL.
#[test]
#[ignore = "file size measurements; run with --ignored --nocapture (release)"]
fn organic_mesh_size() {
    let Ok(stl) = std::fs::metadata(OCARINA) else {
        eprintln!("{OCARINA} not found; skipped");
        return;
    };
    let mut s = Session::new();
    let t = Instant::now();
    run(&mut s, "io.import", json!({"path": OCARINA}));
    eprintln!(
        "ocarina STL: {}, import {:?}",
        kb(stl.len() as usize),
        t.elapsed()
    );
    report("ocarina mesh", &s);
    let v2 = cad_io::native::document_to_bytes(&s.document).unwrap();
    let ratio = v2.len() as f64 / stl.len() as f64;
    eprintln!("ocarina: design / STL = {ratio:.2}");
    assert!(ratio <= 1.5, "design is {ratio:.2}x the STL");
}
