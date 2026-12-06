//! General fillets and chamfers (the direct construction): any edge class
//! between any surface pair, chains, diagnostics; volumes against analytic
//! values or numerical integrals of the rolling-ball wedge
//! (`docs/behaviour/solid-modify-construct.md`, FIL-xx / CHM-xx).

use crate::{
    Blend, BlendOptions, BoolOp, ExtrudeParams, Method, Reason, blend_check, blend_edges_with,
    blend_with_path, boolean, extrude,
};
use cad_brep::primitives::{box_body, cylinder_body};
use cad_brep::validate::validate;
use cad_brep::{Body, EdgeId, mass_props, tessellate};
use cad_geom::{Curve3, Surface, TessTol};
use cad_math::{Frame, Point3, Tolerance, Vec2, Vec3};
use std::f64::consts::PI;

fn fine() -> TessTol {
    TessTol {
        chord: 2e-4,
        angle: 1f64.to_radians(),
        max_len: 0.0,
    }
}

fn volume(b: &Body) -> f64 {
    let issues = validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    mass_props(&tessellate(b, &fine())).volume
}

fn direct() -> BlendOptions {
    BlendOptions {
        method: Method::Direct,
        ..Default::default()
    }
}

#[test]
fn conic_shared_corners_and_folds_are_constructed_as_solids() {
    let b = plate();
    let top = edges_where(&b, |_, p| (p.z - 10.0).abs() < b.tol.linear);
    let out = blend_edges_with(&b, &top, Blend::FilletTwoLengths(2.0, 1.0), &direct(), 9).unwrap();
    assert_pcurves(&out);
    let first = b.coedge_face(b.edges[top[0]].coedges[0]);
    let top_first = b.face_normal_at(first, Vec2::ZERO).z.abs() > 0.9;
    let (a, c) = if top_first { (2.0, 1.0) } else { (1.0, 2.0) };
    let removed = 260.0 * a * c * (1.0 - PI / 4.0) - 4.0 * a * a * c * (5.0 / 3.0 - PI / 2.0);
    assert_close(
        volume(&out),
        40000.0 - removed,
        1e-5,
        "two-way mitre volume",
    );
    let (b, edge) = blob();
    let first = b.coedge_face(b.edges[edge].coedges[0]);
    let radial_first = matches!(b.faces[first].surface, Surface::Plane(_));
    let blend = if radial_first {
        Blend::FilletTwoLengths(5.0, 3.0)
    } else {
        Blend::FilletTwoLengths(3.0, 5.0)
    };
    let out = blend_edges_with(&b, &[edge], blend, &direct(), 9).unwrap();
    assert_pcurves(&out);
    let removed = removed_by_rolling_ball(&blob_outline(&b, edge), 5.0, 0.05) * 3.0 / 5.0;
    assert_close(
        volume(&b) - volume(&out),
        removed,
        5e-3,
        "asymmetric folded volume",
    );
    for k in 0..2u64 {
        let name = cad_brep::TopoName::derived(
            9,
            "crease",
            &[b.edges[edge].name, cad_brep::TopoName::new(0, k)],
        );
        assert!(out.edge_by_name(name).is_some());
    }
}

#[test]
fn asymmetric_three_way_corners_have_closed_rational_patches() {
    let b = plate();
    let corner = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Line(_))
            && [p.x, p.y, p.z]
                .iter()
                .filter(|x| x.abs() < b.tol.linear)
                .count()
                == 2
    });
    for edges in [corner, b.edges.ids()] {
        for flip in [false, true] {
            let out = blend_edges_with(
                &b,
                &edges,
                Blend::FilletTwoLengths(2.0, 1.0),
                &BlendOptions { flip, ..direct() },
                9,
            )
            .unwrap();
            assert_pcurves(&out);
            assert!(out.shells.iter().all(|(_, s)| s.closed));
            assert!(volume(&out) < volume(&b));
            assert_blend_faces_outward(&out, 9);
            let mut angle: f64 = 0.0;
            for (e, ed) in out
                .edges
                .iter()
                .filter(|(_, ed)| !ed.degenerate && ed.coedges.len() == 2)
            {
                let f0 = out.coedge_face(ed.coedges[0]);
                let f1 = out.coedge_face(ed.coedges[1]);
                if out.faces[f0].name.feature != 9 || out.faces[f1].name.feature != 9 {
                    continue;
                }
                for k in 1..10 {
                    let t = ed.interval.lerp(k as f64 / 10.0);
                    if let (Some(a), Some(b)) =
                        (out.edge_normal(e, f0, t), out.edge_normal(e, f1, t))
                    {
                        angle = angle.max(a.dot(b).clamp(-1.0, 1.0).acos());
                    }
                }
            }
            assert!(
                angle < 1e-4,
                "corner seam angle {} degrees",
                angle.to_degrees()
            );
            assert_close(
                volume(&out),
                integrated_box_blend_volume(&out),
                1e-4,
                "rational corner surface integral",
            );
        }
    }
}

#[test]
fn asymmetric_corners_handle_concave_and_oblique_face_pairs() {
    let b = plate();
    let pocket = boolean(
        &b,
        &box_body(
            Point3::new(20.0, 10.0, 4.0),
            Point3::new(60.0, 40.0, 11.0),
            2,
            Tolerance::default(),
        )
        .unwrap(),
        BoolOp::Subtract,
        3,
    )
    .unwrap();
    let vertex = Point3::new(20.0, 10.0, 4.0);
    let edges: Vec<_> = pocket
        .edges
        .iter()
        .filter(|(_, e)| {
            pocket.vertices[e.start].point.distance(vertex) < pocket.tol.linear
                || pocket.vertices[e.end].point.distance(vertex) < pocket.tol.linear
        })
        .map(|(e, _)| e)
        .collect();
    let out = blend_edges_with(
        &pocket,
        &edges,
        Blend::FilletTwoLengths(1.0, 2.0),
        &direct(),
        9,
    )
    .unwrap();
    assert_pcurves(&out);
    assert!(volume(&out) > volume(&pocket));
    assert_close(
        volume(&out),
        integrated_box_blend_volume(&out),
        1e-4,
        "concave transition volume",
    );
    let mut sketch = cad_sketch::Sketch::new();
    sketch.add_polyline(
        &[Vec2::ZERO, Vec2::new(30.0, 0.0), Vec2::new(12.0, 24.0)],
        true,
    );
    let tol = Tolerance::default();
    let profile = cad_sketch::extract_profiles(&sketch, &tol);
    let b = extrude(
        &profile[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(10.0),
        1,
        tol,
    )
    .unwrap();
    let vertex = Point3::ZERO;
    let edges: Vec<_> = b
        .edges
        .iter()
        .filter(|(_, e)| {
            b.vertices[e.start].point.distance(vertex) < tol.linear
                || b.vertices[e.end].point.distance(vertex) < tol.linear
        })
        .map(|(e, _)| e)
        .collect();
    let out =
        blend_edges_with(&b, &edges, Blend::FilletTwoLengths(2.0, 1.0), &direct(), 9).unwrap();
    assert_pcurves(&out);
    assert_blend_faces_outward(&out, 9);
    assert!(volume(&out) < volume(&b));
    assert_close(
        volume(&out),
        integrated_box_blend_volume(&out),
        1e-4,
        "oblique transition volume",
    );
}

#[test]
fn asymmetric_corner_names_and_geometry_are_stable_across_threads_and_transforms() {
    let b = plate();
    let edges = b.edges.ids();
    let names = |b: &Body| {
        (
            b.faces.iter().map(|(_, f)| f.name).collect::<Vec<_>>(),
            b.edges.iter().map(|(_, e)| e.name).collect::<Vec<_>>(),
            b.vertices.iter().map(|(_, v)| v.name).collect::<Vec<_>>(),
        )
    };
    let mut results = Vec::new();
    for threads in [1, 3] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        results.push(pool.install(|| {
            blend_edges_with(&b, &edges, Blend::FilletTwoLengths(2.0, 1.0), &direct(), 9).unwrap()
        }));
    }
    assert_eq!(names(&results[0]), names(&results[1]));
    let geometry = |b: &Body| {
        b.faces
            .iter()
            .map(|(_, f)| f.surface.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(geometry(&results[0]), geometry(&results[1]));
    let changed =
        blend_edges_with(&b, &edges, Blend::FilletTwoLengths(1.5, 0.8), &direct(), 9).unwrap();
    assert_eq!(names(&results[0]), names(&changed));
    let mut moved = b.clone();
    moved.transform(&cad_math::Transform::rotation(
        Vec3::new(1.0, 1.0, 2.0),
        0.7,
    ));
    moved.transform(&cad_math::Transform::translation(Vec3::new(
        2000.0, -5000.0, 700.0,
    )));
    let out = blend_edges_with(
        &moved,
        &edges,
        Blend::FilletTwoLengths(2.0, 1.0),
        &direct(),
        9,
    )
    .unwrap();
    assert_pcurves(&out);
    assert_eq!(names(&out), names(&results[0]));
    assert_close(
        volume(&out),
        volume(&results[0]),
        1e-5,
        "transformed corner volume",
    );
}

/// Independent divergence integral: exact planar loop areas, and direct
/// surface quadrature over the actual UV boundaries of these box blends.
fn integrated_box_blend_volume(body: &Body) -> f64 {
    let mut total = 0.0;
    for (_, face) in body.faces.iter() {
        if let Surface::Plane(plane) = &face.surface {
            let mut area = 0.0;
            for lp in &face.loops {
                for co in &body.loops[*lp].coedges {
                    let co = &body.coedges[*co];
                    let iv = body.edges[co.edge].interval;
                    for k in 0..512 {
                        let t = iv.lerp((k as f64 + 0.5) / 512.0);
                        area += co.pcurve.eval(t).perp_dot(co.pcurve.deriv(t)) * iv.length()
                            / 1024.0
                            * if co.forward { 1.0 } else { -1.0 };
                    }
                }
            }
            total += plane.frame.origin.dot(plane.frame.z) * area / 3.0;
        } else {
            assert!(matches!(face.surface, Surface::BSpline(_)));
            let lp = &body.loops[face.loops[0]];
            let boundaries: Vec<_> = lp
                .coedges
                .iter()
                .filter_map(|co| {
                    let co = &body.coedges[*co];
                    let iv = body.edges[co.edge].interval;
                    let (a, b) = (co.pcurve.eval(iv.t0).y, co.pcurve.eval(iv.t1).y);
                    if (b - a).abs() > 0.5 {
                        Some((&co.pcurve, iv, a, b))
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(boundaries.len(), 2);
            for j in 0..128 {
                let v = (j as f64 + 0.5) / 128.0;
                let us: Vec<_> = boundaries
                    .iter()
                    .map(|(pc, iv, a, b)| {
                        let (mut lo, mut hi) = (iv.t0, iv.t1);
                        for _ in 0..40 {
                            let mid = (lo + hi) * 0.5;
                            if (pc.eval(mid).y < v) == (*b > *a) {
                                lo = mid;
                            } else {
                                hi = mid;
                            }
                        }
                        pc.eval((lo + hi) * 0.5).x
                    })
                    .collect();
                let (lo, hi) = (us[0].min(us[1]), us[0].max(us[1]));
                for i in 0..128 {
                    let u = lo + (hi - lo) * (i as f64 + 0.5) / 128.0;
                    let d = face.surface.derivs(u, v);
                    total += d.p.dot(d.du.cross(d.dv)) * (hi - lo) / (3.0 * 128.0 * 128.0)
                        * if face.same_sense { 1.0 } else { -1.0 };
                }
            }
        }
    }
    total
}

#[test]
fn deformed_fillets_build_shared_corner_patches_and_fold_creases() {
    let box_body = plate();
    let all = box_body.edges.ids();
    let result = crate::blend_adaptive(
        &box_body,
        &all,
        Blend::Fillet(30.0),
        &BlendOptions {
            auto_limit: true,
            deform_beyond_limit: true,
            ..direct()
        },
        9,
    )
    .unwrap();
    assert!(result.deformed);
    assert_pcurves(&result.body);
    assert_blend_faces_outward(&result.body, 9);
    assert_close(
        volume(&result.body),
        integrated_box_blend_volume(&result.body),
        1e-4,
        "deformed box volume",
    );
    let (b, edge) = blob();
    let result = crate::blend_adaptive(
        &b,
        &[edge],
        Blend::Fillet(12.0),
        &BlendOptions {
            auto_limit: true,
            deform_beyond_limit: true,
            ..direct()
        },
        9,
    )
    .unwrap();
    assert!(result.deformed, "{result:?}");
    assert_pcurves(&result.body);
    assert_blend_faces_outward(&result.body, 9);
    let r = result.applied_size;
    let w = std::f64::consts::FRAC_1_SQRT_2 * result.weight_scale;
    let depth = |distance: f64| {
        let mut a = 0.0;
        let mut b = 1.0;
        for _ in 0..40 {
            let t = (a + b) * 0.5;
            let den = (1.0 - t) * (1.0 - t) + 2.0 * w * t * (1.0 - t) + t * t;
            let x = r * (1.0 - t) * (1.0 - t) / den;
            if x > distance {
                a = t;
            } else {
                b = t;
            }
        }
        let t = (a + b) * 0.5;
        r * t * t / ((1.0 - t) * (1.0 - t) + 2.0 * w * t * (1.0 - t) + t * t)
    };
    let removed = removed_by_profile(&blob_outline(&b, edge), r, 0.05, &depth);
    assert_close(
        volume(&b) - volume(&result.body),
        removed,
        5e-3,
        "deformed folded volume",
    );
}

#[test]
fn two_length_fillet_has_elliptic_volume_tangent_contacts_and_stable_names() {
    let b = plate();
    let edges = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && p.truncate().length() < b.tol.linear
    });
    for (a, c) in [(4.0, 2.0), (2.0, 4.0), (4.0, 4.0)] {
        for flip in [false, true] {
            let opts = BlendOptions { flip, ..direct() };
            let out =
                blend_edges_with(&b, &edges, Blend::FilletTwoLengths(a, c), &opts, 9).unwrap();
            assert_close(
                volume(&out),
                40000.0 - (1.0 - PI / 4.0) * a * c * 10.0,
                1e-5,
                "two-length volume",
            );
            assert_pcurves(&out);
            assert!(out.shells.iter().all(|(_, s)| s.closed));
            for name in face_names(&b) {
                assert!(out.face_by_name(name).is_some());
            }
            let (_, f) = out
                .faces
                .iter()
                .find(|(_, f)| matches!(f.surface, Surface::BSpline(_)))
                .unwrap();
            let Surface::BSpline(s) = &f.surface else {
                unreachable!()
            };
            let (u, v) = s.domain();
            for t in [u.lerp(0.25), u.mid(), u.lerp(0.75)] {
                for endpoint in [v.t0, v.t1] {
                    let d = f.surface.derivs(t, endpoint);
                    let normal = d.normal();
                    assert!(
                        normal.x.abs() > 1.0 - b.tol.angular
                            || normal.y.abs() > 1.0 - b.tol.angular,
                        "{normal:?}"
                    );
                }
            }
        }
    }
    for second in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            blend_edges_with(
                &b,
                &edges,
                Blend::FilletTwoLengths(2.0, second),
                &direct(),
                9
            )
            .is_err()
        );
    }
}

#[test]
fn two_length_fillet_auto_limit_preserves_the_length_ratio() {
    let b = plate();
    let edges = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && p.truncate().length() < b.tol.linear
    });
    let result = crate::blend_adaptive(
        &b,
        &edges,
        Blend::FilletTwoLengths(200.0, 100.0),
        &BlendOptions {
            auto_limit: true,
            ..direct()
        },
        9,
    )
    .unwrap();
    assert!(result.limit.is_some());
    let a = result.applied_size;
    assert_close(
        volume(&result.body),
        40000.0 - (1.0 - PI / 4.0) * a * (a * 0.5) * 10.0,
        1e-4,
        "capped two-length volume",
    );
    assert_pcurves(&result.body);
}

