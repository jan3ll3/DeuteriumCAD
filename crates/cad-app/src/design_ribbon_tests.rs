//! The Design workspace ribbon (`docs/behaviour/design-workspace.md`):
//! tabs, panels, panel menus in their specified order and the FORM environment.

use crate::app::CadApp;
use crate::headless::{Headless, PaintedText, new_app, pointer_button, pointer_move};
use crate::ui::{Action, MenuEntry, availability, group_menu_id, marked};
use crate::ui_design as d;

fn click(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

fn texts(h: &mut Headless, app: &mut CadApp) -> Vec<PaintedText> {
    h.app_texts_with(app, Vec::new())
}

fn has(t: &[PaintedText], s: &str) -> bool {
    t.iter().any(|t| t.text == s)
}

fn names(menu: &[MenuEntry]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for e in menu {
        match *e {
            MenuEntry::Item(t) => out.push(t.name),
            MenuEntry::Group(_, name, items) => {
                out.push(name);
                out.extend(items.iter().map(|t| t.name));
            }
            _ => {}
        }
    }
    out
}

#[test]
fn dw_01_the_tabs_are_solid_surface_mesh_utilities() {
    let (mut h, mut app) = new_app(1.0);
    h.settle(&mut app, 2);
    let xs: Vec<f32> = ["SOLID", "SURFACE", "MESH", "UTILITIES"]
        .iter()
        .map(|t| {
            marked(&h.ctx, ("ribbon_tab", *t))
                .unwrap_or_else(|| panic!("tab {t}"))
                .center()
                .x
        })
        .collect();
    assert!(
        xs.windows(2).all(|w| w[0] < w[1]),
        "in the specified order: {xs:?}"
    );
    // Each tab shows its panels.
    for (tab, panels) in [
        (
            "SURFACE",
            &["CREATE", "MODIFY", "CONSTRUCT", "INSPECT", "INSERT"][..],
        ),
        ("UTILITIES", &["MAKE", "ADD-INS", "UTILITY"][..]),
        (
            "SOLID",
            &[
                "CREATE",
                "MODIFY",
                "ASSEMBLE",
                "CONSTRUCT",
                "INSPECT",
                "INSERT",
                "SELECT",
            ][..],
        ),
    ] {
        let at = marked(&h.ctx, ("ribbon_tab", tab)).unwrap().center();
        click(&mut h, &mut app, at);
        for p in panels {
            assert!(
                marked(&h.ctx, ("group_title", *p)).is_some(),
                "{p} on {tab}"
            );
        }
    }
    let t = texts(&mut h, &mut app);
    assert!(has(&t, "Extrude") && has(&t, "Sketch"));
}

#[test]
fn dw_02_panel_menus_list_every_tool_in_the_specified_order() {
    let create = names(d::SOLID_CREATE_MENU);
    let order = [
        "New Component",
        "Create Sketch",
        "Create Form",
        "Create Base Feature",
        "Derive",
        "Extrude",
        "Revolve",
        "Sweep",
        "Loft",
        "Rib",
        "Web",
        "Emboss",
        "Hole",
        "Thread",
        "Box",
        "Cylinder",
        "Sphere",
        "Torus",
        "Coil",
        "Pipe",
        // DeuteriumCAD's own.
        "Mechanical",
        "Spur Gear",
        "Hex Bolt (ISO 4017)",
        "Hex Nut (ISO 4032)",
        "Washer (ISO 7089)",
        "Pattern",
        "Rectangular Pattern",
        "Circular Pattern",
        "Pattern on Path",
        "Variable Pattern",
        "Mirror",
        "Thicken",
        "Boundary Fill",
    ];
    assert_eq!(create, order);
    let modify = names(d::SOLID_MODIFY_MENU);
    let pos = |n: &str| modify.iter().position(|m| *m == n).unwrap();
    for w in [
        "Press Pull",
        "Fillet",
        "Chamfer",
        "Shell",
        "Draft",
        "Scale",
        "Combine",
        "Offset Face",
        "Replace Face",
        "Split Face",
        "Split Body",
        "Silhouette Split",
        "Move/Copy",
        "Align",
        "Delete",
        "Remove",
        "Physical Material",
        "Appearance",
        "Manage Materials",
        "Change Parameters",
        "Compute All",
    ]
    .windows(2)
    {
        assert!(pos(w[0]) < pos(w[1]), "{} before {}", w[0], w[1]);
    }
    let surface = names(d::SURFACE_MODIFY_MENU);
    for t in [
        "Trim",
        "Extend",
        "Stitch",
        "Unstitch",
        "Reverse Normal",
        "Untrim",
    ] {
        assert!(surface.contains(&t), "{t} in SURFACE > MODIFY");
    }
    let inspect = names(d::INSPECT_MENU);
    for t in [
        "Measure",
        "Interference",
        "Curvature Comb Analysis",
        "Zebra Analysis",
        "Draft Analysis",
        "Curvature Map Analysis",
        "Isocurve Analysis",
        "Section Analysis",
        "Center of Mass",
        "Minimum Radius Analysis",
        "Accessibility Analysis",
    ] {
        assert!(inspect.contains(&t), "{t} in INSPECT");
    }
    // A tool DeuteriumCAD lacks is disabled with a note; one it has is enabled.
    assert_eq!(
        availability(Action::Unavailable),
        (false, Some("(not available yet)"))
    );
    assert_eq!(availability(d::COMBINE.action), (true, None));
    assert!(!availability(Action::Command("no.such")).0);
}

#[test]
fn dw_02_the_create_menu_opens_from_its_title() {
    let (mut h, mut app) = new_app(1.0);
    h.settle(&mut app, 2);
    let title = marked(&h.ctx, ("group_title", "CREATE")).expect("CREATE title");
    click(&mut h, &mut app, title.center());
    assert!(egui::Popup::is_id_open(&h.ctx, group_menu_id("CREATE")));
    let mut t = texts(&mut h, &mut app);
    // Larger menu rows scroll; every entry must still be reachable.
    let at = marked(&h.ctx, ("ribbon_menu", "CREATE")).unwrap().center();
    for _ in 0..12 {
        h.app_frame_with(
            &mut app,
            vec![
                crate::headless::pointer_move(at.x, at.y),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0.0, -160.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        h.settle(&mut app, 6);
        t.extend(texts(&mut h, &mut app));
    }
    for name in [
        "Create Form",
        "Sweep",
        "Loft",
        "Hole",
        "Coil",
        "Boundary Fill",
    ] {
        assert!(has(&t, name), "{name} listed");
    }
}

#[test]
fn dw_03_a_pinned_button_runs_its_tool() {
    let (mut h, mut app) = new_app(1.0);
    h.settle(&mut app, 2);
    let sketch = marked(&h.ctx, ("ribbon", "Create Sketch")).expect("Create Sketch pinned");
    click(&mut h, &mut app, sketch.center());
    assert_eq!(app.plane_pick, Some(crate::app::PlanePick::NewSketch));
    app.escape();
    let measure = marked(&h.ctx, ("ribbon", "Measure")).expect("Measure pinned");
    click(&mut h, &mut app, measure.center());
    assert!(app.measure.is_some());
}

#[test]
fn dw_04_create_form_shows_the_form_tab_until_finish_form() {
    let (mut h, mut app) = new_app(1.0);
    h.settle(&mut app, 2);
    let surface = marked(&h.ctx, ("ribbon_tab", "SURFACE")).unwrap().center();
    click(&mut h, &mut app, surface);
    crate::ui::run_action(&mut app, d::CREATE_FORM.action);
    h.settle(&mut app, 3);
    assert!(app.form.is_some());
    assert!(marked(&h.ctx, ("ribbon_tab", "FORM")).is_some());
    let t = texts(&mut h, &mut app);
    assert!(has(&t, "SYMMETRY") && has(&t, "Finish Form"));
    let finish = marked(&h.ctx, ("ribbon", "Finish Form")).unwrap().center();
    click(&mut h, &mut app, finish);
    assert!(app.form.is_none());
    assert_eq!(app.ribbon_tab, crate::ui::RibbonTab::Surface);
}

#[test]
fn invert_selection_swaps_the_selected_bodies() {
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "model.box",
        serde_json::json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    )
    .unwrap();
    app.run(
        "model.box",
        serde_json::json!({"corner": [20, 0, 0], "size": [10, 10, 10]}),
    )
    .unwrap();
    h.settle(&mut app, 2);
    let bodies: Vec<_> = app.session.document.bodies().keys().copied().collect();
    app.session.selection.bodies = vec![bodies[0]];
    crate::ui::run_action(&mut app, d::INVERT_SELECTION.action);
    assert_eq!(app.session.selection.bodies, vec![bodies[1]]);
}

/// PNGs of the Design tabs and the SOLID CREATE menu
/// (`DEUTERIUMCAD_PREVIEW_DIR=target/preview cargo test -p cad-app preview`).
#[test]
fn preview_design_tabs() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let (mut h, mut app) = new_app(1.0);
    h.settle(&mut app, 2);
    let crop = |h: &mut Headless, app: &mut CadApp, name: &str, height: f32| {
        h.settle(app, 8);
        let img = h.app_frame(app);
        img.crop(0, 0, img.width, height as usize)
            .save_png(&dir.join(name), 1);
    };
    for tab in ["SURFACE", "UTILITIES"] {
        let at = marked(&h.ctx, ("ribbon_tab", tab)).unwrap().center();
        click(&mut h, &mut app, at);
        crop(
            &mut h,
            &mut app,
            &format!("ribbon-{}.png", tab.to_lowercase()),
            140.0,
        );
    }
    crate::ui::run_action(&mut app, d::CREATE_FORM.action);
    h.settle(&mut app, 3);
    crop(&mut h, &mut app, "ribbon-form.png", 140.0);
    crate::form::finish(&mut app);
    let solid = marked(&h.ctx, ("ribbon_tab", "SOLID")).unwrap().center();
    click(&mut h, &mut app, solid);
    let title = marked(&h.ctx, ("group_title", "CREATE")).unwrap().center();
    click(&mut h, &mut app, title);
    crop(&mut h, &mut app, "ribbon-solid-create-menu.png", 760.0);
    let title = marked(&h.ctx, ("group_title", "INSPECT")).unwrap().center();
    click(&mut h, &mut app, title);
    crop(&mut h, &mut app, "ribbon-solid-inspect-menu.png", 520.0);
}

#[test]
fn surface_tab_extrudes_open_curves_into_a_surface_body() {
    let (mut h, mut app) = new_app(1.0);
    let sk = app
        .run("sketch.create", serde_json::json!({"plane": "XY"}))
        .unwrap()["sketch"]
        .as_u64()
        .unwrap();
    app.run(
        "sketch.line",
        serde_json::json!({"start": [0.0, 0.0], "end": [20.0, 0.0]}),
    )
    .unwrap();
    app.run(
        "sketch.line",
        serde_json::json!({"start": [20.0, 0.0], "end": [20.0, 10.0]}),
    )
    .unwrap();
    app.run("sketch.finish", serde_json::json!({})).unwrap();
    app.session.selection.features = vec![cad_doc::FeatureId(sk as u32)];
    h.settle(&mut app, 2);
    let tab = marked(&h.ctx, ("ribbon_tab", "SURFACE")).unwrap().center();
    click(&mut h, &mut app, tab);
    // The surface tools DeuteriumCAD has are enabled.
    for e in [
        &d::SURFACE_EXTRUDE,
        &d::SURFACE_REVOLVE,
        &d::PATCH,
        &d::SURFACE_LOFT,
        &d::SURFACE_OFFSET,
        &d::SURFACE_THICKEN,
        &d::STITCH,
        &d::UNSTITCH,
        &d::REVERSE_NORMAL,
        &d::LOFT,
        &d::SWEEP,
        &d::SURFACE_SWEEP,
    ] {
        assert!(availability(e.action).0, "{} enabled", e.name);
    }
    let extrude = marked(&h.ctx, ("ribbon", "Extrude")).expect("Extrude pinned");
    click(&mut h, &mut app, extrude.center());
    let Some(crate::dialogs::Dialog::FeatureEdit { id, .. }) = &app.dialog else {
        panic!("the extrude dialog opens");
    };
    let f = app.session.document.feature(*id).unwrap();
    assert!(matches!(
        f.kind,
        cad_doc::FeatureKind::Surface(cad_doc::SurfaceFeature::Extrude { .. })
    ));
    let bodies = app.session.document.bodies();
    assert_eq!(bodies.len(), 1);
    assert!(bodies.values().next().unwrap().is_sheet());
}

#[test]
fn mechanical_generators_open_their_dialogs() {
    let (mut h, mut app) = new_app(1.0);
    h.settle(&mut app, 2);
    let create = names(d::SOLID_CREATE_MENU);
    for t in [
        "Sphere",
        "Torus",
        "Coil",
        "Mechanical",
        "Spur Gear",
        "Hex Bolt (ISO 4017)",
    ] {
        assert!(create.contains(&t), "{t} in CREATE");
    }
    crate::ui::run_action(&mut app, d::SPUR_GEAR.action);
    h.settle(&mut app, 2);
    let Some(crate::dialogs::Dialog::FeatureEdit { fields, .. }) = &app.dialog else {
        panic!("the gear dialog opens");
    };
    let labels: Vec<&str> = fields.iter().map(|f| f.label).collect();
    assert!(labels.contains(&"Number of teeth") && labels.contains(&"Module"));
    assert_eq!(app.session.document.bodies().len(), 1);
    for e in d::MECHANICAL {
        assert!(availability(e.action).0, "{} enabled", e.name);
    }
}
