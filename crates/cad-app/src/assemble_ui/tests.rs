//! ASSEMBLE from the ribbon in the headless application.

use super::*;
use crate::headless::new_app;
use crate::ui::run_action;
use crate::ui_design as d;
use cad_api::FaceRef;
use cad_doc::BodyId;

/// OK of the open dialog.
fn ok(app: &mut CadApp) {
    let d = app.dialog.take().expect("a dialog");
    d.ok(app);
}

fn new_box(app: &mut CadApp, corner: [f64; 3], size: [f64; 3]) -> BodyId {
    let r = app
        .run("model.box", json!({"corner": corner, "size": size}))
        .unwrap();
    cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap()
}

/// The face of `body` whose normal is nearest `n`.
fn face_along(app: &CadApp, body: BodyId, n: DVec3) -> FaceRef {
    let b = app.session.document.body(body).unwrap();
    let (_, f) = b
        .faces
        .iter()
        .max_by(|x, y| {
            let dot = |f: cad_brep::FaceId| b.face_normal_at(f, cad_math::Vec2::ZERO).dot(n);
            dot(x.0).total_cmp(&dot(y.0))
        })
        .unwrap();
    FaceRef { body, name: f.name }
}

fn bbox(app: &CadApp, b: BodyId) -> cad_math::Aabb3 {
    app.session.document.body(b).unwrap().bbox()
}

/// A plate and a block in two components, as from the ribbon.
fn two_components(app: &mut CadApp) -> (BodyId, BodyId) {
    let base = new_box(app, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]);
    let block = new_box(app, [100.0, 0.0, 0.0], [10.0, 4.0, 2.0]);
    for b in [base, block] {
        app.session.selection.clear();
        app.session.selection.bodies = vec![b];
        run_action(app, d::NEW_COMPONENT.action);
        ok(app);
    }
    (base, block)
}

#[test]
fn new_component_takes_the_selection_or_starts_an_active_one() {
    let (_h, mut app) = new_app(1.0);
    let (base, _) = two_components(&mut app);
    let doc = &app.session.document;
    assert_eq!(doc.components().len(), 2);
    assert_eq!(doc.component_of(base).unwrap().name, "Component1");
    assert!(app.status.contains("Component2"), "{}", app.status);
    app.session.selection.clear();
    run_action(&mut app, d::NEW_COMPONENT.action);
    ok(&mut app);
    assert!(app.status.contains("active"), "{}", app.status);
    assert_eq!(app.session.document.def().active_component, Some(3));
    // Display Component Colors gives each component its own colour.
    let keys = app.component_color_keys();
    let k: Vec<u32> = app
        .session
        .document
        .bodies()
        .keys()
        .map(|b| keys[b])
        .collect();
    assert_eq!(k, vec![0, 1]);
}

#[test]
fn a_joint_from_the_ribbon_and_its_drive_and_motion_study() {
    let (mut h, mut app) = new_app(1.0);
    // Joint before there are components: say what is needed.
    run_action(&mut app, d::JOINT.action);
    assert!(app.status.contains("New Component"), "{}", app.status);
    let (base, block) = two_components(&mut app);
    app.session.selection.clear();
    app.session.selection.faces = vec![
        face_along(&app, block, -DVec3::Z),
        face_along(&app, base, DVec3::Z),
    ];
    run_action(&mut app, d::JOINT.action);
    h.settle(&mut app, 1);
    assert!(
        matches!(app.dialog, Some(Dialog::FeatureEdit { created: true, .. })),
        "{}",
        app.status
    );
    let bb = bbox(&app, block);
    assert!((bb.min.z - 10.0).abs() < 1e-9 && (bb.max.z - 12.0).abs() < 1e-9);
    app.dialog = None;
    // Make it revolute, then Drive Joints opens on it.
    let j = joints(&app);
    assert!(j.is_empty(), "a rigid joint is not driven");
    let id = app.session.document.features().last().unwrap().id;
    app.run(
        "feature.edit",
        json!({"id": id.0, "changes": {"type": "revolute"}}),
    )
    .unwrap();
    crate::dialogs::run_named(&mut app, "assemble.drive");
    match &app.dialog {
        Some(Dialog::CommandForm { values, .. }) => {
            assert!(values.contains(&("joint".to_string(), id.0.to_string())));
        }
        _ => panic!("no Drive dialog: {}", app.status),
    }
    app.dialog = None;
    // Motion Study: steps play in the view; closing puts it back.
    open_study(&mut app);
    let mut st = app.motion_study.take().unwrap();
    st.to = 90.0;
    st.steps = 2;
    run_study(&mut app, &mut st);
    assert_eq!(st.samples.len(), 3, "{:?}", st.error);
    let x0 = bbox(&app, block).max.x - bbox(&app, block).min.x;
    show_step(&mut app, &mut st, 2);
    let x1 = bbox(&app, block).max.x - bbox(&app, block).min.x;
    assert!((x0 - x1).abs() > 1.0, "{x0} vs {x1}");
    close_study(&mut app, &mut st);
    let x2 = bbox(&app, block).max.x - bbox(&app, block).min.x;
    assert!((x0 - x2).abs() < 1e-9);
    // The joint is drawn.
    let mut lines = Vec::new();
    super::lines(&app, &mut lines);
    assert!(!lines.is_empty());
}

#[test]
fn contact_toggles_and_rigid_group_need_components() {
    let (_h, mut app) = new_app(1.0);
    run_action(&mut app, d::ASSEMBLE_MENU_RIGID.action);
    assert!(app.status.contains("two or more"), "{}", app.status);
    let (base, block) = two_components(&mut app);
    app.session.selection.clear();
    app.session.selection.bodies = vec![base, block];
    run_action(&mut app, d::ASSEMBLE_MENU_RIGID.action);
    // The two components' bodies in its field: the group is made.
    assert!(
        matches!(app.dialog, Some(Dialog::FeatureEdit { created: true, .. })),
        "{}",
        app.status
    );
    ok(&mut app);
    assert!(
        app.session
            .document
            .features()
            .iter()
            .any(|f| matches!(f.kind, cad_doc::FeatureKind::RigidGroup(_))),
        "{}",
        app.status
    );
    run_action(&mut app, d::CONTACT_SETS.action);
    assert!(matches!(
        contact_mode(&app),
        Some(cad_doc::Contact::Sets(s)) if s[0].len() == 2
    ));
    run_action(&mut app, d::ALL_CONTACT.action);
    assert!(matches!(contact_mode(&app), Some(cad_doc::Contact::All)));
    run_action(&mut app, d::ALL_CONTACT.action);
    assert!(contact_mode(&app).is_none());
}
