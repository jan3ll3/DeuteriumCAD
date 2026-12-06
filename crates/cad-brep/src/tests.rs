use crate::classify::{PointClass, classify_point};
use crate::primitives::{box_body, cylinder_body};
use crate::props::mass_props;
use crate::tess::tessellate_with_cache;
use crate::validate::{euler_characteristic, validate};
use crate::{Body, TopoName};
use cad_geom::TessTol;
use cad_math::{Frame, Plane, Tolerance, Transform, Vec3};
use std::f64::consts::PI;

fn tol() -> Tolerance {
    Tolerance::default()
}

#[test]
fn box_is_valid_and_measures_correctly() {
    let b = box_body(Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 3.0, 4.0), 1, tol()).unwrap();
    assert_eq!(b.counts(), (8, 12, 6));
    let issues = validate(&b);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(euler_characteristic(&b), (2, 1));
    let (mesh, cache) = tessellate_with_cache(&b, &TessTol::default());
    assert_eq!(mesh.triangle_count(), 12);
    let mp = mass_props(&mesh);
    assert!((mp.volume - 24.0).abs() < 1e-9, "volume {}", mp.volume);
    assert!((mp.area - 2.0 * (6.0 + 8.0 + 12.0)).abs() < 1e-9);
    assert!(mp.centroid.distance(Vec3::new(1.0, 1.5, 2.0)) < 1e-9);
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(1.0, 1.0, 1.0)),
        PointClass::Inside
    );
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(3.0, 1.0, 1.0)),
        PointClass::Outside
    );
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(2.0, 1.0, 1.0)),
        PointClass::OnBoundary
    );
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(-0.5, -0.5, -0.5)),
        PointClass::Outside
    );
    // Every edge is shared by exactly two faces with opposite senses.
    for (_, e) in b.edges.iter() {
        assert_eq!(e.coedges.len(), 2);
    }
    // Face normals point outward: centroid-to-face-centre dot normal > 0.
    for (fid, f) in b.faces.iter() {
        let c = b
            .face_vertices(fid)
            .iter()
            .map(|&v| b.vertices[v].point)
            .fold(Vec3::ZERO, |a, p| a + p)
            / 4.0;
        let (u, v) = f.surface.closest_point(c);
        let n = b.face_normal_at(fid, cad_math::Vec2::new(u, v));
        assert!((c - mp.centroid).dot(n) > 0.0);
    }
}

#[test]
fn cylinder_is_valid_and_measures_correctly() {
    let r = 1.5;
    let h = 4.0;
    let b = cylinder_body(Frame::IDENTITY, r, h, 2, tol()).unwrap();
    let issues = validate(&b);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(b.counts(), (2, 3, 3));
    assert_eq!(euler_characteristic(&b), (2, 1));
    let (mesh, cache) = tessellate_with_cache(
        &b,
        &TessTol {
            chord: 0.001,
            angle: 2f64.to_radians(),
            max_len: 0.0,
        },
    );
    let mp = mass_props(&mesh);
    let exact_v = PI * r * r * h;
    let exact_a = 2.0 * PI * r * h + 2.0 * PI * r * r;
    assert!(
        (mp.volume - exact_v).abs() / exact_v < 2e-3,
        "volume {} vs {}",
        mp.volume,
        exact_v
    );
    assert!(
        (mp.area - exact_a).abs() / exact_a < 2e-3,
        "area {} vs {}",
        mp.area,
        exact_a
    );
    assert!(mp.centroid.distance(Vec3::new(0.0, 0.0, h / 2.0)) < 1e-3);
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(0.5, 0.2, 1.0)),
        PointClass::Inside
    );
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(1.6, 0.0, 1.0)),
        PointClass::Outside
    );
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(0.0, 0.0, 5.0)),
        PointClass::Outside
    );
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(r, 0.0, 1.0)),
        PointClass::OnBoundary
    );
    assert_eq!(
        classify_point(&b, &cache, Vec3::new(0.3, 0.3, h)),
        PointClass::OnBoundary
    );
    // Watertight: every edge polyline point appears in both adjacent face meshes.
    for ep in &mesh.edges {
        let faces = b.edge_faces(ep.edge);
        for p in &ep.points {
            for f in faces.iter() {
                let fm = mesh.faces.iter().find(|m| m.face == Some(*f)).unwrap();
                assert!(
                    fm.positions.iter().any(|q| q.distance(*p) < 1e-9),
                    "edge point missing from face mesh"
                );
            }
        }
    }
}

