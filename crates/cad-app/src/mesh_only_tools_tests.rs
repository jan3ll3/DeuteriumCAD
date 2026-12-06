//! Tools whose result from a B-rep body is only a mesh body (Lattice Infill,
//! Surface Texture) are on the MESH tab, not on SOLID or SURFACE.

use crate::app::CadApp;
use crate::dialogs::Dialog;
use crate::headless::{Headless, new_app, pointer_button, pointer_move};
use crate::ui::{Action, MenuEntry, ToolEntry, availability_in, marked};
use crate::ui_design as d;
use serde_json::json;

const MESH_ONLY: [(&str, &str); 2] = [
    ("Lattice Infill", "generate.lattice"),
    ("Surface Texture", "generate.texture"),
];

fn click(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

fn open_tab(h: &mut Headless, app: &mut CadApp, tab: &str) {
    let at = marked(&h.ctx, ("ribbon_tab", tab))
        .unwrap_or_else(|| panic!("the {tab} tab"))
        .center();
    click(h, app, at);
}

/// Every tool of a menu, groups flattened.
fn tools(menu: &'static [MenuEntry]) -> Vec<&'static ToolEntry> {
    let mut out = Vec::new();
    for e in menu {
        match e {
            MenuEntry::Item(t) => out.push(*t),
            MenuEntry::Inline(f) | MenuEntry::Family(f) => out.extend(f.variants.iter()),
            MenuEntry::Group(_, _, items) => out.extend(items.iter()),
            MenuEntry::Separator => {}
        }
    }
    out
}

fn box_app() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "model.box",
        json!({"corner": [0, 0, 0], "size": [20, 20, 20]}),
    )
    .unwrap();
    h.settle(&mut app, 3);
    (h, app)
}

/// Which tools of the solid and surface menus end in a mesh? Those of the
/// tools whose command makes its body with `add_import`: only the two. The
/// deformations (`model.deform`, `model.lattice`) refit the faces as
/// B-splines and keep B-rep bodies, so they stay on SOLID > MODIFY.
#[test]
fn the_two_mesh_only_tools_are_not_in_the_solid_or_surface_menus() {
    for menu in [
        d::SOLID_CREATE_MENU,
        d::SOLID_MODIFY_MENU,
        d::SURFACE_CREATE_MENU,
        d::SURFACE_MODIFY_MENU,
    ] {
        let names: Vec<&str> = tools(menu).iter().map(|t| t.name).collect();
        for (label, _) in MESH_ONLY {
            assert!(!names.contains(&label), "{label} is still in {names:?}");
        }
        // The deformations are B-rep: they stay.
    }
    let modify: Vec<&str> = tools(d::SOLID_MODIFY_MENU).iter().map(|t| t.name).collect();
    for kept in ["Bend", "Twist", "Taper", "Shear", "Lattice"] {
        assert!(modify.contains(&kept), "{kept} (B-rep) stays on SOLID");
    }
}

#[test]
fn the_mesh_create_panel_lists_them_after_the_specified_tools() {
    let names: Vec<&str> = tools(d::MESH_CREATE_MENU).iter().map(|t| t.name).collect();
    assert_eq!(
        names,
        [
            "Insert Mesh",
            "Tessellate",
            "Create Mesh Section Sketch",
            "Lattice Infill",
            "Surface Texture",
        ]
    );
    // Their tooltips say what they make.
    for t in tools(d::MESH_CREATE_MENU) {
        if MESH_ONLY.iter().any(|(n, _)| *n == t.name) {
            assert!(t.tip.contains("makes a mesh body"), "{}: {}", t.name, t.tip);
        }
    }
}

#[test]
fn the_mesh_tab_shows_them_enabled_before_there_is_a_mesh_body() {
    let (mut h, mut app) = box_app();
    assert!(app.session.document.bodies().values().all(|b| !b.is_mesh()));
    // Not on SOLID.
    for (label, _) in MESH_ONLY {
        assert!(
            marked(&h.ctx, ("ribbon", label)).is_none(),
            "{label} on SOLID"
        );
    }
    open_tab(&mut h, &mut app, "MESH");
    for (label, command) in MESH_ONLY {
        assert!(
            marked(&h.ctx, ("ribbon", label)).is_some(),
            "{label} is pinned on MESH > CREATE"
        );
        // A solid is all they wait for (not a mesh body, like the mesh
        // tools): enabled with no mesh body in the design.
        assert_eq!(
            availability_in(&app, Action::Command(command)),
            (true, None),
            "{label}"
        );
    }
    // The mesh tools still wait for a mesh body.
    assert!(!availability_in(&app, Action::Command("mesh.reduce")).0);
}

#[test]
fn the_buttons_open_their_dialogs_with_the_selected_solid() {
    for (label, command) in MESH_ONLY {
        let (mut h, mut app) = box_app();
        let b = *app.session.document.bodies().keys().next().unwrap();
        app.session.selection.clear();
        app.session.selection.bodies = vec![b];
        open_tab(&mut h, &mut app, "MESH");
        let at = marked(&h.ctx, ("ribbon", label)).unwrap().center();
        click(&mut h, &mut app, at);
        let Some(Dialog::Pending(p)) = &app.dialog else {
            panic!("{label}: no dialog ({})", app.status);
        };
        assert_eq!(p.command, command);
        assert_eq!(p.inputs[0].held, vec![crate::tool_dialog::Item::Body(b)]);
    }
}

#[test]
fn the_search_still_finds_them_with_a_solid_in_the_design() {
    let (_h, app) = box_app();
    let contexts = app.session.contexts();
    for (word, command) in [
        ("lattice", "generate.lattice"),
        ("gyroid", "generate.lattice"),
        ("texture", "generate.texture"),
        ("knurl", "generate.texture"),
    ] {
        let hits = cad_api::matching_commands(word, &contexts);
        assert!(
            hits.iter().any(|m| m.spec.name == command),
            "{word} does not find {command}"
        );
    }
}