#[test]
fn two_length_fillet_rounds_a_closed_cylinder_rim() {
    let b = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        20.0,
        30.0,
        1,
        Tolerance::default(),
    )
    .unwrap();
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.z - 30.0).abs() < b.tol.linear
    });
    let first_face = b.coedge_face(b.edges[top[0]].coedges[0]);
    for flip in [false, true] {
        let radial_first = matches!(b.faces[first_face].surface, Surface::Plane(_)) != flip;
        let (radial, axial) = if radial_first { (4.0, 2.0) } else { (2.0, 4.0) };
        let out = blend_edges_with(
            &b,
            &top,
            Blend::FilletTwoLengths(4.0, 2.0),
            &BlendOptions { flip, ..direct() },
            9,
        )
        .unwrap();
        let removed = 2.0
            * PI
            * (20.0 * radial * axial * (1.0 - PI / 4.0)
                - radial * radial * axial * (5.0 / 6.0 - PI / 4.0));
        assert_close(volume(&out), 12000.0 * PI - removed, 1e-4, "elliptic rim");
        assert_pcurves(&out);
    }
}

#[test]
fn two_length_fillet_adds_material_at_a_concave_edge() {
    let b = plate();
    let pocket = boolean(
        &b,
        &box_body(
            Point3::new(20.0, 10.0, 4.0),
            Point3::new(60.0, 40.0, 11.0),
            2,
            Tolerance::default(),
        )
        .unwrap(),
        BoolOp::Subtract,
        3,
    )
    .unwrap();
    let floor = edges_where(&pocket, |e, p| {
        matches!(e.curve, Curve3::Line(_))
            && (p.z - 4.0).abs() < pocket.tol.linear
            && (p.x - 20.0).abs() < pocket.tol.linear
    });
    let out = blend_edges_with(
        &pocket,
        &floor,
        Blend::FilletTwoLengths(3.0, 2.0),
        &direct(),
        9,
    )
    .unwrap();
    assert_close(
        volume(&out),
        volume(&pocket) + (1.0 - PI / 4.0) * 3.0 * 2.0 * 30.0,
        1e-4,
        "concave asymmetric round",
    );
    assert_pcurves(&out);
}

#[test]
fn two_length_fillet_follows_a_rounded_hex_hole_chain() {
    let b = disk_with_rounded_hex_hole();
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Line(_))
            && (p.z - 12.0).abs() < b.tol.linear
            && p.truncate().length() < 20.0
    });
    let first_face = b.coedge_face(b.edges[top[0]].coedges[0]);
    let radial_first = matches!(b.faces[first_face].surface, Surface::Plane(_));
    let (radial, axial) = if radial_first { (3.0, 1.0) } else { (1.0, 3.0) };
    let out = blend_edges_with(
        &b,
        &top[..1],
        Blend::FilletTwoLengths(3.0, 1.0),
        &BlendOptions {
            tangent_chain: true,
            ..direct()
        },
        9,
    )
    .unwrap();
    let perimeter = 90.0 - 24.0 * (PI / 6.0).tan() + 4.0 * PI;
    let removed = perimeter * radial * axial * (1.0 - PI / 4.0)
        + PI * radial * radial * axial * (5.0 / 3.0 - PI / 2.0);
    assert_close(
        volume(&out),
        volume(&b) - removed,
        1e-4,
        "asymmetric hole rim chain",
    );
    assert_pcurves(&out);
    assert!(out.shells.iter().all(|(_, s)| s.closed));
}

#[test]
fn automatic_limits_keep_a_solid_and_report_the_applied_radius() {
    let b = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        30.0,
        1,
        Tolerance::default(),
    )
    .unwrap();
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.z - 30.0).abs() < b.tol.linear
    });
    let opts = BlendOptions {
        auto_limit: true,
        ..Default::default()
    };
    let result = crate::blend_adaptive(&b, &top, Blend::Fillet(15.0), &opts, 2).unwrap();
    let r = result.applied_size;
    assert!(r > 9.9 && r <= 10.0);
    assert_eq!(result.requested_size, 15.0);
    assert!(result.limit.is_some() && !result.deformed);
    assert!(result.body.shells.iter().all(|(_, s)| s.closed));
    let removed = 2.0 * PI * (10.0 * r * r * (1.0 - PI / 4.0) - r.powi(3) * (5.0 / 6.0 - PI / 4.0));
    assert_close(
        volume(&result.body),
        3000.0 * PI - removed,
        1e-3,
        "capped cylinder round",
    );
    assert_pcurves(&result.body);
    assert!(
        crate::blend_adaptive(&b, &top, Blend::Fillet(15.0), &BlendOptions::default(), 2).is_err()
    );
    assert!(crate::blend_adaptive(&b, &top, Blend::Fillet(0.0), &opts, 2).is_err());
}

#[test]
fn dragging_beyond_the_limit_changes_a_tangent_conic_instead_of_its_contacts() {
    let b = plate();
    let edge = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && p.truncate().length() < b.tol.linear
    });
    let opts = BlendOptions {
        auto_limit: true,
        deform_beyond_limit: true,
        ..direct()
    };
    let mut previous = volume(&b);
    for requested in [100.0, 200.0] {
        let result = crate::blend_adaptive(&b, &edge, Blend::Fillet(requested), &opts, 2).unwrap();
        assert!(
            result.deformed,
            "applied {} scale {}",
            result.applied_size, result.weight_scale
        );
        assert!(result.applied_size > 49.0 && result.applied_size <= 50.0);
        let r = result.applied_size;
        let w = (PI / 4.0).cos() * result.weight_scale;
        let n = 10000;
        let area: f64 = (0..n)
            .map(|i| {
                let t = (i as f64 + 0.5) / n as f64;
                let d = (1.0 - t).powi(2) + 2.0 * w * t * (1.0 - t) + t * t;
                let dd = 2.0 * (1.0 - w) * (2.0 * t - 1.0);
                let x = r * (1.0 - t).powi(2) / d;
                let dy = (2.0 * r * t * d - r * t * t * dd) / (d * d);
                x * dy / n as f64
            })
            .sum();
        let v = volume(&result.body);
        assert_close(v, 40000.0 - area * 10.0, 5e-3, "tangent conic volume");
        assert!(v < previous);
        previous = v;
        assert!(result.body.shells.iter().all(|(_, s)| s.closed));
        assert_pcurves(&result.body);
        assert!(
            result
                .body
                .faces
                .iter()
                .any(|(_, f)| matches!(f.surface, Surface::BSpline(_)))
        );
    }
}

fn plate() -> Body {
    box_body(
        Point3::ZERO,
        Point3::new(80.0, 50.0, 10.0),
        1,
        Tolerance::default(),
    )
    .unwrap()
}

/// Edges whose midpoint satisfies `pred`.
fn edges_where(b: &Body, pred: impl Fn(&cad_brep::Edge, Point3) -> bool) -> Vec<EdgeId> {
    b.edges
        .iter()
        .filter(|(_, e)| pred(e, e.curve.eval(e.interval.mid())))
        .map(|(id, _)| id)
        .collect()
}

fn assert_close(got: f64, want: f64, rel: f64, what: &str) {
    assert!(
        (got - want).abs() <= rel * want.abs(),
        "{what}: {got} vs {want} (rel {:.2e})",
        (got - want).abs() / want.abs()
    );
}

/// Names of a body's faces.
fn face_names(b: &Body) -> Vec<cad_brep::TopoName> {
    b.faces.iter().map(|(_, f)| f.name).collect()
}

// ----- FIL-01/02/03/04: a straight edge between planes, directly -------

#[test]
fn direct_fillet_of_a_box_edge_is_an_exact_cylinder() {
    let b = plate();
    let corner = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && p.truncate().length() < 1e-9
    });
    assert_eq!(corner.len(), 1);
    let names = face_names(&b);
    let r = 4.0;
    let (out, by_direct) = blend_with_path(&b, &corner, Blend::Fillet(r), &direct(), 9).unwrap();
    assert!(by_direct);
    let want = 40000.0 - (1.0 - PI / 4.0) * r * r * 10.0;
    assert_close(volume(&out), want, 1e-4, "volume");
    // The faces trimmed keep their names; one new cylinder face.
    for n in &names {
        assert!(out.face_by_name(*n).is_some(), "{n} is gone");
    }
    assert_eq!(out.faces.len(), 7);
    let blend = out
        .faces
        .iter()
        .find(|(_, f)| !names.contains(&f.name))
        .unwrap()
        .1;
    assert!(matches!(blend.surface, Surface::Cylinder(c) if (c.radius - r).abs() < 1e-9));
    // Counts: 7 faces, 8 + 2 + 1 ... the old edge went, four new ones came.
    assert_eq!(out.edges.len(), 12 - 1 + 4);
    assert_eq!(out.vertices.len(), 8 - 2 + 4);
    // Concave: a pocket's floor edge gains material.
    let pocket = boolean(
        &b,
        &box_body(
            Point3::new(20.0, 10.0, 4.0),
            Point3::new(60.0, 40.0, 11.0),
            2,
            Tolerance::default(),
        )
        .unwrap(),
        BoolOp::Subtract,
        3,
    )
    .unwrap();
    let floor_edge = edges_where(&pocket, |e, p| {
        matches!(&e.curve, Curve3::Line(_)) && (p.z - 4.0).abs() < 1e-9 && (p.x - 20.0).abs() < 1e-9
    });
    assert_eq!(floor_edge.len(), 1);
    let v0 = volume(&pocket);
    let out = blend_edges_with(&pocket, &floor_edge, Blend::Fillet(2.0), &direct(), 9).unwrap();
    assert_close(
        volume(&out),
        v0 + (1.0 - PI / 4.0) * 4.0 * 30.0,
        1e-4,
        "concave volume",
    );
}

#[test]
fn direct_chamfers_of_a_box_edge() {
    let b = plate();
    let corner = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && p.truncate().length() < 1e-9
    });
    let out = blend_edges_with(&b, &corner, Blend::Chamfer(3.0, 3.0), &direct(), 9).unwrap();
    assert_close(volume(&out), 40000.0 - 4.5 * 10.0, 1e-6, "equal");
    let out = blend_edges_with(&b, &corner, Blend::Chamfer(3.0, 5.0), &direct(), 9).unwrap();
    assert_close(volume(&out), 40000.0 - 7.5 * 10.0, 1e-6, "two distances");
    // Distance and angle: 45° on a right angle equals the equal chamfer;
    // 30° from the first face: the second distance is 3·tan 30°.
    let out = blend_edges_with(
        &b,
        &corner,
        Blend::ChamferAngle(3.0, 45f64.to_radians()),
        &direct(),
        9,
    )
    .unwrap();
    assert_close(volume(&out), 40000.0 - 4.5 * 10.0, 1e-6, "45°");
    let out = blend_edges_with(
        &b,
        &corner,
        Blend::ChamferAngle(3.0, 30f64.to_radians()),
        &direct(),
        9,
    )
    .unwrap();
    let d2 = 3.0 * 30f64.to_radians().tan();
    assert_close(volume(&out), 40000.0 - 0.5 * 3.0 * d2 * 10.0, 1e-6, "30°");
    // Flip swaps the sides: the volume is the same, the faces differ.
    let a = blend_edges_with(&b, &corner, Blend::Chamfer(3.0, 5.0), &direct(), 9).unwrap();
    let f = blend_edges_with(
        &b,
        &corner,
        Blend::Chamfer(3.0, 5.0),
        &BlendOptions {
            flip: true,
            ..direct()
        },
        9,
    )
    .unwrap();
    assert_close(volume(&f), volume(&a), 1e-9, "flipped volume");
    let plane_of = |b: &Body| {
        b.faces
            .iter()
            .find_map(|(_, fc)| match &fc.surface {
                Surface::Plane(p) if p.frame.z.x.abs() > 0.1 && p.frame.z.y.abs() > 0.1 => {
                    Some(p.frame.z)
                }
                _ => None,
            })
            .unwrap()
    };
    assert!((plane_of(&a).x.abs() - plane_of(&f).y.abs()).abs() < 1e-9);
    assert!((plane_of(&a).x.abs() - plane_of(&a).y.abs()).abs() > 0.1);
}

/// Flip swaps a two-distance chamfer's sides with the default construction
/// too: a single straight edge between planes takes the tool construction,
/// which used to leave the first distance on the first face whatever Flip
/// said (the chamfer manipulators, which sit on the distances, showed it).
#[test]
fn flip_swaps_a_two_distance_chamfer_on_the_tool_construction() {
    let b = plate();
    let corner = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && p.truncate().length() < 1e-9
    });
    // The first face: that of the edge's first coedge; the cut leaves it
    // `d` from the corner (at the origin), square to its normal and to Z.
    let first = b.coedge_face(b.edges[corner[0]].coedges[0]);
    let n = b.face_normal_at(first, Vec2::ZERO);
    let along = Vec3::Z.cross(n).normalize();
    let along = if along.dot(Vec3::new(1.0, 1.0, 0.0)) > 0.0 {
        along
    } else {
        -along
    };
    for (flip, d) in [(false, 3.0), (true, 5.0)] {
        let opts = BlendOptions {
            flip,
            ..Default::default()
        };
        let (out, direct) =
            blend_with_path(&b, &corner, Blend::Chamfer(3.0, 5.0), &opts, 9).unwrap();
        assert!(
            !direct,
            "a single straight edge takes the tool construction"
        );
        assert_close(volume(&out), 40000.0 - 7.5 * 10.0, 1e-6, "two distances");
        let cut = out
            .faces
            .iter()
            .find_map(|(_, fc)| match &fc.surface {
                Surface::Plane(p) if p.frame.z.x.abs() > 0.1 && p.frame.z.y.abs() > 0.1 => {
                    Some(fc.surface.clone())
                }
                _ => None,
            })
            .expect("the chamfer face");
        let at = along * d + Vec3::Z * 5.0;
        assert!(cut.distance(at) < 1e-9, "flip {flip}: {at:?}");
    }
}

// ----- FIL-06: closed chains (a cylinder's cap edge) → torus -----------

