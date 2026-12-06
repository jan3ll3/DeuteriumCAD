//! Mesh to CAD on the generated corpus (`cad_mesh::shapes`): every method
//! gives a valid body whose volume matches the mesh, and the timing test
//! for a 100 000-triangle scan-like blob.

use crate::hybrid::{HybridOptions, hybrid_body};
use crate::mesh::{PrismaticOptions, faceted_body, prismatic_body};
use crate::organic::{OrganicOptions, organic_body};
use cad_brep::Body;
use cad_brep::tess::tessellate_with_cache;
use cad_brep::validate::validate;
use cad_geom::TessTol;
use cad_math::Tolerance;
use cad_mesh::shapes;
use std::f64::consts::PI;

fn volume(b: &Body) -> f64 {
    let issues = validate(b);
    assert!(issues.is_empty(), "{:?}", &issues[..issues.len().min(4)]);
    let (mesh, _) = tessellate_with_cache(b, &TessTol::fine());
    cad_brep::mass_props(&mesh).volume
}

#[test]
fn every_method_converts_a_sphere_mesh() {
    let t = Tolerance::default();
    let mesh = shapes::sphere(10.0, 8);
    let mesh_volume = mesh.props().volume;
    let exact = 4.0 / 3.0 * PI * 1000.0;
    let f = faceted_body(&mesh, 1, t).unwrap();
    assert_eq!(f.faces.len(), mesh.triangle_count());
    assert!((volume(&f) - mesh_volume).abs() < 1e-6 * mesh_volume);
    let (p, _) = prismatic_body(&mesh, 2, t, &PrismaticOptions::default(), None).unwrap();
    assert!((volume(&p) - mesh_volume).abs() < 1e-6 * mesh_volume);
    // One smooth group: Hybrid finds the sphere (the closed surface has no
    // boundary to trim it by, so it stays faceted for now).
    let (h, _) = hybrid_body(&mesh, None, 3, t, &HybridOptions::default()).unwrap();
    assert!((volume(&h) - mesh_volume).abs() < 1e-3 * mesh_volume);
    for (controls, aligned) in [(4, false), (6, false), (6, true)] {
        let (b, report) = organic_body(
            &mesh,
            4,
            t,
            &OrganicOptions {
                patches: 96,
                controls,
                tolerance: None,
                aligned,
            },
        )
        .unwrap();
        let v = volume(&b);
        // The smooth surface is closer to the true sphere than the facets.
        assert!(
            (v - exact).abs() < 1e-2 * exact,
            "{controls} {aligned}: {v}"
        );
        assert!(report.deviation.max < 0.2, "{:?}", report.deviation);
        assert_eq!(report.distances.len(), mesh.vertex_count());
        assert_eq!(report.patches, b.faces.len());
    }
}

#[test]
fn hybrid_finds_the_cylinder_of_a_rounded_cylinder() {
    let t = Tolerance::default();
    let mesh = shapes::filleted_cylinder(10.0, 30.0, 2.0, 64);
    let mesh_volume = mesh.props().volume;
    let exact = shapes::filleted_cylinder_volume(10.0, 30.0, 2.0);
    assert!((mesh_volume - exact).abs() < 5e-3 * exact);
    // Fast groups at 8 degrees separate the caps, the rounds (8 steps of
    // 11.25 degrees each) and the side, whose 64 facets turn 5.6 degrees from
    // each other and stay one group.
    let groups = cad_mesh::fast_groups(
        &mesh,
        &cad_mesh::FastOptions {
            angle: 8f64.to_radians(),
            min_area: 0.0,
        },
    );
    let (h, report) = hybrid_body(&mesh, Some(&groups), 1, t, &HybridOptions::default()).unwrap();
    assert!(report.cylinders >= 1 && report.planes >= 2, "{report:?}");
    assert!((volume(&h) - mesh_volume).abs() < 5e-3 * mesh_volume);
    // A smooth fit of the whole shape is closer to the exact volume.
    let (b, _) = organic_body(
        &mesh,
        2,
        t,
        &OrganicOptions {
            patches: 400,
            controls: 6,
            tolerance: None,
            aligned: true,
        },
    )
    .unwrap();
    assert!((volume(&b) - exact).abs() < 1e-2 * exact);
}

#[test]
fn auto_surface_fits_a_noisy_blob() {
    let mesh = shapes::blob(20.0, 24, 0.02);
    let (b, report) = organic_body(
        &mesh,
        1,
        Tolerance::default(),
        &OrganicOptions {
            patches: 300,
            controls: 6,
            tolerance: Some(0.1),
            aligned: true,
        },
    )
    .unwrap();
    let v = volume(&b);
    let mesh_volume = mesh.props().volume;
    assert!(
        (v - mesh_volume).abs() < 1e-2 * mesh_volume,
        "{v} vs {mesh_volume}"
    );
    assert!(report.deviation.mean < 0.1, "{:?}", report.deviation);
    let stages: Vec<&str> = report.timings.iter().map(|t| t.0).collect();
    assert_eq!(stages, ["layout", "fit", "patches", "body"]);
}

/// Timing of Auto Surface on a 100 000-triangle scan-like blob, stage by
/// stage (`cargo test --release -p cad-model auto_surface_timing --
/// --ignored --nocapture`).
#[test]
#[ignore = "timing; run with --release"]
fn auto_surface_timing() {
    let n: u32 = std::env::var("DEUTERIUMCAD_BLOB_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(92);
    let mesh = shapes::blob(30.0, n, 0.03);
    eprintln!("blob: {} triangles", mesh.triangle_count());
    let patches = 4000usize;
    let t = std::time::Instant::now();
    let (b, report) = organic_body(
        &mesh,
        1,
        Tolerance::default(),
        &OrganicOptions {
            patches,
            controls: 6,
            tolerance: Some(0.1),
            aligned: true,
        },
    )
    .unwrap();
    let total = t.elapsed();
    let t = std::time::Instant::now();
    let issues = validate(&b).len();
    let check = t.elapsed();
    eprintln!(
        "auto_surface {patches}: {total:.2?} {:?}; {} patches, deviation {:?}",
        report.timings, report.patches, report.deviation
    );
    eprintln!("validate {check:.2?} ({issues} issues)");
}