#[test]
fn mirror_and_scale_keep_validity() {
    let mut b = cylinder_body(
        Frame::from_normal(Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 1.0, 1.0)),
        1.0,
        2.0,
        3,
        tol(),
    )
    .unwrap();
    let before = mass_props(&tessellate_with_cache(&b, &TessTol::fine()).0);
    b.transform(&Transform::mirror(&Plane::new(
        Vec3::ZERO,
        Vec3::new(1.0, 0.3, 0.0),
    )));
    let issues = validate(&b);
    assert!(issues.is_empty(), "{issues:?}");
    let after = mass_props(&tessellate_with_cache(&b, &TessTol::fine()).0);
    assert!(
        (after.volume - before.volume).abs() < 1e-6 * before.volume.abs() + 1e-6,
        "{} vs {}",
        after.volume,
        before.volume
    );
    assert!(after.volume > 0.0);
    let mut bx = box_body(Vec3::ZERO, Vec3::ONE, 4, tol()).unwrap();
    bx.transform(&(Transform::rotation(Vec3::new(1.0, 1.0, 0.0), 0.7) * Transform::scale(2.0)));
    assert!(validate(&bx).is_empty());
    let mp = mass_props(&tessellate_with_cache(&bx, &TessTol::default()).0);
    assert!((mp.volume - 8.0).abs() < 1e-9);
}

#[test]
fn split_edge_keeps_validity() {
    let mut b = box_body(Vec3::ZERO, Vec3::ONE, 5, tol()).unwrap();
    let e = b.edges.ids()[0];
    let (v, e2) = b.split_edge(e, 0.5, TopoName::new(9, 1), TopoName::new(9, 2));
    assert_eq!(b.counts(), (9, 13, 6));
    assert!(validate(&b).is_empty(), "{:?}", validate(&b));
    assert_eq!(b.edges[e].end, v);
    assert_eq!(b.edges[e2].start, v);
    assert_eq!(b.edges[e2].coedges.len(), 2);
    let mp = mass_props(&tessellate_with_cache(&b, &TessTol::default()).0);
    assert!((mp.volume - 1.0).abs() < 1e-9);
}

#[test]
fn absorb_and_reverse() {
    let mut a = box_body(Vec3::ZERO, Vec3::ONE, 6, tol()).unwrap();
    let c = cylinder_body(
        Frame::from_normal(Vec3::new(5.0, 0.0, 0.0), Vec3::Z),
        1.0,
        1.0,
        7,
        tol(),
    )
    .unwrap();
    let map = a.absorb(c);
    assert_eq!(map.len(), 3);
    assert_eq!(a.faces.len(), 9);
    assert!(validate(&a).is_empty());
    let mut inv = box_body(Vec3::ZERO, Vec3::ONE, 8, tol()).unwrap();
    inv.reverse_all();
    assert!(validate(&inv).is_empty());
    let mp = mass_props(&tessellate_with_cache(&inv, &TessTol::default()).0);
    assert!((mp.volume + 1.0).abs() < 1e-9);
    let empty = Body::new();
    assert!(empty.is_empty());
}

