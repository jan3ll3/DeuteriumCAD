//! Writing meshes: STL, OBJ and 3MF in the units a slicer wants.

use crate::{
    MeshFormat, MeshUnit, encode_meshes, export_bodies, import_file, read_3mf, read_obj, read_stl,
    tessellate_bodies,
};
use cad_brep::primitives::{box_body, cylinder_body};
use cad_brep::{Body, mass_props, tessellate};
use cad_geom::TessTol;
use cad_math::{Frame, Tolerance, Vec3};

fn fine() -> TessTol {
    TessTol {
        chord: 0.002,
        angle: 3f64.to_radians(),
        max_len: 0.0,
    }
}

/// A 10 × 20 × 5 box and a cylinder of radius 3 and height 8.
fn fixture() -> (Body, Body) {
    let bx = box_body(
        Vec3::ZERO,
        Vec3::new(10.0, 20.0, 5.0),
        1,
        Tolerance::default(),
    )
    .unwrap();
    let cyl = cylinder_body(
        Frame::from_normal(Vec3::ZERO, Vec3::Z),
        3.0,
        8.0,
        2,
        Tolerance::default(),
    )
    .unwrap();
    (bx, cyl)
}

#[test]
fn formats_and_units_are_read_by_name() {
    for f in MeshFormat::ALL {
        assert_eq!(MeshFormat::parse(f.name()), Some(f), "{f:?}");
    }
    assert_eq!(MeshFormat::parse("STL-ASCII"), Some(MeshFormat::StlAscii));
    assert_eq!(MeshFormat::parse("stl_binary"), Some(MeshFormat::StlBinary));
    assert_eq!(MeshFormat::parse("step"), None);
    for u in MeshUnit::ALL {
        assert_eq!(MeshUnit::parse(u.short()), Some(u), "{u:?}");
        assert_eq!(MeshUnit::parse(u.threemf_name()), Some(u), "{u:?}");
    }
    assert_eq!(MeshUnit::parse(" Inches "), Some(MeshUnit::Inch));
    assert_eq!(MeshUnit::parse("furlong"), None);
    assert_eq!(MeshUnit::Inch.mm_per_unit(), 25.4);
}

#[test]
fn threemf_round_trip_keeps_bodies_names_units_and_volume() {
    let (bx, cyl) = fixture();
    let bodies = [
        ("Box <1> & \"co\"".to_string(), &bx),
        ("Cylinder".to_string(), &cyl),
    ];
    let meshes = tessellate_bodies(&bodies, &fine());
    assert_eq!(meshes.len(), 2);
    let cyl_volume = mass_props(&tessellate(&cyl, &fine())).volume;
    for unit in MeshUnit::ALL {
        let bytes = encode_meshes(&meshes, "two", MeshFormat::ThreeMf, unit).unwrap();
        // A package of three parts, the model naming its unit.
        let zip = crate::zip::ZipArchive::new(&bytes).unwrap();
        let names: Vec<String> = zip.entries().iter().map(|e| e.name.clone()).collect();
        assert_eq!(
            names,
            ["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"]
        );
        let model = String::from_utf8(zip.read(&zip.entries()[2]).unwrap()).unwrap();
        assert!(
            model.contains(&format!("unit=\"{}\"", unit.threemf_name())),
            "{unit:?}"
        );
        let back = read_3mf(&bytes, "x").unwrap();
        assert_eq!(back.meshes.len(), 2, "{unit:?}");
        assert_eq!(back.meshes[0].name, "Box <1> & \"co\"");
        assert_eq!(back.meshes[1].name, "Cylinder");
        // Back in millimetres whatever the unit; the vertices are shared.
        let b = &back.meshes[0].mesh;
        assert_eq!(b.triangle_count(), 12);
        assert_eq!(b.positions.len(), 8, "{unit:?}: welded");
        assert!((b.volume() - 1000.0).abs() < 1e-3, "{unit:?}");
        let c = &back.meshes[1].mesh;
        assert!((c.volume() - cyl_volume).abs() < 1e-3, "{unit:?}");
        // The cylinder is closed: every edge belongs to two triangles.
        let mut edges = std::collections::HashMap::new();
        for t in c.indices.chunks(3) {
            for k in 0..3 {
                let (a, b) = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]));
                *edges.entry((a, b)).or_insert(0) += 1;
            }
        }
        assert!(edges.values().all(|&n| n == 2), "{unit:?}: not closed");
    }
}

#[test]
fn stl_and_obj_are_scaled_to_the_unit() {
    let (bx, _) = fixture();
    let meshes = tessellate_bodies(&[("box".to_string(), &bx)], &TessTol::default());
    for (unit, per) in [(MeshUnit::Centimeter, 10.0), (MeshUnit::Inch, 25.4)] {
        let want = 1000.0 / (per * per * per);
        let stl = encode_meshes(&meshes, "box", MeshFormat::StlBinary, unit).unwrap();
        let back = read_stl(&stl).unwrap();
        assert_eq!(back.triangle_count(), 12);
        assert!((back.volume() - want).abs() < 1e-4, "{unit:?}");
        let ascii = encode_meshes(&meshes, "box", MeshFormat::StlAscii, unit).unwrap();
        assert!(ascii.starts_with(b"solid box"));
        let back = read_stl(&ascii).unwrap();
        assert!((back.volume() - want).abs() < 1e-4, "{unit:?} ascii");
        let obj = encode_meshes(&meshes, "box", MeshFormat::Obj, unit).unwrap();
        let back = read_obj(&obj, "box").unwrap();
        assert!(
            (back.meshes[0].mesh.volume() - want).abs() < 1e-4,
            "{unit:?} obj"
        );
    }
    // Binary STL: an 80 byte header, a count, 50 bytes a triangle.
    let stl = encode_meshes(&meshes, "box", MeshFormat::StlBinary, MeshUnit::Millimeter).unwrap();
    assert_eq!(stl.len(), 84 + 50 * 12);
}

#[test]
fn export_bodies_writes_3mf_by_extension() {
    let (bx, cyl) = fixture();
    let dir = std::env::temp_dir().join(format!("cad-io-3mf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pair.3MF");
    export_bodies(
        &path,
        &[("Box".to_string(), &bx), ("Cylinder".to_string(), &cyl)],
        &fine(),
    )
    .unwrap();
    let back = import_file(&path, Tolerance::default()).unwrap();
    assert_eq!(back.meshes.len(), 2);
    assert!((back.meshes[0].mesh.volume() - 1000.0).abs() < 1e-3);
    // Nothing to write is refused, not written as an empty package.
    assert!(encode_meshes(&[], "none", MeshFormat::ThreeMf, MeshUnit::Millimeter).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