#[test]
fn direct_fillet_of_a_cylinder_cap_edge_is_a_torus() {
    let c = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        20.0,
        1,
        Tolerance::default(),
    )
    .unwrap();
    let top = edges_where(&c, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.z - 20.0).abs() < 1e-9
    });
    assert_eq!(top.len(), 1);
    let r = 3.0;
    let out = blend_edges_with(&c, &top, Blend::Fillet(r), &direct(), 9).unwrap();
    // Pappus: the corner section r²(1 − π/4) with its centroid at
    // R − r + r(1 − 4/(3π))... measured: centroid of the square minus
    // quarter disc.
    let section = r * r * (1.0 - PI / 4.0);
    let cx = (r * r * r / 2.0 - (PI * r * r / 4.0) * (4.0 * r / (3.0 * PI))) / section;
    let ring = 2.0 * PI * (10.0 - r + cx) * section;
    assert_close(volume(&out), PI * 100.0 * 20.0 - ring, 1e-4, "ring");
    // The wedge integrator of the tests agrees with Pappus here.
    let spine = |th: f64| Point3::new((10.0 - r) * th.cos(), (10.0 - r) * th.sin(), 20.0 - r);
    let contacts = |th: f64| {
        let c = spine(th);
        (
            Point3::new(c.x, c.y, 20.0),
            Point3::new(10.0 * th.cos(), 10.0 * th.sin(), c.z),
        )
    };
    let cap_exit =
        |_: f64, c: Point3, w: Vec3| ray_plane(c, w, Point3::new(0.0, 0.0, 20.0), Vec3::Z);
    let side = |_: f64, c: Point3, w: Vec3| ray_cylinder_z(c, w, 10.0);
    let integral = wedge_volume(
        &spine,
        &contacts,
        &[&cap_exit, &side],
        r,
        0.0,
        2.0 * PI,
        200,
        16,
    );
    assert_close(integral, ring, 1e-3, "integrator vs Pappus");
    assert!(
        out.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::Torus(t) if (t.minor - r).abs() < 1e-9))
    );
    assert_eq!(out.faces.len(), 4);
    // A chamfer: a cone.
    let out = blend_edges_with(&c, &top, Blend::Chamfer(2.0, 2.0), &direct(), 9).unwrap();
    let tri = 2.0;
    let ring = 2.0 * PI * (10.0 - 2.0 / 3.0) * tri;
    assert_close(volume(&out), PI * 100.0 * 20.0 - ring, 1e-4, "cone ring");
    assert!(
        out.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::Cone(_)))
    );
}

// ----- FIL-07: diagnostics -------------------------------------------

#[test]
fn diagnostics_report_the_largest_radius_that_fits() {
    let b = plate();
    let corner = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && p.truncate().length() < 1e-9
    });
    let reports = blend_check(&b, &corner, Blend::Fillet(4.0), &direct());
    assert_eq!(reports.len(), 1);
    let r = &reports[0];
    assert!(r.fits, "{}", r.message);
    // The plate is 50 wide: the round leaves the side faces at 50 (the
    // contact line reaches the far edge of the 50-wide face).
    let max = r.max.expect("a limit");
    assert!((45.0..=50.0).contains(&max), "max {max}: {}", r.message);
    assert_eq!(r.reason, Some(Reason::LeavesFace));
    let reports = blend_check(&b, &corner, Blend::Fillet(60.0), &direct());
    assert!(!reports[0].fits);
    assert!(
        reports[0].message.contains("does not fit"),
        "{}",
        reports[0].message
    );
    let err = blend_edges_with(&b, &corner, Blend::Fillet(60.0), &direct(), 9).unwrap_err();
    assert!(err.to_string().contains("largest radius"), "{err}");
}

// ----- the numerical reference: the rolling-ball wedge ----------------

/// A ray's exit through one face: the distance along `w` from `c` at
/// the station `theta`, when the ray leaves the solid through that face.
type Exit<'a> = &'a dyn Fn(f64, Point3, Vec3) -> Option<f64>;

/// Where the ray from `c` along `w` leaves the solid: the nearest exit,
/// and which face.
fn exit_distance(theta: f64, c: Point3, w: Vec3, exits: &[Exit]) -> (f64, usize) {
    let mut best = (f64::INFINITY, usize::MAX);
    for (i, e) in exits.iter().enumerate() {
        if let Some(d) = e(theta, c, w)
            && d > 0.0
            && d < best.0
        {
            best = (d, i);
        }
    }
    best
}

/// The ray leaves a plane's half-space (`normal` outward).
fn ray_plane(c: Point3, w: Vec3, origin: Point3, normal: Vec3) -> Option<f64> {
    let den = w.dot(normal);
    (den > 1e-12).then(|| (origin - c).dot(normal) / den)
}

/// The ray leaves a sphere.
fn ray_sphere(c: Point3, w: Vec3, centre: Point3, radius: f64) -> Option<f64> {
    let d = c - centre;
    let b = d.dot(w);
    let disc = b * b - (d.length_squared() - radius * radius);
    (disc >= 0.0).then(|| -b + disc.sqrt())
}

/// The ray leaves a cylinder about the z axis through the origin.
fn ray_cylinder_z(c: Point3, w: Vec3, radius: f64) -> Option<f64> {
    let (cx, cy, wx, wy) = (c.x, c.y, w.x, w.y);
    let a = wx * wx + wy * wy;
    let b = cx * wx + cy * wy;
    let k = cx * cx + cy * cy - radius * radius;
    if a < 1e-15 {
        return None;
    }
    let disc = b * b - a * k;
    (disc >= 0.0).then(|| (-b + disc.sqrt()) / a)
}

/// The volume of the wedge a rolling ball of radius `r` removes (or
/// adds): the spine `c(θ)` over `[a, b]`, the contacts of the ball on the
/// two faces, the faces the rays leave through, integrated in the ball's
/// normal sections (`J = ρ (c'·n + ρ w'·n)`, exact in `ρ`) by Simpson's
/// rule in `θ` and in the section angle, the latter split where the
/// exit changes face.
fn wedge_volume(
    spine: &dyn Fn(f64) -> Point3,
    contacts: &dyn Fn(f64) -> (Point3, Point3),
    exits: &[Exit],
    r: f64,
    a: f64,
    b: f64,
    n_theta: usize,
    n_psi: usize,
) -> f64 {
    let frame = |th: f64| -> (Point3, Vec3, Vec3, f64) {
        let c = spine(th);
        let (cl, cr) = contacts(th);
        let x = (cl - c).normalize();
        let yv = cr - c;
        let y = (yv - x * yv.dot(x)).normalize();
        let phi = (cl - c)
            .normalize()
            .dot((cr - c).normalize())
            .clamp(-1.0, 1.0)
            .acos();
        (c, x, y, phi)
    };
    let h = 1e-5 * (b - a);
    let simpson = |g: &dyn Fn(f64) -> f64, lo: f64, hi: f64, n: usize| -> f64 {
        let n = if n % 2 == 1 { n + 1 } else { n };
        let hh = (hi - lo) / n as f64;
        let mut s = g(lo) + g(hi);
        for i in 1..n {
            let w = if i % 2 == 1 { 4.0 } else { 2.0 };
            s += w * g(lo + hh * i as f64);
        }
        s * hh / 3.0
    };
    let section = |th: f64| -> f64 {
        let (c, x, y, phi) = frame(th);
        let (c1, x1, y1, _) = frame(th + h);
        let (c0, x0, y0, _) = frame(th - h);
        let cd = (c1 - c0) / (2.0 * h);
        let xd = (x1 - x0) / (2.0 * h);
        let yd = (y1 - y0) / (2.0 * h);
        let n = x.cross(y);
        let ray = |s: f64| -> (Vec3, Vec3) {
            let psi = s * phi;
            (
                x * psi.cos() + y * psi.sin(),
                xd * psi.cos() + yd * psi.sin(),
            )
        };
        let f = |s: f64| -> f64 {
            let (w, wd) = ray(s);
            let (aa, bb) = (cd.dot(n), wd.dot(n));
            let (rmax, _) = exit_distance(th, c, w, exits);
            if rmax <= r || !rmax.is_finite() {
                return 0.0;
            }
            (aa * (rmax * rmax - r * r) / 2.0 + bb * (rmax.powi(3) - r.powi(3)) / 3.0).abs() * phi
        };
        // The face the ray leaves through changes at most once across
        // the section (two faces): find that angle and split there.
        let face_at = |s: f64| exit_distance(th, c, ray(s).0, exits).1;
        let f0 = face_at(0.0);
        let mut split: Option<f64> = None;
        let m = 64;
        for k in 1..=m {
            let s = k as f64 / m as f64;
            if face_at(s) != f0 {
                let (mut lo, mut hi) = ((k - 1) as f64 / m as f64, s);
                for _ in 0..60 {
                    let mid = 0.5 * (lo + hi);
                    if face_at(mid) == f0 {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                split = Some(0.5 * (lo + hi));
                break;
            }
        }
        match split {
            Some(s) => simpson(&f, 0.0, s, n_psi) + simpson(&f, s, 1.0, n_psi),
            None => simpson(&f, 0.0, 1.0, n_psi),
        }
    };
    simpson(&section, a, b, n_theta)
}

/// Every pcurve of the body within the pcurve tolerance, densely sampled
/// (FIL-02).
fn assert_pcurves(b: &Body) {
    let tol = cad_brep::validate::pcurve_tolerance(&b.tol);
    for (_, ce) in b.coedges.iter() {
        let e = &b.edges[ce.edge];
        if e.degenerate {
            continue;
        }
        let f = &b.faces[b.loops[ce.owner].face];
        let dev =
            cad_geom::pcurve::pcurve_deviation(&e.curve, e.interval, &f.surface, &ce.pcurve, 64);
        assert!(
            dev <= tol.max(e.tolerance),
            "pcurve of {} on {}: {dev}",
            e.name,
            f.name
        );
    }
}

/// A block whose back wall is extruded from a control-point spline:
/// the top edge of that wall is a B-spline between a plane and a NURBS
/// surface, meeting the end walls squarely.
fn spline_block() -> Body {
    let mut sk = cad_sketch::Sketch::new();
    sk.add_polyline(
        &[
            Vec2::new(0.0, 0.0),
            Vec2::new(60.0, 0.0),
            Vec2::new(60.0, 30.0),
        ],
        false,
    );
    sk.add_spline(
        &[
            Vec2::new(60.0, 30.0),
            Vec2::new(50.0, 30.0),
            Vec2::new(40.0, 37.0),
            Vec2::new(20.0, 23.0),
            Vec2::new(10.0, 30.0),
            Vec2::new(0.0, 30.0),
        ],
        false,
    );
    sk.add_line(Vec2::new(0.0, 30.0), Vec2::new(0.0, 0.0));
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1, "one profile");
    extrude(
        &profiles[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(15.0),
        1,
        tol,
    )
    .unwrap()
}

// ----- FIL-01/02: a spline edge between a plane and a NURBS wall --------

#[test]
fn fillet_of_a_spline_extruded_edge_matches_the_wedge_integral() {
    let b = spline_block();
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::BSpline(_)) && (p.z - 15.0).abs() < 1e-9
    });
    assert_eq!(top.len(), 1, "the spline wall's top edge");
    let e = top[0];
    let curve = b.edges[e].curve.clone();
    let iv = b.edges[e].interval;
    let wall = b
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, Surface::BSpline(_)))
        .map(|(id, _)| id)
        .unwrap();
    let r = 2.5;
    let v0 = volume(&b);
    let (out, by_direct) = blend_with_path(&b, &top, Blend::Fillet(r), &direct(), 9).unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    assert_eq!(out.faces.len(), b.faces.len() + 1);
    // The reference: the spine is the spline offset inwards by r, r below
    // the top; the contacts straight above and on the wall.
    let inside_pt = Point3::new(30.0, 10.0, 7.0);
    let n2d = |t: f64| -> Vec3 {
        let d = curve.tangent(t);
        let n = Vec3::new(d.y, -d.x, 0.0).normalize();
        if n.dot(curve.eval(t) - inside_pt) > 0.0 {
            n
        } else {
            -n
        }
    };
    let spine = |t: f64| curve.eval(t) - n2d(t) * r - Vec3::Z * r;
    let contacts = |t: f64| {
        let c = spine(t);
        (c + Vec3::Z * r, c + n2d(t) * r)
    };
    // The wall is ruled vertically: in the ball's normal plane its trace
    // is the ruling through the edge point.
    let cap_exit =
        |_: f64, c: Point3, w: Vec3| ray_plane(c, w, Point3::new(0.0, 0.0, 15.0), Vec3::Z);
    let wall_exit = |t: f64, c: Point3, w: Vec3| {
        let n = n2d(t);
        let den = w.dot(n);
        (den > 1e-12).then(|| (curve.eval(t) - c).dot(n) / den)
    };
    let _ = wall;
    let removed = wedge_volume(
        &spine,
        &contacts,
        &[&cap_exit, &wall_exit],
        r,
        iv.t0,
        iv.t1,
        160,
        16,
    );
    assert!(removed > 0.0);
    assert_close(v0 - volume(&out), removed, 5e-3, "removed volume");
    // The chamfer on the same edge: a ruled B-spline cut.
    let out = blend_edges_with(&b, &top, Blend::Chamfer(2.0, 3.0), &direct(), 9).unwrap();
    assert_pcurves(&out);
    assert!(volume(&out) < v0 && volume(&out) > v0 - 3.0 * 70.0);
}

// ----- FIL-01: an elliptic edge (a cylinder cut by an oblique plane) ----

#[test]
fn fillet_of_an_elliptic_edge_between_a_cylinder_and_an_oblique_plane() {
    let c = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        30.0,
        1,
        Tolerance::default(),
    )
    .unwrap();
    let n3 = Vec3::new(30f64.to_radians().sin(), 0.0, 30f64.to_radians().cos());
    let p0 = Point3::new(0.0, 0.0, 20.0);
    let plane = cad_math::Plane {
        origin: p0,
        normal: n3,
    };
    let (_, below) = crate::split_by_plane(&c, &plane, 2).unwrap();
    let rim: Vec<EdgeId> = edges_where(&below, |e, p| {
        !matches!(e.curve, Curve3::Line(_)) && (n3.dot(p - p0)).abs() < 1e-6
    });
    assert!(!rim.is_empty(), "the elliptic rim");
    assert!(
        rim.iter().any(|&e| matches!(
            below.edges[e].curve,
            Curve3::Ellipse(_) | Curve3::BSpline(_)
        )),
        "an ellipse or a fitted curve"
    );
    let r = 1.5;
    let v0 = volume(&below);
    let opts = BlendOptions {
        tangent_chain: true,
        ..direct()
    };
    let (out, by_direct) = blend_with_path(&below, &rim[..1], Blend::Fillet(r), &opts, 9).unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    // The reference: the spine is the ellipse where the cylinder of
    // radius R − r meets the plane moved r into the material.
    let rr = 10.0 - r;
    let d = n3.dot(p0) - r;
    let spine = |th: f64| {
        let (x, y) = (rr * th.cos(), rr * th.sin());
        Point3::new(x, y, (d - n3.x * x) / n3.z)
    };
    let contacts = |th: f64| {
        let c = spine(th);
        (
            c + n3 * r,
            Point3::new(10.0 * th.cos(), 10.0 * th.sin(), c.z),
        )
    };
    let cut = |_: f64, c: Point3, w: Vec3| ray_plane(c, w, p0, n3);
    let side = |_: f64, c: Point3, w: Vec3| ray_cylinder_z(c, w, 10.0);
    let removed = wedge_volume(&spine, &contacts, &[&cut, &side], r, 0.0, 2.0 * PI, 240, 16);
    assert_close(v0 - volume(&out), removed, 5e-3, "removed volume");
}

