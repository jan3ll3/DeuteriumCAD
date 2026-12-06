//! Generative design as a timeline feature: the outcome connects the
//! preserves and follows them when they move.

use crate::*;
use cad_math::{Point3, Vec3};

fn face_at(doc: &Document, body: BodyId, p: Point3, n: Vec3) -> FaceSel {
    let b = doc.body(body).unwrap();
    let (_, f) = b
        .faces
        .iter()
        .find(|(fid, f)| {
            f.surface.distance(p) < 1e-9
                && b.face_normal_at(*fid, cad_math::Vec2::ZERO).dot(n) > 0.9
        })
        .unwrap();
    FaceSel {
        body: BodyRef(body),
        name: f.name,
    }
}

#[test]
fn the_outcome_connects_the_preserves_and_follows_them() {
    let mut doc = Document::new("test");
    let a = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["4".into(), "10".into(), "10".into()],
    });
    // The loaded pad, 40 mm along x.
    let b = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::new(44.0, 0.0, 0.0),
        size: ["4".into(), "10".into(), "10".into()],
    });
    doc.regenerate();
    let (pa, pb) = (BodyId::new(a, 0), BodyId::new(b, 0));
    let fixed = face_at(&doc, pa, Point3::new(0.0, 5.0, 5.0), -Vec3::X);
    let load = face_at(&doc, pb, Point3::new(48.0, 5.0, 5.0), Vec3::X);
    let g = doc.add_generative(GenerativeFeature {
        preserves: vec![BodyRef(pa), BodyRef(pb)],
        obstacles: vec![],
        space: None,
        margin: "2 mm".into(),
        fixed: vec![fixed],
        loads: vec![GenerativeLoad {
            faces: vec![load],
            force: ["0".into(), "0".into(), "-500".into()],
            direction: None,
        }],
        material: "steel".into(),
        volume_fraction: "0.3".into(),
        resolution: 24,
        iterations: 12,
    });
    let report = doc.regenerate();
    assert!(
        report.failed.is_empty(),
        "{report:?} {:?}",
        doc.result(g).map(|r| &r.messages)
    );
    let r = doc.result(g).unwrap();
    let mass = r.metrics.iter().find(|(k, _)| k == "mass_g").unwrap().1;
    assert!(mass > 2.0 * 0.4 * 7.85 * 0.9, "{:?}", r.metrics);
    let out = BodyId::new(g, 0);
    let bb = doc.body(out).unwrap().bbox();
    assert!(bb.min.x < 1.0 && bb.max.x > 47.0, "{bb:?}");
    assert_eq!(doc.feature(g).unwrap().name, "Generative1");
    // Move the loaded pad: the outcome is designed again to reach it.
    doc.edit_feature(b, |f| {
        if let FeatureKind::Primitive(PrimitiveFeature::Box { corner, .. }) = &mut f.kind {
            corner.x = 30.0;
        }
    })
    .unwrap();
    let report = doc.regenerate();
    assert!(report.evaluated.contains(&g), "{report:?}");
    let bb = doc.body(out).unwrap().bbox();
    assert!(bb.max.x < 35.0 && bb.max.x > 33.0, "{bb:?}");
}

/// Two pads 40 mm apart, the study on them (a fixed face on the left pad,
/// the load on the right one's +x face) and the pads' ids.
fn two_pads(load: GenerativeLoad) -> (Document, GenerativeFeature, BodyId, BodyId) {
    let mut doc = Document::new("test");
    let a = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["4".into(), "10".into(), "10".into()],
    });
    let b = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::new(44.0, 0.0, 0.0),
        size: ["4".into(), "10".into(), "10".into()],
    });
    doc.regenerate();
    let (pa, pb) = (BodyId::new(a, 0), BodyId::new(b, 0));
    let fixed = face_at(&doc, pa, Point3::new(0.0, 5.0, 5.0), -Vec3::X);
    let face = face_at(&doc, pb, Point3::new(48.0, 5.0, 5.0), Vec3::X);
    let g = GenerativeFeature {
        preserves: vec![BodyRef(pa), BodyRef(pb)],
        obstacles: vec![],
        space: None,
        margin: "2 mm".into(),
        fixed: vec![fixed],
        loads: vec![GenerativeLoad {
            faces: vec![face],
            ..load
        }],
        material: "steel".into(),
        volume_fraction: "0.3".into(),
        resolution: 24,
        iterations: 10,
    };
    (doc, g, pa, pb)
}