/// A face whose loop closes 2e-6 mm off its start in 3D (a loose
/// exporter) and at its start in parameter space to a rounding error, with
/// the long side made of nearly collinear points: the closing point and the
/// start stayed two vertices a rounding error apart, and the constraint
/// between them could leave the triangles at that corner outside the face
/// (a customer STEP part lost 6 % of a face's area that way).
#[test]
fn a_loop_closing_a_rounding_error_from_its_start_tessellates_whole() {
    use cad_geom::pcurve::linear_uv;
    use cad_geom::{Curve3, Line3, NurbsSurface, Surface};
    use cad_math::{DVec4, Interval, Point3, Vec2};
    // A flat sheet S(u, v) = (u, 10 v, 0) as a quintic-by-linear B-spline.
    let (u0, u1) = (41.4245738766, 100.602536557);
    let mut ctrl = Vec::new();
    for i in 0..6 {
        let x = u0 + (u1 - u0) * i as f64 / 5.0;
        for y in [0.0, 10.0] {
            ctrl.push(DVec4::new(x, y, 0.0, 1.0));
        }
    }
    let knots_u = [vec![u0; 6], vec![u1; 6]].concat();
    let sheet = NurbsSurface::new(5, 1, knots_u, vec![0.0, 0.0, 1.0, 1.0], 6, 2, ctrl).unwrap();
    let at = |uv: Vec2| Point3::new(uv.x, 10.0 * uv.y, 0.0);
    // The loop in parameter space, as read from the file: the bottom and
    // top rows a few rounding errors off straight, the last point a
    // rounding error from the first.
    let (lo, hi) = (0.1875, 0.916666666666666);
    let ring = [
        Vec2::new(u1, lo - 6e-15),
        Vec2::new(90.7391757815747, lo - 9e-15),
        Vec2::new(80.8836907424872, lo - 7e-15),
        Vec2::new(71.0281715991868, lo - 6e-15),
        Vec2::new(61.1726635845639, lo - 8e-15),
        Vec2::new(51.3171997393014, lo - 6e-15),
        Vec2::new(u0, lo - 7e-15),
        Vec2::new(u0, hi - 3e-15),
        Vec2::new(56.2190645466999, hi - 9e-15),
        Vec2::new(71.0135552168, hi - 4e-15),
        Vec2::new(85.8080458869, hi - 4e-15),
        Vec2::new(u1, hi - 4e-15),
        Vec2::new(u1, lo - 8e-15),
    ];
    let mut b = Body {
        tol: tol(),
        ..Default::default()
    };
    let mut points: Vec<Point3> = ring.iter().map(|&uv| at(uv)).collect();
    // The closing point misses the start in 3D.
    *points.last_mut().unwrap() += Vec3::new(0.0, 0.0, 2e-6);
    let vs: Vec<_> = points
        .iter()
        .map(|&p| b.add_vertex(p, TopoName::new(0, 0)))
        .collect();
    let face = b.add_face(Surface::BSpline(sheet), true, TopoName::new(0, 1));
    let lp = b.add_loop(face, true);
    for k in 0..ring.len() - 1 {
        let (pa, pb) = (points[k], points[k + 1]);
        let len = pa.distance(pb);
        let line = Curve3::Line(Line3 {
            origin: pa,
            dir: (pb - pa) / len,
        });
        let iv = Interval::new(0.0, len);
        let e = b.add_edge(line, iv, vs[k], vs[k + 1], TopoName::new(0, 2 + k as u64));
        b.add_coedge(lp, e, true, linear_uv(ring[k], ring[k + 1], iv));
    }
    b.add_shell(vec![face], false);
    let (mesh, _) = tessellate_with_cache(&b, &TessTol::default());
    let area: f64 = mesh.faces[0]
        .indices
        .chunks(3)
        .map(|t| {
            let p = |i: u32| mesh.faces[0].positions[i as usize];
            0.5 * (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).length()
        })
        .sum();
    let exact = (u1 - u0) * 10.0 * (hi - lo);
    assert!(
        (area - exact).abs() < 1e-6 * exact,
        "area {area}, exact {exact}"
    );
}

/// The face of `b` whose vertices all satisfy `on`.
fn face_where(b: &Body, on: impl Fn(Vec3) -> bool) -> crate::FaceId {
    b.faces
        .ids()
        .into_iter()
        .find(|&f| b.face_vertices(f).iter().all(|&v| on(b.vertices[v].point)))
        .expect("no such face")
}

#[test]
fn geometry_checks_pass_real_solids() {
    use crate::validate::{geometry_issues, validate_solid};
    let cube = box_body(Vec3::ZERO, Vec3::ONE, 1, tol()).unwrap();
    assert_eq!(validate_solid(&cube), vec![]);
    let frame = Frame::from_normal(Vec3::ZERO, Vec3::Z);
    let cyl = cylinder_body(frame, 2.0, 3.0, 2, tol()).unwrap();
    assert_eq!(validate_solid(&cyl), vec![]);
    // Lumps apart in one body.
    let mut lumps = box_body(
        Vec3::new(-5.0, 0.0, 0.0),
        Vec3::new(-4.0, 1.0, 1.0),
        3,
        tol(),
    )
    .unwrap();
    lumps.absorb(cyl.clone());
    assert_eq!(validate_solid(&lumps), vec![]);
    // A box with a void: an inner box turned inward.
    let mut hollow = box_body(Vec3::ZERO, Vec3::splat(4.0), 5, tol()).unwrap();
    let mut void = box_body(Vec3::ONE, Vec3::splat(3.0), 6, tol()).unwrap();
    void.reverse_all();
    hollow.absorb(void);
    let mesh = tessellate_with_cache(&hollow, &TessTol::default()).0;
    assert!((mass_props(&mesh).volume - 56.0).abs() < 1e-9);
    assert_eq!(geometry_issues(&hollow, &mesh), vec![]);
    assert_eq!(validate(&hollow), vec![]);
}