// ----- FIL-01/03: sphere/plane and cone/plane edges → tori ---------------

fn revolved(sk: &cad_sketch::Sketch) -> Body {
    let profiles = cad_sketch::extract_profiles(sk, &Tolerance::default());
    assert_eq!(profiles.len(), 1);
    crate::revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &crate::RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle: 2.0 * PI,
        },
        1,
        Tolerance::default(),
    )
    .unwrap()
}

#[test]
fn fillets_of_sphere_and_cone_edges_are_tori() {
    // A sphere of radius 10 cut at y = 3 (the cap above).
    let h = 3.0;
    let rim = (100.0f64 - h * h).sqrt();
    let mut sk = cad_sketch::Sketch::new();
    sk.add_line(Vec2::new(0.0, h), Vec2::new(rim, h));
    sk.add_arc(Vec2::ZERO, Vec2::new(rim, h), Vec2::new(0.0, 10.0));
    sk.add_line(Vec2::new(0.0, 10.0), Vec2::new(0.0, h));
    let cap = revolved(&sk);
    assert!(
        cap.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::Sphere(_)))
    );
    let edge = edges_where(&cap, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.y - h).abs() < 1e-9
    });
    assert_eq!(edge.len(), 1);
    let r = 1.5;
    let v0 = volume(&cap);
    let (out, by_direct) = blend_with_path(&cap, &edge, Blend::Fillet(r), &direct(), 9).unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    assert!(
        out.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::Torus(t) if (t.minor - r).abs() < 1e-9))
    );
    let rc = ((10.0 - r) * (10.0 - r) - (h + r) * (h + r)).sqrt();
    let spine = |th: f64| Point3::new(rc * th.cos(), h + r, rc * th.sin());
    let contacts = |th: f64| {
        let c = spine(th);
        (Point3::new(c.x, h, c.z), c * (10.0 / c.length()))
    };
    let base = |_: f64, c: Point3, w: Vec3| ray_plane(c, w, Point3::new(0.0, h, 0.0), -Vec3::Y);
    let ball = |_: f64, c: Point3, w: Vec3| ray_sphere(c, w, Point3::ZERO, 10.0);
    let removed = wedge_volume(
        &spine,
        &contacts,
        &[&base, &ball],
        r,
        0.0,
        2.0 * PI,
        200,
        16,
    );
    assert_close(v0 - volume(&out), removed, 1e-3, "sphere cap");
    // A cone of base radius 3 and height 4: the base edge.
    let mut sk = cad_sketch::Sketch::new();
    sk.add_polyline(
        &[Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(0.0, 4.0)],
        true,
    );
    let cone = revolved(&sk);
    let edge = edges_where(&cone, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && p.y.abs() < 1e-9
    });
    assert_eq!(edge.len(), 1);
    let r = 0.4;
    let v0 = volume(&cone);
    let (out, by_direct) = blend_with_path(&cone, &edge, Blend::Fillet(r), &direct(), 9).unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    assert!(
        out.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::Torus(_)))
    );
    let rho = 3.0 - 2.0 * r;
    let spine = |th: f64| Point3::new(rho * th.cos(), r, rho * th.sin());
    let contacts = |th: f64| {
        let c = spine(th);
        let radial = Vec3::new(th.cos(), 0.0, th.sin());
        (
            Point3::new(c.x, 0.0, c.z),
            c + radial * (0.8 * r) + Vec3::Y * (0.6 * r),
        )
    };
    let base = |_: f64, c: Point3, w: Vec3| ray_plane(c, w, Point3::ZERO, -Vec3::Y);
    // 4ρ + 3y = 12 with ρ the distance from the y axis: squared, a
    // quadratic in the ray parameter.
    let flank = |_: f64, c: Point3, w: Vec3| -> Option<f64> {
        let (cx, cz, wx, wz) = (c.x, c.z, w.x, w.z);
        let (cy, wy) = (c.y, w.y);
        // 16 (|h|²) = (12 − 3y)²
        let a = 16.0 * (wx * wx + wz * wz) - 9.0 * wy * wy;
        let b = 16.0 * (cx * wx + cz * wz) + 3.0 * wy * (12.0 - 3.0 * cy);
        let k = 16.0 * (cx * cx + cz * cz) - (12.0 - 3.0 * cy).powi(2);
        let disc = b * b - a * k;
        if disc < 0.0 || a.abs() < 1e-15 {
            return None;
        }
        let roots = [(-b - disc.sqrt()) / a, (-b + disc.sqrt()) / a];
        roots
            .into_iter()
            .filter(|&t| t > 1e-12 && 12.0 - 3.0 * (cy + t * wy) >= 0.0)
            .fold(None, |m: Option<f64>, t| Some(m.map_or(t, |m| m.min(t))))
    };
    let removed = wedge_volume(
        &spine,
        &contacts,
        &[&base, &flank],
        r,
        0.0,
        2.0 * PI,
        200,
        16,
    );
    assert_close(v0 - volume(&out), removed, 1e-3, "cone base");
}

// ----- FIL-05/06: tangent chains, closed (a rounded rectangle) ---------

fn rounded_block(rc: f64) -> Body {
    let (w, h) = (60.0, 40.0);
    let mut sk = cad_sketch::Sketch::new();
    // Counter-clockwise; the corner arcs run counter-clockwise too.
    sk.add_line(Vec2::new(rc, 0.0), Vec2::new(w - rc, 0.0));
    sk.add_arc(
        Vec2::new(w - rc, rc),
        Vec2::new(w - rc, 0.0),
        Vec2::new(w, rc),
    );
    sk.add_line(Vec2::new(w, rc), Vec2::new(w, h - rc));
    sk.add_arc(
        Vec2::new(w - rc, h - rc),
        Vec2::new(w, h - rc),
        Vec2::new(w - rc, h),
    );
    sk.add_line(Vec2::new(w - rc, h), Vec2::new(rc, h));
    sk.add_arc(
        Vec2::new(rc, h - rc),
        Vec2::new(rc, h),
        Vec2::new(0.0, h - rc),
    );
    sk.add_line(Vec2::new(0.0, h - rc), Vec2::new(0.0, rc));
    sk.add_arc(Vec2::new(rc, rc), Vec2::new(0.0, rc), Vec2::new(rc, 0.0));
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1, "one rounded rectangle");
    extrude(
        &profiles[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(15.0),
        1,
        tol,
    )
    .unwrap()
}

/// A disk with a hexagonal through-hole, then rounds on the six inside
/// corners. The rim is a closed chain alternating lines and circle arcs.
fn disk_with_rounded_hex_hole() -> Body {
    let tol = Tolerance::default();
    let disk = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        30.0,
        12.0,
        2,
        tol,
    )
    .unwrap();
    let hole = prism(6, 15.0, 12.0);
    let b = boolean(&disk, &hole, BoolOp::Subtract, 3).unwrap();
    let vertical = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && p.truncate().length() < 20.0
    });
    assert_eq!(vertical.len(), 6);
    let out = blend_edges_with(&b, &vertical, Blend::Fillet(2.0), &direct(), 4).unwrap();
    let want = PI * 30.0 * 30.0 * 12.0 - 6.0 * 15.0 * 15.0 / (4.0 * (PI / 6.0).tan()) * 12.0
        + 6.0 * 4.0 * ((PI / 6.0).tan() - PI / 6.0) * 12.0;
    assert_close(volume(&out), want, 1e-3, "rounded hex hole");
    out
}

#[test]
fn nonstandard_overdrag_of_a_rounded_hex_hole_rim_is_a_valid_conic_chain() {
    let b = disk_with_rounded_hex_hole();
    let picked = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Line(_))
            && (p.z - 12.0).abs() < b.tol.linear
            && p.truncate().length() < 20.0
    });
    let opts = BlendOptions {
        tangent_chain: true,
        auto_limit: true,
        deform_beyond_limit: true,
        ..Default::default()
    };
    let result = crate::blend_adaptive(&b, &picked[..1], Blend::Fillet(30.0), &opts, 5).unwrap();
    assert!(
        result.deformed,
        "used {} limit {:?}",
        result.applied_size, result.limit
    );
    let r = result.applied_size;
    let w = (PI / 4.0).cos() * result.weight_scale;
    let perimeter = 90.0 - 24.0 * (PI / 6.0).tan() + 4.0 * PI;
    let n = 10000;
    let removed: f64 = (0..n)
        .map(|i| {
            let t = (i as f64 + 0.5) / n as f64;
            let d = (1.0 - t).powi(2) + 2.0 * w * t * (1.0 - t) + t * t;
            let dd = 2.0 * (1.0 - w) * (2.0 * t - 1.0);
            let x = r * (1.0 - t).powi(2) / d;
            let dy = (2.0 * r * t * d - r * t * t * dd) / (d * d);
            (perimeter * x + PI * x * x) * dy / n as f64
        })
        .sum();
    assert!(result.body.shells.iter().all(|(_, sh)| sh.closed));
    assert_close(
        volume(&result.body),
        volume(&b) - removed,
        5e-3,
        "closed conic hole rim",
    );
    assert_pcurves(&result.body);
}

#[test]
fn rounded_hex_hole_rim_takes_fillets_and_chamfers() {
    let b = disk_with_rounded_hex_hole();
    let picked = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Line(_))
            && (p.z - 12.0).abs() < 1e-6
            && p.truncate().length() < 20.0
    });
    let seed = &picked[..1];
    let chains = crate::blend_chains(&b, seed, true);
    assert_eq!(chains.len(), 1);
    assert_eq!(chains[0].edges.len(), 12);
    assert!(chains[0].closed);
    let opts = BlendOptions {
        tangent_chain: true,
        ..direct()
    };
    let v0 = volume(&b);
    let perimeter = 90.0 - 24.0 * (PI / 6.0).tan() + 4.0 * PI;
    for blend in [
        Blend::Fillet(1.0),
        Blend::Chamfer(1.0, 1.0),
        Blend::Fillet(5.0),
        Blend::Chamfer(5.0, 5.0),
        Blend::Fillet(10.0),
        Blend::Chamfer(10.0, 10.0),
    ] {
        let out = blend_edges_with(&b, seed, blend.clone(), &opts, 5)
            .unwrap_or_else(|e| panic!("{blend:?}: {e}"));
        let r = blend.size();
        let (first, second) = match blend {
            Blend::Fillet(_) => (r * r * (1.0 - PI / 4.0), r.powi(3) * (5.0 / 3.0 - PI / 2.0)),
            _ => (r * r / 2.0, r.powi(3) / 3.0),
        };
        assert_close(
            volume(&out),
            v0 - perimeter * first - PI * second,
            1e-3,
            &format!("{blend:?}"),
        );
        assert_pcurves(&out);
    }
}

#[test]
fn solid_tools_resolve_rounds_and_chamfers_that_consume_a_short_face() {
    let b = box_body(
        Point3::ZERO,
        Point3::new(20.0, 50.0, 10.0),
        1,
        Tolerance::default(),
    )
    .unwrap();
    let edges = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999) && p.y.abs() < 1e-6
    });
    assert_eq!(edges.len(), 2);
    let opts = BlendOptions {
        resolve_overlaps: true,
        ..Default::default()
    };
    for blend in [
        Blend::Chamfer(12.0, 12.0),
        Blend::Fillet(12.0),
        Blend::Chamfer(30.0, 30.0),
        Blend::Fillet(30.0),
    ] {
        let out = blend_edges_with(&b, &edges, blend.clone(), &opts, 6)
            .unwrap_or_else(|e| panic!("{blend:?}: {e}"));
        assert!(out.shells.iter().all(|(_, s)| s.closed));
        let r = blend.size();
        let removed_area = match blend {
            Blend::Chamfer(..) => 20.0 * r - 100.0,
            _ => {
                let q = r - 10.0;
                let integral = 0.5 * (q * (r * r - q * q).sqrt() + r * r * (q / r).asin());
                20.0 * r - PI * r * r / 2.0 + 2.0 * integral
            }
        };
        assert_close(
            volume(&out),
            10000.0 - removed_area * 10.0,
            1e-3,
            &format!("{blend:?}"),
        );
        assert_pcurves(&out);
    }
}

#[test]
fn solid_tools_resolve_overlapping_cylinder_rim_rounds() {
    let b = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        30.0,
        12.0,
        1,
        Tolerance::default(),
    )
    .unwrap();
    let rims = edges_where(&b, |e, _| matches!(e.curve, Curve3::Circle(_)));
    assert_eq!(rims.len(), 2);
    let r = 8.0_f64;
    let out = blend_edges_with(
        &b,
        &rims,
        Blend::Fillet(r),
        &BlendOptions {
            resolve_overlaps: true,
            ..Default::default()
        },
        2,
    )
    .unwrap();
    // The two toroidal cutters meet at mid-height and consume the whole
    // cylindrical wall. Integrate the remaining radius squared over the
    // lower half, then mirror it (midpoint quadrature, independent of tess).
    let n = 10000;
    let half_volume: f64 = (0..n)
        .map(|i| {
            let z = 6.0 * (i as f64 + 0.5) / n as f64;
            let radius = 30.0 - r + (r * r - (z - r).powi(2)).sqrt();
            PI * radius * radius * 6.0 / n as f64
        })
        .sum();
    assert!(out.shells.iter().all(|(_, s)| s.closed));
    assert_close(
        volume(&out),
        2.0 * half_volume,
        1e-3,
        "overlapping toroidal rims",
    );
    assert_pcurves(&out);
}

#[test]
fn cylinder_rim_resolution_keeps_caps_and_works_on_an_oblique_axis() {
    let b = cylinder_body(
        Frame::from_normal(
            Point3::new(7.0, -9.0, 13.0),
            Vec3::new(1.0, 2.0, 3.0).normalize(),
        ),
        30.0,
        12.0,
        1,
        Tolerance::default(),
    )
    .unwrap();
    let rims = edges_where(&b, |e, _| matches!(e.curve, Curve3::Circle(_)));
    let caps: Vec<_> = b
        .faces
        .iter()
        .filter(|(_, f)| matches!(f.surface, Surface::Plane(_)))
        .map(|(_, f)| f.name)
        .collect();
    for blend in [Blend::Chamfer(8.0, 8.0), Blend::Fillet(20.0)] {
        let opts = BlendOptions {
            resolve_overlaps: true,
            ..Default::default()
        };
        let out = blend_edges_with(&b, &rims, blend.clone(), &opts, 2).unwrap();
        let r = blend.size();
        let n = 10000;
        let expected: f64 = (0..n)
            .map(|i| {
                let z = 6.0 * (i as f64 + 0.5) / n as f64;
                let radius = match blend {
                    Blend::Fillet(_) => 30.0 - r + (r * r - (z - r).powi(2)).sqrt(),
                    _ => 30.0 - r + z,
                };
                2.0 * PI * radius * radius * 6.0 / n as f64
            })
            .sum();
        assert!(out.shells.iter().all(|(_, s)| s.closed));
        assert_close(volume(&out), expected, 1e-3, &format!("{blend:?}"));
        assert_pcurves(&out);
        for &name in &caps {
            assert!(out.face_by_name(name).is_some(), "cap {name}");
        }
        let again = blend_edges_with(&b, &rims, blend, &opts, 2).unwrap();
        assert_eq!(face_names(&out), face_names(&again));
    }
}