fn load(direction: Option<LoadDirection>) -> GenerativeLoad {
    GenerativeLoad {
        faces: vec![],
        force: ["0".into(), "0".into(), "-500".into()],
        direction,
    }
}

#[test]
fn load_directions_resolve_to_forces() {
    let force = |direction: Option<LoadDirection>| {
        let (doc, g, _, _) = two_pads(load(direction));
        doc.generative_setup(&g, None).unwrap().loads[0].force
    };
    let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-9;
    assert!(near(force(None), Vec3::new(0.0, 0.0, -500.0)));
    let dir = |along: LoadAlong, flip: bool| {
        Some(LoadDirection {
            magnitude: "250".into(),
            along,
            flip,
        })
    };
    // Normal pushes into the +x face; Flip pulls.
    let f = force(dir(LoadAlong::Normal, false));
    assert!(near(f, Vec3::new(-250.0, 0.0, 0.0)), "{f:?}");
    let f = force(dir(LoadAlong::Normal, true));
    assert!(near(f, Vec3::new(250.0, 0.0, 0.0)), "{f:?}");
    // A vector of any length is a direction.
    let f = force(dir(LoadAlong::Vector([0.0, 0.0, -3.0]), false));
    assert!(near(f, Vec3::new(0.0, 0.0, -250.0)), "{f:?}");
    // Along the left pad's top face, flipped: down.
    let (doc, mut g, pa, _) = two_pads(load(None));
    let top = face_at(&doc, pa, Point3::new(2.0, 5.0, 10.0), Vec3::Z);
    g.loads[0].direction = dir(LoadAlong::Reference(top), true);
    let f = doc.generative_setup(&g, None).unwrap().loads[0].force;
    assert!(near(f, Vec3::new(0.0, 0.0, -250.0)), "{f:?}");
    // The reference's body is an input of the study, its magnitude an
    // expression of it.
    assert!(g.bodies().contains(&BodyRef(pa)));
    assert!(g.expressions().contains(&"250"));
}

#[test]
fn an_outcome_designed_elsewhere_is_taken_as_is() {
    let (mut doc, g, _, _) = two_pads(load(None));
    let setup = doc.generative_setup(&g, None).unwrap();
    // Designed on another thread, as the application does.
    let s = setup.clone();
    let mut outcome = std::thread::spawn(move || cad_sim::generate(&s).unwrap())
        .join()
        .unwrap();
    let designed = outcome.mass;
    // Marked, so the test can tell it was taken (a regeneration alone
    // gives `designed`).
    outcome.mass = 1234.5;
    doc.remember_generative(setup, outcome);
    let id = doc.add_generative(g.clone());
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    let mass = |doc: &Document| {
        let r = doc.result(id).unwrap();
        r.metrics.iter().find(|(k, _)| k == "mass_g").unwrap().1
    };
    assert_eq!(mass(&doc), 1234.5);
    // Compute All forgets it: designed again, as on the thread.
    doc.forget_results();
    doc.regenerate();
    assert_eq!(mass(&doc), designed);
    // An edited study is set up from the bodies before it.
    let mut edited = g.clone();
    edited.volume_fraction = "0.4".into();
    let before = doc.generative_setup(&edited, Some(id)).unwrap();
    assert_eq!(before.volume_fraction, 0.4);
    let now = doc.generative_setup(&g, None).unwrap();
    assert_eq!(before.preserves, now.preserves);
}

#[test]
fn a_study_that_cannot_be_set_up_says_why() {
    let (doc, mut g, _, _) = two_pads(load(None));
    g.loads[0].direction = Some(LoadDirection {
        magnitude: "10".into(),
        along: LoadAlong::Vector([0.0; 3]),
        flip: false,
    });
    let e = doc.generative_setup(&g, None).unwrap_err();
    assert!(e.contains("non-zero"), "{e}");
    g.loads[0].direction = None;
    g.material = "unobtainium".into();
    let e = doc.generative_setup(&g, None).unwrap_err();
    assert!(e.contains("unknown material"), "{e}");
}