#[test]
fn an_inside_out_solid_is_flagged() {
    use crate::validate::{ValidationIssue, validate_solid};
    let mut b = box_body(Vec3::ZERO, Vec3::new(2.0, 3.0, 4.0), 1, tol()).unwrap();
    b.reverse_all();
    // The topology is consistent: only the geometry tells.
    assert_eq!(validate(&b), vec![]);
    let issues = validate_solid(&b);
    assert_eq!(issues.len(), 1, "{issues:?}");
    let ValidationIssue::InsideOut { volume } = issues[0] else {
        panic!("{issues:?}");
    };
    assert!((volume + 24.0).abs() < 1e-9, "{volume}");
    assert!(issues[0].is_geometric());
    let text = issues[0].message(&b);
    assert!(text.contains("inside out"), "{text}");
}

#[test]
fn a_face_turned_over_is_flagged() {
    use crate::validate::{ValidationIssue, validate_solid};
    let mut b = box_body(Vec3::ZERO, Vec3::ONE, 1, tol()).unwrap();
    let top = face_where(&b, |p| p.z == 1.0);
    // The surface's sense flipped, the loops left alone: every edge is
    // still used once each way, so the topology checks cannot see it.
    b.faces[top].same_sense = !b.faces[top].same_sense;
    assert_eq!(validate(&b), vec![]);
    let issues = validate_solid(&b);
    assert!(
        issues.contains(&ValidationIssue::FacePointsInward(top)),
        "{issues:?}"
    );
    // The other faces are fine.
    assert!(
        !issues
            .iter()
            .any(|i| matches!(i, ValidationIssue::FacePointsInward(f) if *f != top)),
        "{issues:?}"
    );
    let name = b.faces[top].name;
    let text = ValidationIssue::FacePointsInward(top).message(&b);
    assert!(
        text.contains(&format!("face {}:{}", name.feature, name.tag)),
        "{text}"
    );
}

#[test]
fn a_solid_overlapping_itself_is_flagged() {
    use crate::validate::{ValidationIssue, validate_solid};
    // Two boxes in one body, the second covering a whole side of the first:
    // just outside that side is inside the second box.
    let mut b = box_body(Vec3::ZERO, Vec3::splat(2.0), 1, tol()).unwrap();
    b.absorb(box_body(Vec3::new(1.0, -1.0, -1.0), Vec3::splat(3.0), 2, tol()).unwrap());
    assert_eq!(validate(&b), vec![]);
    let issues = validate_solid(&b);
    let side = face_where(&b, |p| {
        p.x == 2.0 && (0.0..=2.0).contains(&p.y) && (0.0..=2.0).contains(&p.z)
    });
    assert!(
        issues.contains(&ValidationIssue::FacePointsInward(side)),
        "{issues:?}"
    );
}

#[test]
fn the_centroid_must_lie_in_the_box() {
    use crate::validate::{ValidationIssue, geometry_issues};
    // A thin box far up the Z axis with its bottom turned over: the volume
    // stays positive, but its centroid falls far below the box.
    let mut b = box_body(
        Vec3::new(0.0, 0.0, 100.0),
        Vec3::new(1.0, 1.0, 101.0),
        1,
        tol(),
    )
    .unwrap();
    let bottom = face_where(&b, |p| p.z == 100.0);
    b.faces[bottom].same_sense = !b.faces[bottom].same_sense;
    let mesh = tessellate_with_cache(&b, &TessTol::default()).0;
    let mp = mass_props(&mesh);
    assert!(mp.volume > 0.0 && mp.centroid.z < 90.0, "{mp:?}");
    let issues = geometry_issues(&b, &mesh);
    assert!(
        issues.iter().any(
            |i| matches!(i, ValidationIssue::CentroidOutsideBox { distance } if *distance > 1.0)
        ),
        "{issues:?}"
    );
    assert!(
        issues.contains(&ValidationIssue::FacePointsInward(bottom)),
        "{issues:?}"
    );
}

#[test]
fn sheets_and_empty_bodies_have_no_geometry_checks() {
    use crate::validate::{geometry_issues, is_closed_solid, validate_solid};
    let mut b = box_body(Vec3::ZERO, Vec3::ONE, 1, tol()).unwrap();
    b.reverse_all();
    for (_, s) in b.shells.iter_mut() {
        s.closed = false;
    }
    assert!(!is_closed_solid(&b));
    let mesh = tessellate_with_cache(&b, &TessTol::default()).0;
    assert_eq!(geometry_issues(&b, &mesh), vec![]);
    let empty = Body::new();
    assert!(!is_closed_solid(&empty));
    assert_eq!(validate_solid(&empty), vec![]);
}