#[test]
fn a_tangent_chain_around_a_rounded_block_is_one_closed_blend() {
    let rc = 8.0;
    let b = rounded_block(rc);
    let top_line = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Line(_)) && (p.z - 15.0).abs() < 1e-9 && p.y.abs() < 1e-9
    });
    assert_eq!(top_line.len(), 1);
    let chains = crate::blend_chains(&b, &top_line, true);
    assert_eq!(chains.len(), 1);
    assert_eq!(chains[0].edges.len(), 8);
    assert!(chains[0].closed);
    let r = 2.0;
    let opts = BlendOptions {
        tangent_chain: true,
        ..direct()
    };
    let v0 = volume(&b);
    let (out, by_direct) = blend_with_path(&b, &top_line, Blend::Fillet(r), &opts, 9).unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    assert_eq!(out.faces.len(), b.faces.len() + 8);
    let section = r * r * (1.0 - PI / 4.0);
    let cx = r * (5.0 / 6.0 - PI / 4.0) / (1.0 - PI / 4.0);
    let path = 2.0 * (60.0 - 2.0 * rc) + 2.0 * (40.0 - 2.0 * rc) + 2.0 * PI * (rc - cx);
    assert_close(v0 - volume(&out), section * path, 1e-3, "closed chain");
    assert_eq!(
        out.faces
            .iter()
            .filter(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
            .count(),
        4 + 4
    );
    assert_eq!(
        out.faces
            .iter()
            .filter(|(_, f)| matches!(f.surface, Surface::Torus(_)))
            .count(),
        4
    );
    // Without the chain, end the single edge on neighbouring curved walls.
    // The old tool returned an open shell and the direct cap took the wrong
    // root at its start. The direct result is now a solid.
    let (single, by_direct) =
        blend_with_path(&b, &top_line, Blend::Fillet(r), &BlendOptions::default(), 9).unwrap();
    assert!(by_direct);
    assert!(single.shells.iter().all(|(_, s)| s.closed));
    let samples = 20000;
    let removed: f64 = (0..samples)
        .map(|i| {
            let y = r * (i as f64 + 0.5) / samples as f64;
            let depth = r - (r * r - (y - r).powi(2)).sqrt();
            let width = 60.0 - 2.0 * rc + 2.0 * (rc * rc - (y - rc).powi(2)).sqrt();
            depth * width * r / samples as f64
        })
        .sum();
    assert_close(
        v0 - volume(&single),
        removed,
        5e-3,
        "single edge against curved ends",
    );
    assert_pcurves(&single);
    // An open chain: a block with only its right corners rounded; the
    // right top edge's chain is five edges ending at the sharp corners.
    let (w, h) = (60.0, 40.0);
    let mut sk = cad_sketch::Sketch::new();
    sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(w - rc, 0.0));
    sk.add_arc(
        Vec2::new(w - rc, rc),
        Vec2::new(w - rc, 0.0),
        Vec2::new(w, rc),
    );
    sk.add_line(Vec2::new(w, rc), Vec2::new(w, h - rc));
    sk.add_arc(
        Vec2::new(w - rc, h - rc),
        Vec2::new(w, h - rc),
        Vec2::new(w - rc, h),
    );
    sk.add_line(Vec2::new(w - rc, h), Vec2::new(0.0, h));
    sk.add_line(Vec2::new(0.0, h), Vec2::new(0.0, 0.0));
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1);
    let half = extrude(
        &profiles[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(15.0),
        1,
        tol,
    )
    .unwrap();
    let right = edges_where(&half, |e, p| {
        matches!(e.curve, Curve3::Line(_)) && (p.z - 15.0).abs() < 1e-9 && (p.x - w).abs() < 1e-9
    });
    assert_eq!(right.len(), 1);
    let chains = crate::blend_chains(&half, &right, true);
    assert_eq!(chains[0].edges.len(), 5);
    assert!(!chains[0].closed);
    let v0 = volume(&half);
    let (out, by_direct) = blend_with_path(&half, &right, Blend::Fillet(r), &opts, 9)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(by_direct);
    assert_pcurves(&out);
    let path = 2.0 * (w - rc) + (h - 2.0 * rc) + PI * (rc - cx);
    assert_close(
        v0 - volume(&out),
        section * path,
        1e-3,
        "open chain of five",
    );
}

// ----- FIL-04: names, FIL-12: thread count ------------------------------

#[test]
fn blend_names_are_stable_and_thread_independent() {
    let b = spline_block();
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::BSpline(_)) && (p.z - 15.0).abs() < 1e-9
    });
    let names = |b: &Body| -> (Vec<_>, Vec<_>, Vec<_>) {
        (
            b.faces.iter().map(|(_, f)| f.name).collect(),
            b.edges.iter().map(|(_, e)| e.name).collect(),
            b.vertices.iter().map(|(_, v)| v.name).collect(),
        )
    };
    let small = blend_edges_with(&b, &top, Blend::Fillet(2.0), &direct(), 9).unwrap();
    let large = blend_edges_with(&b, &top, Blend::Fillet(3.0), &direct(), 9).unwrap();
    assert_eq!(
        names(&small),
        names(&large),
        "the same names for any radius"
    );
    for (_, f) in b.faces.iter() {
        assert!(small.face_by_name(f.name).is_some(), "{} kept", f.name);
    }
    let fresh: Vec<_> = small
        .faces
        .iter()
        .filter(|(_, f)| b.face_by_name(f.name).is_none())
        .collect();
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].1.name.feature, 9);
    // Thread count: the rounded block's chain and the spline edge.
    let pool = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
    };
    let rb = rounded_block(8.0);
    let picks: Vec<EdgeId> = edges_where(&rb, |e, p| {
        (p.z - 15.0).abs() < 1e-9
            && matches!(e.curve, Curve3::Line(_))
            && (p.y.abs() < 1e-9 || p.x.abs() < 1e-9)
    });
    assert_eq!(picks.len(), 2);
    let opts = BlendOptions {
        tangent_chain: true,
        ..direct()
    };
    let run = |threads: usize| {
        pool(threads)
            .install(|| blend_edges_with(&rb, &picks, Blend::Fillet(1.5), &opts, 9).unwrap())
    };
    let (one, four) = (run(1), run(4));
    assert_eq!(one.counts(), four.counts());
    assert_eq!(names(&one), names(&four));
    for ((_, a), (_, b)) in one.vertices.iter().zip(four.vertices.iter()) {
        assert_eq!(a.point, b.point);
    }
}

// ----- FIL-07: the limit reported is where the blend starts failing -----

#[test]
fn the_reported_maximum_is_where_the_blend_starts_failing() {
    let b = spline_block();
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::BSpline(_)) && (p.z - 15.0).abs() < 1e-9
    });
    let report = &blend_check(&b, &top, Blend::Fillet(2.0), &direct())[0];
    assert!(report.fits);
    let max = report.max.expect("a limit");
    assert!(max > 2.0 && max < 15.0, "{}", report.message);
    assert!(
        blend_edges_with(&b, &top, Blend::Fillet(max * 0.98), &direct(), 9).is_ok(),
        "just under the limit fits"
    );
    assert!(
        blend_edges_with(&b, &top, Blend::Fillet(max * 1.03), &direct(), 9).is_err(),
        "just over the limit fails"
    );
}

// ----- FIL-01 at an oblique end: the end curve is fitted ----------------

#[test]
fn a_fillet_ending_on_an_oblique_face_matches_the_analytic_volume() {
    let b = plate();
    let n = Vec3::new(1.0, 0.35, 0.2).normalize();
    let plane = cad_math::Plane {
        origin: Point3::new(70.0, 25.0, 5.0),
        normal: n,
    };
    let (_, keep) = crate::split_by_plane(&b, &plane, 2).unwrap();
    // The top front edge along x (y = 0, z = 10).
    let edge = edges_where(&keep, |e, p| {
        matches!(e.curve, Curve3::Line(_)) && p.y.abs() < 1e-9 && (p.z - 10.0).abs() < 1e-9
    });
    assert_eq!(edge.len(), 1);
    let r = 3.0;
    let v0 = volume(&keep);
    let (out, by_direct) = blend_with_path(&keep, &edge, Blend::Fillet(r), &direct(), 9).unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    // The wedge's length varies linearly over its section: A·(ℓ at the
    // centroid). Section centroid at (cx in from y = 0, cx down from
    // z = 10); the oblique end is at x = 70 − (0.35 y' + 0.2 z')/1 with
    // y' = y − 25, z' = z − 5.
    let section = r * r * (1.0 - PI / 4.0);
    let cx = r * (5.0 / 6.0 - PI / 4.0) / (1.0 - PI / 4.0);
    let (yc, zc) = (cx, 10.0 - cx);
    let x_end = 70.0 - (0.35 * (yc - 25.0) + 0.2 * (zc - 5.0)) / 1.0;
    assert_close(v0 - volume(&out), section * x_end, 1e-3, "oblique end");
}

// ----- FIL-08 / CHM-06: corners -----------------------------------------

fn count_kind(b: &Body, pred: impl Fn(&Surface) -> bool) -> usize {
    b.faces.iter().filter(|(_, f)| pred(&f.surface)).count()
}

/// Three equal fillets meeting at a box corner get an exact spherical
/// patch; all twelve edges give the rounded box.
#[test]
fn fillets_meeting_at_a_corner_get_a_spherical_patch() {
    let (a, b, c) = (80.0, 50.0, 10.0);
    let plate = plate();
    let r = 3.0;
    let corner_edges = edges_where(&plate, |e, p| {
        matches!(e.curve, Curve3::Line(_))
            && [p.x, p.y, p.z].iter().filter(|v| v.abs() < 1e-9).count() == 2
    });
    assert_eq!(corner_edges.len(), 3);
    let (out, by_direct) = blend_with_path(
        &plate,
        &corner_edges,
        Blend::Fillet(r),
        &BlendOptions::default(),
        9,
    )
    .unwrap();
    assert!(by_direct, "corners take the direct construction");
    assert_pcurves(&out);
    assert_eq!(count_kind(&out, |s| matches!(s, Surface::Sphere(_))), 1);
    assert_eq!(count_kind(&out, |s| matches!(s, Surface::Cylinder(_))), 3);
    let section = r * r * (1.0 - PI / 4.0);
    let removed = section * ((a - r) + (b - r) + (c - r)) + r * r * r - PI * r * r * r / 6.0;
    assert_close(a * b * c - volume(&out), removed, 1e-3, "one corner");
    // All twelve edges: the rounded box.
    let all: Vec<EdgeId> = plate.edges.iter().map(|(id, _)| id).collect();
    let (out, by_direct) =
        blend_with_path(&plate, &all, Blend::Fillet(r), &BlendOptions::default(), 9).unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    assert_eq!(count_kind(&out, |s| matches!(s, Surface::Sphere(_))), 8);
    assert_eq!(count_kind(&out, |s| matches!(s, Surface::Cylinder(_))), 12);
    assert_eq!(out.faces.len(), 26);
    let (a2, b2, c2) = (a - 2.0 * r, b - 2.0 * r, c - 2.0 * r);
    let want = a2 * b2 * c2
        + 2.0 * r * (a2 * b2 + b2 * c2 + a2 * c2)
        + PI * r * r * (a2 + b2 + c2)
        + 4.0 / 3.0 * PI * r * r * r;
    assert_close(volume(&out), want, 1e-3, "rounded box");
    // Names: the same for another radius; the box's faces keep theirs.
    let names = |b: &Body| -> Vec<_> { b.faces.iter().map(|(_, f)| f.name).collect() };
    let other = blend_edges_with(
        &plate,
        &all,
        Blend::Fillet(2.0),
        &BlendOptions::default(),
        9,
    )
    .unwrap();
    assert_eq!(names(&out), names(&other));
    for (_, f) in plate.faces.iter() {
        assert!(out.face_by_name(f.name).is_some());
    }
}

/// Three equal chamfers at a corner are joined by a flat triangle; all
/// twelve edges give the box cut back `2d²(a+b+c) − 16d³/3`.
#[test]
fn chamfers_meeting_at_a_corner_get_a_flat_triangle() {
    let (a, b, c) = (80.0, 50.0, 10.0);
    let plate = plate();
    let d = 2.0;
    let all: Vec<EdgeId> = plate.edges.iter().map(|(id, _)| id).collect();
    let (out, by_direct) = blend_with_path(
        &plate,
        &all,
        Blend::Chamfer(d, d),
        &BlendOptions::default(),
        9,
    )
    .unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    assert_eq!(out.faces.len(), 26);
    assert!(
        out.faces
            .iter()
            .all(|(_, f)| matches!(f.surface, Surface::Plane(_)))
    );
    let want = a * b * c - 2.0 * d * d * (a + b + c) + 16.0 * d * d * d / 3.0;
    assert_close(volume(&out), want, 1e-6, "chamfered box");
    // Unequal distances at a corner are refused with a reason (the tool
    // construction takes over under Auto).
    let err = blend_edges_with(&plate, &all, Blend::Chamfer(1.0, 2.0), &direct(), 9).unwrap_err();
    assert!(err.to_string().contains("equal"), "{err}");
    assert!(
        blend_edges_with(
            &plate,
            &all,
            Blend::Chamfer(1.0, 2.0),
            &BlendOptions::default(),
            9
        )
        .is_ok()
    );
}

/// Concave fillets inside a pocket: the floor's four edges and the four
/// vertical edges meet in four concave corners (spheres) and end at the
/// top in caps.
#[test]
fn concave_fillets_in_a_pocket_meet_in_spherical_corners() {
    let plate = plate();
    let (w, l, h) = (40.0, 30.0, 6.0);
    let pocket = boolean(
        &plate,
        &box_body(
            Point3::new(20.0, 10.0, 10.0 - h),
            Point3::new(20.0 + w, 10.0 + l, 11.0),
            2,
            Tolerance::default(),
        )
        .unwrap(),
        BoolOp::Subtract,
        3,
    )
    .unwrap();
    let inner = edges_where(&pocket, |e, p| {
        matches!(e.curve, Curve3::Line(_))
            && p.x > 19.0
            && p.x < 61.0
            && p.y > 9.0
            && p.y < 41.0
            && p.z < 10.0 - 1e-9
    });
    assert_eq!(inner.len(), 8, "four floor edges and four vertical ones");
    let r = 1.5;
    let v0 = volume(&pocket);
    let (out, by_direct) = blend_with_path(
        &pocket,
        &inner,
        Blend::Fillet(r),
        &BlendOptions::default(),
        9,
    )
    .unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    assert_eq!(count_kind(&out, |s| matches!(s, Surface::Sphere(_))), 4);
    let section = r * r * (1.0 - PI / 4.0);
    let added = section * (2.0 * (w - 2.0 * r) + 2.0 * (l - 2.0 * r) + 4.0 * (h - r))
        + 4.0 * (r * r * r - PI * r * r * r / 6.0);
    assert_close(volume(&out) - v0, added, 1e-3, "pocket");
}

// ----- FIL-10 / FIL-11: variable radius and chord length -----------------

