use super::*;
use cad_math::Vec3;

fn read(text: &str) -> ImportResult {
    read_obj(text.as_bytes(), "part").unwrap()
}

const SQUARE: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n";

#[test]
fn quads_and_ngons_are_fan_triangulated() {
    let r = read(&format!("{SQUARE}v 0.5 1.5 0\nf 1 2 3 4\nf 1 2 3 4 5\n"));
    assert_eq!(r.meshes.len(), 1);
    let m = &r.meshes[0];
    assert_eq!(m.name, "part");
    assert_eq!(m.mesh.triangle_count(), 2 + 3);
    assert_eq!(&m.mesh.indices[..6], &[0, 1, 2, 0, 2, 3]);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn negative_indices_are_relative() {
    let r = read(&format!("{SQUARE}f -4 -3 -2\nv 5 5 5\nf -1 -2 -3\n"));
    let m = &r.meshes[0].mesh;
    assert_eq!(m.triangle_count(), 2);
    assert_eq!(m.triangle(0)[0], Vec3::ZERO);
    // Second face: vertices 5, 4, 3 (1-based).
    assert_eq!(m.triangle(1)[0], Vec3::splat(5.0));
    assert_eq!(m.triangle(1)[1], Vec3::new(0.0, 1.0, 0.0));
}

#[test]
fn slash_forms_and_extras() {
    let text = "v 0 0 0 1\nv 1 0 0 0.5 0.1 0.2 0.3\nv 0 1 0\nvt 0 0\nvn 0 0 1\n\
                f 1 2 3\nf 1/1 2/1 3/1\nf 1//1 2//1 3//1\nf 1/1/1 2/1/1 3/1/1\n";
    let r = read(text);
    let m = &r.meshes[0].mesh;
    assert_eq!(m.triangle_count(), 4);
    assert_eq!(m.positions.len(), 3);
    assert_eq!(m.positions[1], Vec3::new(1.0, 0.0, 0.0));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn continuation_comments_and_crlf() {
    let text = "# header\r\nv 0 0 0\r\nv 1 0 0\r\n\r\nv 1 1 0 # corner\r\nv 0 1 0\r\n\
                f 1 2 \\\r\n  3 \\\r\n  4\r\n";
    let r = read(text);
    assert_eq!(r.meshes[0].mesh.triangle_count(), 2);
    assert_eq!(r.meshes[0].mesh.positions.len(), 4);
}

#[test]
fn objects_and_groups() {
    let text = format!(
        "{SQUARE}v 2 0 0\nv 2 1 0\n\
         f 1 2 3\n\
         o first\ng a\nf 1 2 3\nf 1 3 4\ng b\nf 1 2 4\n\
         o second\nf 2 5 6\ng c\ng d\nf 5 6 3\n"
    );
    let r = read(&text);
    let names: Vec<_> = r.meshes.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["part", "first", "second"]);
    let first = &r.meshes[1].mesh;
    assert_eq!(first.triangle_count(), 3);
    assert_eq!(first.positions.len(), 4);
    assert_eq!(first.groups.len(), 2);
    let g = |i: usize| {
        let g = &first.groups[i];
        (g.name.clone(), g.start, g.count)
    };
    assert_eq!(g(0), ("a".to_string(), 0, 2));
    assert_eq!(g(1), ("b".to_string(), 2, 1));
    let second = &r.meshes[2].mesh;
    // Only the used vertices: 2, 5, 6, 3.
    assert_eq!(second.positions.len(), 4);
    assert_eq!(second.positions[0], Vec3::new(1.0, 0.0, 0.0));
    // The empty group "c" is dropped.
    assert_eq!(second.groups.len(), 1);
    assert_eq!(second.groups[0].name, "d");
    assert!(second.indices.iter().all(|&i| (i as usize) < 4));
}

#[test]
fn bad_faces_are_skipped_with_one_warning() {
    let text = format!("{SQUARE}f 1 2 3\nf 1 2 9\nf 1 2 x\nf 0 1 2\nf -9 1 2\nf 1 2\nf 1 3 4\n");
    let r = read(&text);
    assert_eq!(r.meshes[0].mesh.triangle_count(), 2);
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
    assert!(r.warnings[0].starts_with("5 OBJ faces skipped"));
}

#[test]
fn bad_vertex_keeps_numbering() {
    let r = read("v 0 0 0\nv 1 oops 0\nv 1 0 0\nv 0 1 0\nf 1 3 4\nf 1 2 3\n");
    assert_eq!(r.meshes[0].mesh.triangle_count(), 1);
    assert_eq!(r.meshes[0].mesh.positions[1], Vec3::new(1.0, 0.0, 0.0));
    assert_eq!(r.warnings.len(), 2);
}

#[test]
fn unsupported_statements_warn_once_per_kind() {
    let text = format!(
        "mtllib a.mtl\nusemtl m\ns off\n{SQUARE}l 1 2\nl 2 3\np 1\ncstype bspline\n\
         curv 0 1 1 2\nsurf 0 1 0 1 1 2\nwhatever 1\nf 1 2 3\n"
    );
    let r = read(&text);
    assert_eq!(r.warnings.len(), 4, "{:?}", r.warnings);
    assert!(
        r.warnings
            .contains(&"OBJ curves and surfaces are not imported".to_string())
    );
    assert!(r.warnings.iter().any(|w| w.contains("lines")));
}

#[test]
fn no_faces_is_an_error() {
    assert!(read_obj(SQUARE.as_bytes(), "x").is_err());
    assert!(read_obj(b"", "x").is_err());
    assert!(read_obj(b"f 1 2 3\n", "x").is_err());
    assert!(read_obj(&[0xff, 0xfe, b'\n', 0x00], "x").is_err());
}

#[test]
fn round_trip_with_writer() {
    use cad_brep::primitives::{box_body, cylinder_body};
    use cad_geom::TessTol;
    use cad_math::{Frame, Tolerance};
    let tol = Tolerance::default();
    let a = box_body(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0), 1, tol).unwrap();
    let frame = Frame::from_normal(Vec3::new(50.0, 0.0, 0.0), Vec3::Z);
    let b = cylinder_body(frame, 5.0, 12.0, 2, tol).unwrap();
    let meshes = vec![
        (
            "box".to_string(),
            TriMesh::from_body(&a, &TessTol::default()),
        ),
        (
            "cyl".to_string(),
            TriMesh::from_body(&b, &TessTol::default()),
        ),
    ];
    let mut out = Vec::new();
    write_obj(&mut out, &meshes).unwrap();
    let r = read_obj(&out, "rt").unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(r.meshes.len(), 2);
    for ((name, orig), back) in meshes.iter().zip(&r.meshes) {
        assert_eq!(&back.name, name);
        assert_eq!(back.mesh.triangle_count(), orig.triangle_count());
        assert_eq!(back.mesh.groups.len(), orig.groups.len());
        for t in 0..orig.triangle_count() {
            for (p, q) in orig.triangle(t).iter().zip(back.mesh.triangle(t)) {
                assert!((*p - q).length() < 1e-5, "{p:?} vs {q:?}");
            }
        }
    }
}

/// `cargo test -p cad-io --release obj_parse_speed -- --ignored --nocapture`
#[test]
#[ignore]
fn obj_parse_speed() {
    use std::fmt::Write;
    let n = 1001usize;
    let mut text = String::with_capacity(160 << 20);
    for j in 0..n {
        for i in 0..n {
            writeln!(
                text,
                "v {} {} {}",
                i as f64 * 0.1,
                j as f64 * 0.1,
                (i * j % 7) as f64
            )
            .unwrap();
        }
    }
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = j * n + i + 1;
            let (b, c, d) = (a + 1, a + n + 1, a + n);
            writeln!(text, "f {a} {b} {c}\nf {a} {c} {d}").unwrap();
        }
    }
    let start = std::time::Instant::now();
    let r = read_obj(text.as_bytes(), "grid").unwrap();
    let dt = start.elapsed();
    let m = &r.meshes[0].mesh;
    println!(
        "parsed {} MB, {} vertices, {} triangles in {dt:?}",
        text.len() >> 20,
        m.positions.len(),
        m.triangle_count()
    );
    assert_eq!(m.triangle_count(), 2_000_000);
}
