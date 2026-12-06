//! Construction planes, axes and points on a parametric box: they follow
//! the box when its size changes.

use crate::*;
use cad_brep::Body;
use cad_math::{Point3, Vec3};

fn face_at(b: &Body, p: Point3) -> cad_brep::TopoName {
    b.faces
        .iter()
        .find(|(_, f)| f.surface.distance(p) < 1e-9 && f.surface.normal(0.0, 0.0).length() > 0.0)
        .map(|(_, f)| f.name)
        .unwrap()
}

fn vertex_at(b: &Body, p: Point3) -> cad_brep::TopoName {
    b.vertices
        .iter()
        .find(|(_, v)| v.point.distance(p) < 1e-9)
        .map(|(_, v)| v.name)
        .unwrap()
}

fn edge_at(b: &Body, p: Point3) -> cad_brep::TopoName {
    b.edges
        .iter()
        .min_by(|(_, x), (_, y)| {
            let d = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(p);
            d(x).total_cmp(&d(y))
        })
        .map(|(_, e)| e.name)
        .unwrap()
}

#[test]
fn construction_geometry_follows_a_parametric_box() {
    let mut doc = Document::new("test");
    doc.set_parameter("w", "20 mm").unwrap();
    let bx = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["w".into(), "10".into(), "6".into()],
    });
    doc.regenerate();
    let id = BodyId::new(bx, 0);
    let body = doc.body(id).unwrap().clone();
    let r = BodyRef(id);
    let face = |p| GeomRef::Face {
        body: r,
        name: face_at(&body, p),
    };
    let left = face(Point3::new(0.0, 5.0, 3.0));
    let right = face(Point3::new(20.0, 5.0, 3.0));
    let top = face(Point3::new(10.0, 5.0, 6.0));
    let mid = doc.add_plane(PlaneFeature::Midplane {
        a: left.clone(),
        b: right.clone(),
    });
    let axis = doc.add_axis(AxisFeature::TwoPlanes {
        a: GeomRef::Construction(mid),
        b: top.clone(),
    });
    let corner = doc.add_point(PointFeature::ThreePlanes {
        planes: [right.clone(), top.clone(), GeomRef::Plane(PlaneRef::ZX)],
    });
    let v = |p| GeomRef::Vertex {
        body: r,
        name: vertex_at(&body, p),
    };
    let slant = doc.add_plane(PlaneFeature::ThreePoints {
        points: [
            v(Point3::ZERO),
            v(Point3::new(20.0, 0.0, 0.0)),
            v(Point3::new(0.0, 10.0, 6.0)),
        ],
    });
    let along = doc.add_point(PointFeature::AlongPath {
        path: GeomRef::Edge {
            body: r,
            name: edge_at(&body, Point3::new(10.0, 0.0, 0.0)),
        },
        distance: "0.25".into(),
        proportional: true,
    });
    let normal = doc.add_axis(AxisFeature::NormalToFace {
        face: top.clone(),
        at: GeomRef::Construction(along),
    });
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    let check = |doc: &Document, w: f64| {
        let m = doc.plane_of(mid).unwrap();
        assert!((m.origin.x - w / 2.0).abs() < 1e-9 && m.z.cross(Vec3::X).length() < 1e-12);
        let [a, b] = doc.axis_of(axis).unwrap();
        assert!((a.x - w / 2.0).abs() < 1e-9 && (a.z - 6.0).abs() < 1e-9);
        assert!((b - a).normalize().cross(Vec3::Y).length() < 1e-9);
        let c = doc.point_of(corner).unwrap();
        assert!(c.distance(Point3::new(w, 0.0, 6.0)) < 1e-9, "{c:?}");
        let s = doc.plane_of(slant).unwrap();
        assert!(s.z.dot(Point3::new(w, 10.0, 6.0) - s.origin).abs() < 1e-9);
        let p = doc.point_of(along).unwrap();
        let [n0, n1] = doc.axis_of(normal).unwrap();
        // Whichever way the edge runs, the point is a quarter along it.
        assert!(
            (p.x - w / 4.0).abs() < 1e-9 || (p.x - 3.0 * w / 4.0).abs() < 1e-9,
            "{p:?}"
        );
        assert!((n1 - n0).normalize().cross(Vec3::Z).length() < 1e-9);
        assert!(((n0 - p).cross(Vec3::Z)).length() < 1e-9);
    };
    check(&doc, 20.0);
    doc.set_parameter("w", "30 mm").unwrap();
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    check(&doc, 30.0);
    // Inputs that do not fit fail with a message.
    let bad = doc.add_point(PointFeature::EdgeAndPlane {
        edge: GeomRef::Axis(0),
        plane: GeomRef::Plane(PlaneRef::XY),
    });
    doc.regenerate();
    assert_eq!(doc.status(bad), FeatureStatus::Error);
    // Visible in the browser with light bulbs, named by kind.
    let f = doc.feature(axis).unwrap();
    assert!(f.has_visibility() && f.name.starts_with("Axis"));
    assert!(doc.feature(corner).unwrap().name.starts_with("Point"));
}