#[test]
fn variable_radius_and_chord_fillets() {
    let b = plate();
    // The long top edge along x at y = 0, z = 10 (80 long).
    let edge = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Line(_)) && p.y.abs() < 1e-9 && (p.z - 10.0).abs() < 1e-9
    });
    assert_eq!(edge.len(), 1);
    let section = 1.0 - PI / 4.0;
    // Linear from 1 to 3: ∫ r² = (1 + 3 + 9)/3 per unit length.
    let linear = Blend::FilletVariable {
        radii: vec![(0.0, 1.0), (1.0, 3.0)],
        smooth: false,
    };
    let (out, by_direct) =
        blend_with_path(&b, &edge, linear.clone(), &BlendOptions::default(), 9).unwrap();
    assert!(by_direct);
    assert_pcurves(&out);
    assert_close(
        40000.0 - volume(&out),
        section * 80.0 * 13.0 / 3.0,
        5e-3,
        "linear",
    );
    assert!(
        out.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::BSpline(_))),
        "a varying radius is a canal surface"
    );
    // Smooth: ∫ (1 + 2·h)² with h = 3s² − 2s³ is 3 + 52/35.
    let smooth = Blend::FilletVariable {
        radii: vec![(0.0, 1.0), (1.0, 3.0)],
        smooth: true,
    };
    let out = blend_edges_with(&b, &edge, smooth, &BlendOptions::default(), 9).unwrap();
    assert_close(
        40000.0 - volume(&out),
        section * 80.0 * (3.0 + 52.0 / 35.0),
        5e-3,
        "smooth",
    );
    // A middle stop: 1 → 3 → 1 over the halves.
    let bump = Blend::FilletVariable {
        radii: vec![(0.0, 1.0), (0.5, 3.0), (1.0, 1.0)],
        smooth: false,
    };
    let out = blend_edges_with(&b, &edge, bump, &BlendOptions::default(), 9).unwrap();
    assert_close(
        40000.0 - volume(&out),
        section * 80.0 * 13.0 / 3.0,
        5e-3,
        "bump",
    );
    // Chord 2 on a right angle: the radius is √2, an exact cylinder.
    let (out, _) = blend_with_path(
        &b,
        &edge,
        Blend::FilletChord(2.0),
        &BlendOptions::default(),
        9,
    )
    .unwrap();
    assert_pcurves(&out);
    assert_close(40000.0 - volume(&out), section * 2.0 * 80.0, 1e-3, "chord");
    assert!(out.faces.iter().any(
        |(_, f)| matches!(f.surface, Surface::Cylinder(c) if (c.radius - 2f64.sqrt()).abs() < 1e-9)
    ));
    // Chord along an edge whose angle varies (the oblique cut of a
    // cylinder): the contact curves stay the chord apart.
    let c = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        30.0,
        1,
        Tolerance::default(),
    )
    .unwrap();
    let n3 = Vec3::new(30f64.to_radians().sin(), 0.0, 30f64.to_radians().cos());
    let p0 = Point3::new(0.0, 0.0, 20.0);
    let (_, below) = crate::split_by_plane(
        &c,
        &cad_math::Plane {
            origin: p0,
            normal: n3,
        },
        2,
    )
    .unwrap();
    let rim = edges_where(&below, |e, p| {
        !matches!(e.curve, Curve3::Line(_)) && (n3.dot(p - p0)).abs() < 1e-6
    });
    let opts = BlendOptions {
        tangent_chain: true,
        ..Default::default()
    };
    let chord = 1.5;
    let out = blend_edges_with(&below, &rim[..1], Blend::FilletChord(chord), &opts, 9).unwrap();
    assert_pcurves(&out);
    let blend_face = out
        .faces
        .iter()
        .find(|(_, f)| below.face_by_name(f.name).is_none())
        .map(|(id, _)| id)
        .unwrap();
    // The two contact edges of the blend: the ones its loop shares with
    // the old faces; sampled at the same parameter they are the chord
    // apart.
    let contacts: Vec<EdgeId> = out
        .face_edges(blend_face)
        .into_iter()
        .filter(|&e| {
            out.edge_faces(e)
                .iter()
                .any(|&f| f != blend_face && below.face_by_name(out.faces[f].name).is_some())
        })
        .collect();
    assert_eq!(contacts.len(), 2, "two contact edges");
    let (ea, eb) = (&out.edges[contacts[0]], &out.edges[contacts[1]]);
    let iv = ea
        .interval
        .intersect(&eb.interval)
        .expect("the same parameter range");
    for k in 1..8 {
        let t = iv.lerp(k as f64 / 8.0);
        let d = ea.curve.eval(t).distance(eb.curve.eval(t));
        assert!((d - chord).abs() < 2e-3, "chord {d} at {t}");
    }
}

// ----- FIL-12: many edges in parallel --------------------------------------

/// 200 hole edges of a perforated plate blended directly: a guard on the
/// time (generous for a debug build) and the same body on one thread and
/// on four.
#[test]
fn two_hundred_hole_edges_blend_directly_in_parallel() {
    let mut sk = cad_sketch::Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(200.0, 120.0));
    for i in 0..20 {
        for j in 0..10 {
            sk.add_circle(Vec2::new(6.0 + 9.8 * i as f64, 6.0 + 11.5 * j as f64), 2.0);
        }
    }
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    let outer = profiles
        .iter()
        .max_by(|a, b| a.area.total_cmp(&b.area))
        .unwrap();
    let plate = extrude(
        outer,
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(10.0),
        1,
        tol,
    )
    .unwrap();
    let tops = edges_where(&plate, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.z - 10.0).abs() < 1e-6
    });
    assert_eq!(tops.len(), 200);
    let r = 0.5;
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let t = std::time::Instant::now();
        let out = pool
            .install(|| blend_with_path(&plate, &tops, Blend::Fillet(r), &direct(), 9).unwrap());
        (out.0, t.elapsed().as_secs_f64())
    };
    let (one, t1) = run(1);
    let (four, t4) = run(4);
    eprintln!("200 hole edges directly: {t1:.3} s on one thread, {t4:.3} s on four");
    assert!(t4 < 30.0, "{t4} s");
    assert_eq!(one.counts(), four.counts());
    assert_eq!(one.faces.len(), plate.faces.len() + 200);
    let names = |b: &Body| -> Vec<_> { b.faces.iter().map(|(_, f)| f.name).collect() };
    assert_eq!(names(&one), names(&four));
    assert!(validate(&four).is_empty());
    // The tool construction on the same edges, for the record.
    let t = std::time::Instant::now();
    let tool = blend_with_path(
        &plate,
        &tops,
        Blend::Fillet(r),
        &BlendOptions {
            method: Method::Tool,
            ..Default::default()
        },
        9,
    )
    .unwrap()
    .0;
    eprintln!(
        "200 hole edges by tools: {:.3} s",
        t.elapsed().as_secs_f64()
    );
    let coarse = TessTol::default();
    let vd = mass_props(&tessellate(&four, &coarse)).volume;
    let vt = mass_props(&tessellate(&tool, &coarse)).volume;
    assert_close(vd, vt, 1e-3, "direct vs tool volume");
}

// ----- FIL-13: a blend that does not fit fails at once -------------------

/// Janelle's blob (the fixture's Sketch2, spline 7): a closed fit spline
/// whose tightest span has a curvature radius of about 3.1 mm, extruded
/// 10 mm. Returns the body and its top edge.
fn blob() -> (Body, EdgeId) {
    let mut sk = cad_sketch::Sketch::new();
    sk.add_spline_fit(
        &[
            Vec2::new(-60.0, 10.0),
            Vec2::new(-40.0, 80.0),
            Vec2::new(30.0, 30.0),
            Vec2::new(30.0, -20.0),
            Vec2::new(-10.0, 10.0),
            Vec2::new(-30.0, 20.0),
            Vec2::new(-30.0, -10.0),
        ],
        true,
        3,
    )
    .unwrap();
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1, "one profile");
    let b = extrude(
        &profiles[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(10.0),
        1,
        tol,
    )
    .unwrap();
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::BSpline(_)) && (p.z - 10.0).abs() < 1e-9
    });
    assert_eq!(top.len(), 1, "the top edge");
    (b, top[0])
}

/// The estimate a failure message carries ("about X mm").
fn estimate_in(err: &str) -> f64 {
    err.split("is about ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no estimate in {err}"))
}

/// A blend that cannot be made is refused in milliseconds with the reason
/// and an estimate of the limit: a radius taller than the body by the
/// coarse search, a chamfer likewise, and a cap round larger than the
/// cylinder (the spine folds back everywhere, nothing to trim) from the
/// edge's curvature, within 1 % of the exact limit `blend_check` searches
/// for.
/// Wall-clock bound of the "fails fast" and "built fast" checks. They take
/// 15 to 30 ms alone, but some 200 tests share the CPU when the suite runs
/// and tighter bounds (0.5 and 1 s) failed there; the slowness they guard
/// against took 33 s to minutes.
const FAST_MS: u128 = 5000;

#[test]
fn a_failing_spline_edge_fillet_fails_fast_with_an_estimate() {
    let (b, top) = blob();
    let t = std::time::Instant::now();
    let err = blend_edges_with(&b, &[top], Blend::Fillet(12.0), &direct(), 9)
        .unwrap_err()
        .to_string();
    let took = t.elapsed();
    eprintln!("blob fillet 12 failure: {took:?}: {err}");
    assert!(took.as_millis() < FAST_MS, "{took:?}");
    assert!(err.contains("does not fit"), "{err}");
    assert!(err.contains("about"), "{err}");
    let t = std::time::Instant::now();
    let err = blend_edges_with(&b, &[top], Blend::Chamfer(12.0, 12.0), &direct(), 9)
        .unwrap_err()
        .to_string();
    let took = t.elapsed();
    eprintln!("blob chamfer 12 failure: {took:?}: {err}");
    assert!(took.as_millis() < FAST_MS, "{took:?}");
    assert!(err.contains("does not fit"), "{err}");
    assert!(err.contains("coarse search"), "{err}");
    // The fold-back estimate: a cap round larger than the cylinder.
    let tol = Tolerance::default();
    let c = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        20.0,
        1,
        tol,
    )
    .unwrap();
    let cap = edges_where(&c, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.z - 20.0).abs() < 1e-9
    });
    let t = std::time::Instant::now();
    let err = blend_edges_with(&c, &cap, Blend::Fillet(11.0), &direct(), 9)
        .unwrap_err()
        .to_string();
    let took = t.elapsed();
    eprintln!("cap fillet 11 failure: {took:?}: {err}");
    assert!(took.as_millis() < FAST_MS, "{took:?}");
    assert!(err.contains("folds back"), "{err}");
    assert!(err.contains("from the edge's curvature"), "{err}");
    let about = estimate_in(&err);
    let report = &blend_check(&c, &cap, Blend::Fillet(11.0), &direct())[0];
    assert!(!report.fits);
    assert_eq!(report.reason, Some(Reason::SelfIntersecting));
    let max = report.max.expect("a limit");
    assert!(
        (about - max).abs() <= 0.01 * max,
        "estimate {about} vs limit {max}"
    );
}

/// The station sampling is coarse first and refined by the fit: a long
/// spline edge gets hundreds of stations, not thousands, and the blend
/// is built in well under a second.
#[test]
fn a_spline_edge_fillet_is_built_fast() {
    let b = spline_block();
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::BSpline(_)) && (p.z - 15.0).abs() < 1e-9
    });
    let t = std::time::Instant::now();
    let out = blend_edges_with(&b, &top, Blend::Fillet(2.5), &direct(), 9).unwrap();
    let took = t.elapsed();
    eprintln!("spline fillet: {took:?}");
    assert!(took.as_millis() < FAST_MS, "{took:?}");
    assert!(validate(&out).is_empty());
}

// ----- FIL-15: the figure-8 (two overlapping circles) ------------------

/// Two overlapping circles extruded as one body (the regions of their
/// union): a figure-8 whose top outline is two convex arcs meeting at
/// two reflex corners at the waist, where the two vertical edges between
/// the cylinders are concave.
fn figure8() -> Body {
    let mut sk = cad_sketch::Sketch::new();
    sk.add_circle(Vec2::new(0.0, 0.0), 10.0);
    sk.add_circle(Vec2::new(12.0, 0.0), 10.0);
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 3, "two crescents and the lens");
    let all: Vec<&cad_sketch::Profile> = profiles.iter().collect();
    let merged = cad_sketch::merge_profiles(&all, &tol);
    assert_eq!(merged.len(), 1);
    extrude(
        &merged[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(10.0),
        1,
        tol,
    )
    .unwrap()
}

/// Whether `p` is inside the closed mesh: the parity of a ray's hits on
/// its triangles (Möller–Trumbore), in a direction no triangle is edge-on
/// to. Independent of the exact surfaces (a canal surface trimmed at a
/// fold keeps its folded sheet in its parametrisation, which confuses a
/// projection-based classification).
fn mesh_inside(mesh: &cad_brep::tess::BodyMesh, p: Point3) -> bool {
    let dir = Vec3::new(0.3721, 0.6183, 0.6917).normalize();
    let mut hits = 0;
    for fm in &mesh.faces {
        for tri in fm.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                fm.positions[tri[0] as usize],
                fm.positions[tri[1] as usize],
                fm.positions[tri[2] as usize],
            );
            let (e1, e2) = (b - a, c - a);
            let h = dir.cross(e2);
            let det = e1.dot(h);
            if det.abs() < 1e-14 {
                continue;
            }
            let f = 1.0 / det;
            let s = p - a;
            let u = f * s.dot(h);
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = s.cross(e1);
            let v = f * dir.dot(q);
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = f * e2.dot(q);
            if t > 1e-9 {
                hits += 1;
            }
        }
    }
    hits % 2 == 1
}

/// Every face `feature` made faces away from the material at its
/// largest triangle: a step out along its normal is outside the body, a
/// step in is inside (on the tessellation, see [`mesh_inside`]).
fn assert_blend_faces_outward(b: &Body, feature: u32) {
    let mesh = tessellate(b, &fine());
    let mut checked = 0;
    for fm in &mesh.faces {
        let Some(fid) = fm.face else { continue };
        let f = &b.faces[fid];
        if f.name.feature != feature || fm.indices.len() < 3 {
            continue;
        }
        let tri = fm
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .max_by(|a, c| {
                let area = |t: &[u32; 3]| {
                    let (p, q, r) = (
                        fm.positions[t[0] as usize],
                        fm.positions[t[1] as usize],
                        fm.positions[t[2] as usize],
                    );
                    (q - p).cross(r - p).length()
                };
                area(a).total_cmp(&area(c))
            })
            .unwrap();
        let (p0, p1, p2) = (
            fm.positions[tri[0] as usize],
            fm.positions[tri[1] as usize],
            fm.positions[tri[2] as usize],
        );
        // On the surface itself (a chord of a convex face lies inside), at
        // the triangle's own parameters.
        let uv =
            (fm.uvs[tri[0] as usize] + fm.uvs[tri[1] as usize] + fm.uvs[tri[2] as usize]) / 3.0;
        let p = f.surface.eval(uv.x, uv.y);
        let n = b.face_normal_at(fid, uv);
        assert!(
            n.dot((p1 - p0).cross(p2 - p0)) > 0.0,
            "face {}: the mesh winds against the face normal",
            f.name
        );
        let step = 0.05;
        assert!(
            !mesh_inside(&mesh, p + n * step),
            "face {} is flipped (outward step is not outside)",
            f.name
        );
        assert!(
            mesh_inside(&mesh, p - n * step),
            "face {} is flipped (inward step is not inside)",
            f.name
        );
        checked += 1;
    }
    assert!(checked > 0, "no faces of feature {feature}");
}

/// FIL-15: the top outline (two convex arcs meeting at reflex corners
/// whose vertical edge is not blended) is rounded by the direct
/// construction with a mitre at each corner; it loses material and every
/// blend face faces outwards. The tool construction (no extension past a
/// reflex end: it notched the other lobe) agrees to the corner pieces.
#[test]
fn figure8_top_outline_fillet_removes_material_and_faces_outward() {
    let b = figure8();
    let v0 = volume(&b);
    let top = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.z - 10.0).abs() < 1e-9
    });
    assert_eq!(top.len(), 2, "two arcs: {:?}", b.counts());
    let opts = BlendOptions {
        tangent_chain: true,
        ..Default::default()
    };
    let (out, by_direct) = blend_with_path(&b, &top, Blend::Fillet(2.0), &opts, 9).unwrap();
    assert!(by_direct, "the mitre corners are built directly");
    let v1 = volume(&out);
    assert!(v1 < v0, "a convex edge loses material: {v0} -> {v1}");
    assert_blend_faces_outward(&out, 9);
    assert_pcurves(&out);
    // Two blend faces, one mitre edge per corner, the waist edges cut
    // back to the mitres.
    let blends = out
        .faces
        .iter()
        .filter(|(_, f)| f.name.feature == 9)
        .count();
    assert_eq!(blends, 2);
    let tool = blend_with_path(
        &b,
        &top,
        Blend::Fillet(2.0),
        &BlendOptions {
            tangent_chain: true,
            method: Method::Tool,
            ..Default::default()
        },
        9,
    )
    .unwrap()
    .0;
    let vt = volume(&tool);
    assert_blend_faces_outward(&tool, 9);
    // The tool construction stops at the corners (flat ends); the mitre
    // removes the corner pieces as well: a little less volume, within
    // the corner pieces' size.
    assert!(
        v1 < vt && vt - v1 < 0.05 * (v0 - vt),
        "{v0} -> {v1} (tool {vt})"
    );
}

/// FIL-15: a tangent chain across the seam a Combine left (a cylinder
/// split and joined again: one cylindrical face with a seam, its cap
/// edge one ring) rounds to the torus volume, outwards.
#[test]
fn a_chain_across_a_combine_seam_rounds_as_a_whole() {
    use crate::{BoolOp, boolean, split_by_plane};
    let tol = Tolerance::default();
    let c = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        20.0,
        1,
        tol,
    )
    .unwrap();
    let plane = cad_math::Plane {
        origin: Point3::ZERO,
        normal: Vec3::X,
    };
    let (above, below) = split_by_plane(&c, &plane, 2).unwrap();
    let u = boolean(&above, &below, BoolOp::Union, 3).unwrap();
    assert_eq!(u.faces.len(), 3);
    let top = edges_where(&u, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.z - 20.0).abs() < 1e-9
    });
    assert_eq!(top.len(), 1, "one ring");
    let r = 3.0;
    let out = blend_edges_with(&u, &top, Blend::Fillet(r), &direct(), 9).unwrap();
    assert_blend_faces_outward(&out, 9);
    let want = PI * 100.0 * 20.0 - removed_cap_ring(10.0, r);
    assert_close(
        volume(&out),
        want,
        1e-3,
        "split-and-joined cylinder cap round",
    );
}

/// The volume a round of radius `r` removes from the cap edge of a
/// cylinder of radius `big`: the wedge between the corner and the ball,
/// swept about the axis (Pappus, integrated numerically).
fn removed_cap_ring(big: f64, r: f64) -> f64 {
    // In the half plane (x radial, z axial) the wedge is the set of
    // points with x in [big − r, big], z in [h − r, h] outside the circle
    // about (big − r, h − r); its volume is 2π ∫ x dA.
    let n = 2000;
    let (cx, cz) = (big - r, 0.0);
    let mut sum = 0.0;
    let d = r / n as f64;
    for i in 0..n {
        for j in 0..n {
            let x = cx + (i as f64 + 0.5) * d;
            let z = cz + (j as f64 + 0.5) * d;
            if (x - cx).powi(2) + (z - cz).powi(2) > r * r {
                sum += x * d * d;
            }
        }
    }
    2.0 * PI * sum
}

/// FIL-15 at convex corners: the four top edges of two boxes joined side
/// by side (one box after the merge) rounded with the vertical edges
/// left alone: a mitre at each corner, the analytic volume
/// (`(1 − π/4) r² (P − 8r) + 4 r³ / 3` removed).
#[test]
fn top_edges_of_a_joined_box_are_mitred_at_the_corners() {
    use crate::{BoolOp, boolean};
    let tol = Tolerance::default();
    let a = box_body(Point3::ZERO, Point3::new(10.0, 10.0, 10.0), 1, tol).unwrap();
    let b = box_body(
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(30.0, 10.0, 10.0),
        2,
        tol,
    )
    .unwrap();
    let u = boolean(&a, &b, BoolOp::Union, 3).unwrap();
    assert_eq!(u.counts(), (8, 12, 6));
    let top = edges_where(&u, |_, p| (p.z - 10.0).abs() < 1e-9);
    assert_eq!(top.len(), 4);
    let r = 2.0;
    let (out, by_direct) = blend_with_path(&u, &top, Blend::Fillet(r), &direct(), 9).unwrap();
    assert!(by_direct);
    assert_blend_faces_outward(&out, 9);
    assert_pcurves(&out);
    // The straight runs (each edge less a corner cube at each end) and
    // the corner cubes less the eighth of a Steinmetz solid each.
    let removed = (1.0 - PI / 4.0) * r * r * (80.0 - 8.0 * r) + 4.0 * r * r * r / 3.0;
    assert_close(volume(&out), 3000.0 - removed, 1e-3, "mitred box top");
}

#[test]
fn figure8_waist_edges_fillet_adds_material_and_faces_outward() {
    let b = figure8();
    let v0 = volume(&b);
    let waist = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
            && (p.x - 6.0).abs() < 1e-6
    });
    assert_eq!(waist.len(), 2, "two vertical waist edges");
    for &e in &waist {
        let out = blend_edges_with(&b, &[e], Blend::Fillet(2.0), &direct(), 9).unwrap();
        let v1 = volume(&out);
        eprintln!("figure-8 waist edge: {v0} -> {v1}");
        assert!(v1 > v0, "a concave edge gains material: {v0} -> {v1}");
        assert_blend_faces_outward(&out, 9);
    }
}

// ----- FIL-14: fold-back, the crease and the dome ------------------------

/// The volume a round of radius `r` of the top edge of a body extruded
/// `h` high from the closed outline `outline` (counter-clockwise
/// polyline, finely sampled) removes: the union of the balls rolling
/// along the edge takes, above every cap point at distance `d < r` from
/// the outline, the height `r − sqrt(r² − (r − d)²)`; integrated on a
/// grid over the band inside the outline, with a cell index of the
/// outline's segments for the distance.
fn removed_by_rolling_ball(outline: &[Vec2], r: f64, cell: f64) -> f64 {
    removed_by_profile(outline, r, cell, &|d| {
        r - (r * r - (r - d) * (r - d)).sqrt()
    })
}

fn removed_by_profile(outline: &[Vec2], r: f64, cell: f64, depth: &dyn Fn(f64) -> f64) -> f64 {
    let n = outline.len();
    let segs: Vec<(Vec2, Vec2)> = (0..n).map(|i| (outline[i], outline[(i + 1) % n])).collect();
    let bin = r.max(1.0);
    let key = |p: Vec2| ((p.x / bin).floor() as i64, (p.y / bin).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = Default::default();
    for (i, (a, b)) in segs.iter().enumerate() {
        let (ka, kb) = (key(*a), key(*b));
        for x in ka.0.min(kb.0)..=ka.0.max(kb.0) {
            for y in ka.1.min(kb.1)..=ka.1.max(kb.1) {
                grid.entry((x, y)).or_default().push(i);
            }
        }
    }
    let (mut lo, mut hi) = (Vec2::splat(f64::INFINITY), Vec2::splat(f64::NEG_INFINITY));
    for p in outline {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let nx = ((hi.x - lo.x) / cell).ceil() as i64;
    let ny = ((hi.y - lo.y) / cell).ceil() as i64;
    let mut sum = 0.0;
    for ix in 0..nx {
        for iy in 0..ny {
            let p = Vec2::new(
                lo.x + (ix as f64 + 0.5) * cell,
                lo.y + (iy as f64 + 0.5) * cell,
            );
            // The nearest segment within r (the band only).
            let k = key(p);
            let mut best: Option<(f64, usize, f64)> = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(list) = grid.get(&(k.0 + dx, k.1 + dy)) else {
                        continue;
                    };
                    for &i in list {
                        let (a, b) = segs[i];
                        let ab = b - a;
                        let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                        let q = a + ab * t;
                        let d = p.distance(q);
                        if best.is_none_or(|(bd, _, _)| d < bd) {
                            best = Some((d, i, t));
                        }
                    }
                }
            }
            let Some((d, i, _)) = best else { continue };
            if d >= r {
                continue;
            }
            // Inside: on the left of the counter-clockwise outline.
            let (a, b) = segs[i];
            if (b - a).perp_dot(p - a) <= 0.0 {
                continue;
            }
            sum += depth(d) * cell * cell;
        }
    }
    sum
}

/// The blob's outline as a fine counter-clockwise polyline.
fn blob_outline(b: &Body, top: EdgeId) -> Vec<Vec2> {
    let e = &b.edges[top];
    let fine = TessTol {
        chord: 1e-4,
        angle: 0.5f64.to_radians(),
        max_len: 0.0,
    };
    let mut pts: Vec<Vec2> = e
        .curve
        .tessellate(e.interval, &fine)
        .into_iter()
        .map(|t| e.curve.eval(t).truncate())
        .collect();
    if pts.len() > 1 && pts[0].distance(*pts.last().unwrap()) < 1e-9 {
        pts.pop();
    }
    let area: f64 = pts
        .iter()
        .zip(pts.iter().cycle().skip(1))
        .map(|(a, b)| a.perp_dot(*b))
        .sum::<f64>()
        * 0.5;
    if area < 0.0 {
        pts.reverse();
    }
    pts
}

/// FIL-14: Janelle's blob rounded with radius 5 against a curvature
/// radius of 3.1: the edge is split at its two folds, the blend trimmed
/// at the creases; the result validates and loses the volume the union
/// of the rolling balls takes (a numerical integral), to 5e-3 of that.
#[test]
fn a_fold_back_round_is_trimmed_at_the_crease() {
    let (b, top) = blob();
    let v0 = volume(&b);
    let t = std::time::Instant::now();
    let (out, by_direct) = blend_with_path(&b, &[top], Blend::Fillet(5.0), &direct(), 9).unwrap();
    eprintln!("blob fillet 5: {:?}", t.elapsed());
    assert!(by_direct);
    assert_pcurves(&out);
    let v1 = volume(&out);
    let removed = removed_by_rolling_ball(&blob_outline(&b, top), 5.0, 0.05);
    eprintln!(
        "blob: {v0} -> {v1}: removed {} vs rolling ball {removed}",
        v0 - v1
    );
    assert_blend_faces_outward(&out, 9);
    assert_close(v0 - v1, removed, 5e-3, "the rolling ball's volume");
    // Three blend faces (the edge split at two folds), two creases.
    let blends = out
        .faces
        .iter()
        .filter(|(_, f)| f.name.feature == 9)
        .count();
    assert_eq!(blends, 3);
    for k in 0..2u64 {
        let name = cad_brep::TopoName::derived(
            9,
            "crease",
            &[b.edges[top].name, cad_brep::TopoName::new(0, k)],
        );
        assert!(out.edge_by_name(name).is_some(), "crease {k}");
    }
    // A radius below the curvature radius needs no fold.
    let (plain, _) = blend_with_path(&b, &[top], Blend::Fillet(2.0), &direct(), 9).unwrap();
    let removed = removed_by_rolling_ball(&blob_outline(&b, top), 2.0, 0.05);
    assert_close(v0 - volume(&plain), removed, 5e-3, "the plain round");
}

/// FIL-15 with a cap end on the same edge a mitre ends on: the plate's
/// four top edges (mitres on the vertical edges) and its bottom front
/// edge (capped by the end faces, which splits the front vertical edges
/// at their bottom before the top mitres split them at their top) in one
/// feature; the analytic volume.
#[test]
fn a_cap_and_a_mitre_on_one_vertical_edge() {
    let b = plate();
    let top = edges_where(&b, |_, p| (p.z - 10.0).abs() < 1e-9);
    let bottom_front = edges_where(&b, |e, p| {
        matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().x.abs() > 0.999)
            && p.z.abs() < 1e-9
            && p.y.abs() < 1e-9
    });
    assert_eq!((top.len(), bottom_front.len()), (4, 1));
    let picks: Vec<EdgeId> = top.iter().chain(bottom_front.iter()).copied().collect();
    let r = 2.0;
    let out = blend_edges_with(&b, &picks, Blend::Fillet(r), &BlendOptions::default(), 9).unwrap();
    assert_blend_faces_outward(&out, 9);
    let removed = (1.0 - PI / 4.0) * r * r * (260.0 - 8.0 * r)
        + 4.0 * r * r * r / 3.0
        + (1.0 - PI / 4.0) * r * r * 80.0;
    assert_close(
        volume(&out),
        40000.0 - removed,
        1e-3,
        "top ring and bottom front",
    );
}

/// FIL-14: a cylinder's cap edge rounded with the cylinder's own radius
/// gives a dome (the cap vanishes under a sphere); a smaller radius a
/// torus whatever its size; a larger one is refused with the reason and
/// the limit.
#[test]
fn a_cap_round_of_the_cylinders_radius_is_a_dome() {
    let tol = Tolerance::default();
    let c = cylinder_body(
        Frame::from_normal(Point3::ZERO, Vec3::Z),
        10.0,
        20.0,
        1,
        tol,
    )
    .unwrap();
    let cap = edges_where(&c, |e, p| {
        matches!(e.curve, Curve3::Circle(_)) && (p.z - 20.0).abs() < 1e-9
    });
    let dome =
        blend_edges_with(&c, &cap, Blend::Fillet(10.0), &BlendOptions::default(), 9).unwrap();
    assert_eq!(dome.faces.len(), 3, "bottom, side, dome");
    assert!(
        dome.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::Sphere(_)))
    );
    assert_close(
        volume(&dome),
        PI * 100.0 * 10.0 + 2.0 / 3.0 * PI * 1000.0,
        1e-3,
        "the dome",
    );
    // Deeper than half the radius: the tool construction gives up (its
    // section's circle crosses the axis); the direct one makes the torus.
    let deep = blend_edges_with(&c, &cap, Blend::Fillet(9.0), &BlendOptions::default(), 9).unwrap();
    assert!(
        deep.faces
            .iter()
            .any(|(_, f)| matches!(f.surface, Surface::Torus(_)))
    );
    assert_close(
        volume(&deep),
        PI * 100.0 * 20.0 - removed_cap_ring(10.0, 9.0),
        1e-3,
        "a deep cap round",
    );
    let err = blend_edges_with(&c, &cap, Blend::Fillet(11.0), &BlendOptions::default(), 9)
        .unwrap_err()
        .to_string();
    assert!(err.contains("does not fit"), "{err}");
    let about = estimate_in(&err);
    assert!((about - 10.0).abs() < 0.1, "{err}");
}

// ----- FIL-17: large fillets on a regular prism (face elimination) ------

/// A regular `n`-gon of side `side` (centred on the origin, a vertex on
/// `+x`) extruded `height` along `z`.
fn prism(n: usize, side: f64, height: f64) -> Body {
    let mut sk = cad_sketch::Sketch::new();
    let r = side / (2.0 * (PI / n as f64).sin());
    sk.add_polygon_free(Vec2::ZERO, r, n, 0.0).unwrap();
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1);
    extrude(
        &profiles[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(height),
        1,
        tol,
    )
    .unwrap()
}

/// The vertical edges of a regular prism, in no particular order, and
/// its top edges.
fn prism_edges(b: &Body, height: f64) -> (Vec<EdgeId>, Vec<EdgeId>) {
    let vertical = edges_where(b, |e, _| {
        matches!(e.curve, Curve3::Line(_)) && e.curve.tangent(0.0).z.abs() > 0.5
    });
    let top = edges_where(b, |e, p| {
        matches!(e.curve, Curve3::Line(_)) && (p.z - height).abs() < 1e-9
    });
    (vertical, top)
}

/// FIL-17: the vertical edges of hexagon, square and triangle prisms of
/// side 20 rounded with radii up to and past the inradius `a`: below it
/// the body validates and loses `n r² (tan(π/n) − π/n)` per unit height;
/// at `a` every side face is eliminated and the result is a cylinder of
/// radius `a` (three faces, the sides recorded as dissolved); above it
/// the fillet is refused in milliseconds naming both edges, the face and
/// the limit `a`, by every construction.
#[test]
fn large_fillets_on_regular_prisms_up_to_the_full_round() {
    let (side, height) = (20.0, 30.0);
    for n in [6usize, 4, 3] {
        let b = prism(n, side, height);
        let nf = n as f64;
        let a = side / (2.0 * (PI / nf).tan());
        let area = nf * side * side / (4.0 * (PI / nf).tan());
        let (vertical, _) = prism_edges(&b, height);
        assert_eq!(vertical.len(), n);
        let opts = BlendOptions {
            tangent_chain: true,
            ..Default::default()
        };
        for f in [0.25, 0.5, 0.9, 0.99] {
            let r = a * f;
            let (out, _) = blend_with_path(&b, &vertical, Blend::Fillet(r), &opts, 9).unwrap();
            let want = height * (area - nf * r * r * ((PI / nf).tan() - PI / nf));
            assert_close(volume(&out), want, 1e-3, &format!("{n}-gon r {r}"));
            assert_eq!(out.faces.len(), 2 + 2 * n, "{n}-gon r {r}");
        }
        // The full round.
        let t = std::time::Instant::now();
        let (out, by_direct) = blend_with_path(&b, &vertical, Blend::Fillet(a), &opts, 9).unwrap();
        assert!(by_direct, "{n}-gon: the faces are eliminated directly");
        assert!(t.elapsed().as_millis() < 500, "{n}-gon: {:?}", t.elapsed());
        assert_close(
            volume(&out),
            PI * a * a * height,
            1e-3,
            &format!("{n}-gon full round"),
        );
        assert_eq!(
            out.faces.len(),
            3,
            "{n}-gon: a cylinder, {:?}",
            out.counts()
        );
        let cylinders = out
            .faces
            .iter()
            .filter(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
            .count();
        assert_eq!(cylinders, 1, "{n}-gon");
        let sides: Vec<cad_brep::TopoName> = b
            .faces
            .iter()
            .filter(|(_, f)| matches!(f.surface, Surface::Plane(p) if p.frame.z.z.abs() < 0.5))
            .map(|(_, f)| f.name)
            .collect();
        assert_eq!(sides.len(), n);
        for s in &sides {
            assert!(
                out.dissolved.iter().any(|(old, _)| old == s),
                "{n}-gon: side {s} is recorded as dissolved: {:?}",
                out.dissolved
            );
        }
        assert_pcurves(&out);
        // Past the inradius: refused at once with the limit.
        for f in [1.01, 1.2, 2.0] {
            let r = a * f;
            for method in [Method::Auto, Method::Direct, Method::Tool] {
                let opts = BlendOptions {
                    tangent_chain: true,
                    method,
                    ..Default::default()
                };
                let t = std::time::Instant::now();
                let err = blend_with_path(&b, &vertical, Blend::Fillet(r), &opts, 9)
                    .unwrap_err()
                    .to_string();
                assert!(
                    t.elapsed().as_millis() < 200,
                    "{n}-gon r {r}: {:?}",
                    t.elapsed()
                );
                assert!(err.contains("meets the fillet of edge"), "{err}");
                assert!(err.contains("on face"), "{err}");
                let limit = estimate_in(&err);
                assert!(
                    (limit - a).abs() <= 0.01 * a,
                    "{n}-gon r {r}: limit {limit} vs {a}"
                );
            }
        }
    }
}

/// FIL-17: the top edges of the same prisms round below the inradius
/// with a mitre at every corner, the volume falling with the radius; at
/// and above it they are refused at once (the top face would vanish),
/// never handed to the tool construction, whose union of touching tools
/// took minutes.
#[test]
fn top_edges_of_regular_prisms_round_below_the_inradius_and_refuse_above() {
    let (side, height) = (20.0, 30.0);
    for n in [6usize, 4, 3] {
        let b = prism(n, side, height);
        let a = side / (2.0 * (PI / n as f64).tan());
        let (_, top) = prism_edges(&b, height);
        assert_eq!(top.len(), n);
        let opts = BlendOptions {
            tangent_chain: true,
            ..Default::default()
        };
        let mut last = volume(&b);
        for f in [0.25, 0.5, 0.9, 0.99] {
            let r = a * f;
            let (out, by_direct) = blend_with_path(&b, &top, Blend::Fillet(r), &opts, 9).unwrap();
            assert!(by_direct, "{n}-gon top r {r}");
            let v = volume(&out);
            assert!(v < last, "{n}-gon top r {r}: {last} -> {v}");
            last = v;
            assert_eq!(out.faces.len(), 2 + 2 * n, "{n}-gon top r {r}");
        }
        for f in [1.0, 1.01, 1.5] {
            let r = a * f;
            let t = std::time::Instant::now();
            let err = blend_with_path(&b, &top, Blend::Fillet(r), &opts, 9)
                .unwrap_err()
                .to_string();
            assert!(
                t.elapsed().as_millis() < 300,
                "{n}-gon top r {r}: {:?}",
                t.elapsed()
            );
            assert!(err.contains("does not fit"), "{err}");
            assert!(err.contains("about"), "{err}");
        }
    }
}

/// FIL-17: on a planar strip between two straight edges rounded with one
/// radius, contacts that cross mean the ball of each round protrudes
/// through the other corner's far face (both happen at `r = L tan(θ/2) /
/// 2` for a side of length `L` between corners of angle `θ`), so the
/// refusal is right whatever the rest of the outline: a stretched
/// pentagon's short side (20 long, corners of 120°) takes rounds up to
/// 17.32 on its two vertical edges and refuses 18 naming that limit.
#[test]
fn a_short_side_between_two_rounds_is_refused_at_the_radius_where_they_meet() {
    let mut sk = cad_sketch::Sketch::new();
    sk.add_polyline(
        &[
            Vec2::new(-10.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(25.0, 15.0 * 3f64.sqrt()),
            Vec2::new(-25.0, 15.0 * 3f64.sqrt()),
        ],
        true,
    );
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1);
    let b = extrude(
        &profiles[0],
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(30.0),
        1,
        tol,
    )
    .unwrap();
    let short = edges_where(&b, |e, p| {
        matches!(e.curve, Curve3::Line(_)) && e.curve.tangent(0.0).z.abs() > 0.5 && p.y.abs() < 1e-9
    });
    assert_eq!(short.len(), 2);
    let limit = 20.0 * (60f64).to_radians().tan() / 2.0;
    let opts = BlendOptions {
        tangent_chain: true,
        ..Default::default()
    };
    let v0 = volume(&b);
    for r in [5.0, 15.0, limit * 0.99] {
        let (out, _) = blend_with_path(&b, &short, Blend::Fillet(r), &opts, 9).unwrap();
        let removed = 2.0 * r * r * ((30f64).to_radians().tan() - PI / 6.0) * 30.0;
        assert_close(volume(&out), v0 - removed, 1e-3, &format!("r {r}"));
    }
    let err = blend_with_path(&b, &short, Blend::Fillet(18.0), &opts, 9)
        .unwrap_err()
        .to_string();
    assert!(err.contains("meets the fillet of edge"), "{err}");
    let about = estimate_in(&err);
    assert!(
        (about - limit).abs() <= 0.01 * limit,
        "{about} vs {limit}: {err}"
    );
}

// ----- FIL-16: a figure-8 drawn as one self-crossing closed spline ------

/// Janelle's figure-8 of 2026-10-11: one closed fit point spline that
/// crosses itself at the origin. The crossing splits it into two lobes,
/// two profiles, extruded as two bodies that touch along the vertical
/// line at the crossing; each lobe's top outline is two spline edges
/// meeting at a corner at the crossing, where a vertical edge between
/// the lobe's two wall faces starts.
fn figure8_spline() -> Vec<Body> {
    let mut sk = cad_sketch::Sketch::new();
    sk.add_spline_fit(
        &[
            Vec2::new(-20.0, 0.0),
            Vec2::new(-12.0, 8.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(12.0, -8.0),
            Vec2::new(20.0, 0.0),
            Vec2::new(12.0, 8.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(-12.0, -8.0),
        ],
        true,
        3,
    )
    .unwrap();
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 2, "two lobes");
    let all: Vec<&cad_sketch::Profile> = profiles.iter().collect();
    let merged = cad_sketch::merge_profiles(&all, &tol);
    assert_eq!(merged.len(), 2, "the lobes share no piece: two bodies");
    merged
        .iter()
        .map(|p| {
            extrude(
                p,
                &Frame::from_normal(Point3::ZERO, Vec3::Z),
                &ExtrudeParams::distance(10.0),
                1,
                tol,
            )
            .unwrap()
        })
        .collect()
}

/// FIL-16: each lobe is a valid body of two wall faces whose top outline
/// (two spline edges with a corner at the crossing) is rounded with a
/// mitre at the crossing: material lost, every blend face facing away
/// from the material, names the same on a second build, and a fillet on
/// one lobe leaves the other body alone.
#[test]
fn figure8_spline_lobes_are_two_bodies_rounded_on_their_own_sides() {
    let lobes = figure8_spline();
    let opts = BlendOptions {
        tangent_chain: true,
        ..Default::default()
    };
    for (i, b) in lobes.iter().enumerate() {
        assert_eq!(b.counts(), (4, 6, 4), "lobe {i}: {:?}", b.counts());
        assert!(validate(b).is_empty(), "lobe {i}: {:?}", validate(b));
        // The crossing is a vertex of the body: a vertical edge between the
        // two wall faces runs through it.
        let at_crossing = edges_where(b, |_, p| p.x.abs() < 1e-6 && p.y.abs() < 1e-6);
        assert_eq!(at_crossing.len(), 1, "lobe {i}");
        assert_eq!(b.edge_faces(at_crossing[0]).len(), 2);
        let v0 = volume(b);
        let top = edges_where(b, |e, p| {
            matches!(e.curve, Curve3::BSpline(_)) && (p.z - 10.0).abs() < 1e-9
        });
        assert_eq!(top.len(), 2, "lobe {i}");
        let chains = crate::blend::blend_chains(b, &top, true);
        assert_eq!(chains.len(), 1, "lobe {i}: one chain, {chains:?}");
        assert!(!chains[0].closed, "lobe {i}: the chain ends at the corner");
        let (out, by_direct) = blend_with_path(b, &top, Blend::Fillet(2.0), &opts, 9).unwrap();
        assert!(by_direct, "lobe {i}");
        let v1 = volume(&out);
        assert!(v1 < v0 - 10.0, "lobe {i}: {v0} -> {v1}");
        assert_blend_faces_outward(&out, 9);
        assert_pcurves(&out);
        let blends: Vec<cad_brep::TopoName> = out
            .faces
            .iter()
            .filter(|(_, f)| f.name.feature == 9)
            .map(|(_, f)| f.name)
            .collect();
        assert_eq!(blends.len(), 2, "lobe {i}: a blend face per top edge");
        let mitres = out
            .edges
            .iter()
            .filter(|(id, e)| {
                let fs = out.edge_faces(*id);
                e.name.feature == 9
                    && fs.len() == 2
                    && fs.iter().all(|f| out.faces[*f].name.feature == 9)
            })
            .count();
        assert_eq!(mitres, 2, "lobe {i}: the junction and the mitre");
        // The same names on a second build.
        let again = blend_with_path(b, &top, Blend::Fillet(2.0), &opts, 9)
            .unwrap()
            .0;
        assert_eq!(face_names(&again), face_names(&out), "lobe {i}");
    }
    // A fillet on one lobe is a change to that body only.
    let other = lobes[1].clone();
    let top = edges_where(&lobes[0], |e, p| {
        matches!(e.curve, Curve3::BSpline(_)) && (p.z - 10.0).abs() < 1e-9
    });
    let _ = blend_with_path(&lobes[0], &top, Blend::Fillet(2.0), &opts, 9).unwrap();
    assert_eq!(other, lobes[1]);
}

/// The body the figure-8 made before the crossing was split (one loop
/// that overlaps itself, its top edge a ring whose material changes side
/// at the crossing, which no local test of the faces can see) is never
/// built: the extrude refuses a profile whose outline crosses itself.
#[test]
fn a_self_crossing_profile_is_not_extruded() {
    use cad_sketch::{EntityId, Profile, ProfileSegment};
    let mut sk = cad_sketch::Sketch::new();
    sk.add_spline_fit(
        &[
            Vec2::new(-20.0, 0.0),
            Vec2::new(-12.0, 8.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(12.0, -8.0),
            Vec2::new(20.0, 0.0),
            Vec2::new(12.0, 8.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(-12.0, -8.0),
        ],
        true,
        3,
    )
    .unwrap();
    let id = sk.curves().next().unwrap();
    let g = sk.curve(id).unwrap();
    let seg = ProfileSegment {
        entity: EntityId(id.0),
        curve: g.curve,
        interval: g.interval,
        reversed: false,
    };
    let profile = Profile::from_loops(vec![seg], vec![], &TessTol::default());
    let err = extrude(
        &profile,
        &Frame::from_normal(Point3::ZERO, Vec3::Z),
        &ExtrudeParams::distance(10.0),
        1,
        Tolerance::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("crosses itself"), "{err}");
}
