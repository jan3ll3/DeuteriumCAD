//! The MESH tab of the Design ribbon, the Generate Face Groups and Convert
//! Mesh dialogs, the face group display, and OBJ / 3MF files going the
//! way STL files go.

use crate::app::CadApp;
use crate::dialogs::Dialog;
use crate::headless::{Headless, PaintedText, new_app, pointer_button, pointer_move};
use crate::mesh_view_tests::cube_stl;
use crate::ui::marked;
use cad_doc::FeatureKind;
use serde_json::json;
use std::path::PathBuf;

fn click(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

fn texts(h: &mut Headless, app: &mut CadApp) -> Vec<PaintedText> {
    h.app_texts_with(app, Vec::new())
}

fn has_text(t: &[PaintedText], s: &str) -> bool {
    t.iter().any(|t| t.text == s)
}

fn text_rect(t: &[PaintedText], s: &str) -> egui::Rect {
    t.iter()
        .find(|t| t.text == s)
        .unwrap_or_else(|| {
            panic!(
                "{s:?} not painted: {:?}",
                t.iter().map(|t| &t.text).collect::<Vec<_>>()
            )
        })
        .rect
}

/// The mesh body selected, as a click on it selects it: a MESH tool's
/// dialog then holds it at once.
fn select_the_mesh(app: &mut CadApp) {
    let b = first_body(app);
    app.session.selection.clear();
    app.session.selection.bodies = vec![b];
}

fn mesh_app() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    app.run("io.import", json!({"path": cube_stl().to_str().unwrap()}))
        .unwrap();
    app.run("view.fit", json!({})).unwrap();
    select_the_mesh(&mut app);
    h.settle(&mut app, 3);
    (h, app)
}

fn open_mesh_tab(h: &mut Headless, app: &mut CadApp) {
    let tab = marked(&h.ctx, ("ribbon_tab", "MESH")).expect("the MESH tab is shown");
    click(h, app, tab.center());
}

fn ribbon_button(h: &Headless, label: &str) -> egui::Rect {
    marked(&h.ctx, ("ribbon", label)).unwrap_or_else(|| panic!("{label} is on the ribbon"))
}

fn face_groups_feature(app: &CadApp) -> Option<cad_doc::FeatureId> {
    app.session
        .document
        .features()
        .iter()
        .find(|f| matches!(f.kind, FeatureKind::FaceGroups(_)))
        .map(|f| f.id)
}

fn the_mesh_body(app: &CadApp) -> std::sync::Arc<cad_brep::Body> {
    app.session
        .document
        .bodies()
        .values()
        .find(|b| b.is_mesh())
        .expect("a mesh body")
        .clone()
}

fn first_body(app: &CadApp) -> cad_doc::BodyId {
    *app.session.document.bodies().keys().next().unwrap()
}

/// A sphere mesh (radius 10 mm, 1728 triangles) as a binary STL file of its
/// own.
fn sphere_stl() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mesh = cad_mesh::shapes::sphere(10.0, 12);
    let mut bytes = vec![0u8; 80];
    bytes.extend_from_slice(&(mesh.triangle_count() as u32).to_le_bytes());
    for t in 0..mesh.triangle_count() {
        bytes.extend_from_slice(&[0u8; 12]);
        for p in mesh.corners(t) {
            for x in [p.x, p.y, p.z] {
                bytes.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0u8; 2]);
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let k = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("deuteriumcad-ui-sphere-{}-{k}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sphere.stl");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn sphere_app() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    app.run("io.import", json!({"path": sphere_stl().to_str().unwrap()}))
        .unwrap();
    app.run("view.fit", json!({})).unwrap();
    select_the_mesh(&mut app);
    h.settle(&mut app, 3);
    (h, app)
}

fn mesh_edit_feature(app: &CadApp) -> Option<cad_doc::FeatureId> {
    app.session
        .document
        .features()
        .iter()
        .find(|f| matches!(f.kind, FeatureKind::MeshEdit(_)))
        .map(|f| f.id)
}

fn triangle_count(app: &CadApp) -> usize {
    the_mesh_body(app).mesh.as_ref().unwrap().triangle_count()
}

/// The names of the tools of a panel menu.
fn menu_tools(menu: &[crate::ui::MenuEntry]) -> Vec<&'static crate::ui::ToolEntry> {
    menu.iter()
        .filter_map(|e| match e {
            crate::ui::MenuEntry::Item(t) => Some(*t),
            _ => None,
        })
        .collect()
}

#[test]
fn the_mesh_tab_has_the_specified_panels_and_tools() {
    let (mut h, mut app) = mesh_app();
    // The SOLID tab is the one shown first.
    let t = texts(&mut h, &mut app);
    assert!(has_text(&t, "Solid") && has_text(&t, "Mesh"));
    assert!(has_text(&t, "Extrude") && marked(&h.ctx, ("ribbon", "Reduce")).is_none());
    open_mesh_tab(&mut h, &mut app);
    // The panels, left to right in the specified order.
    let mut left = f32::MIN;
    for panel in [
        "CREATE",
        "PREPARE",
        "MODIFY",
        "ASSEMBLE",
        "CONSTRUCT",
        "INSPECT",
        "INSERT",
        "SELECT",
    ] {
        let r = marked(&h.ctx, ("group_title", panel))
            .unwrap_or_else(|| panic!("the {panel} panel on the MESH tab"));
        assert!(r.left() > left, "{panel} is out of order");
        left = r.left();
    }
    // The pinned tools of the mesh panels.
    for tool in [
        "Insert Mesh",
        "Generate Face Groups",
        "Convert Mesh",
        "Remesh",
        "Reduce",
        "Smooth",
        "Mesh Info",
        "Deviation Analysis",
    ] {
        assert!(
            marked(&h.ctx, ("ribbon", tool)).is_some(),
            "{tool} on the MESH tab"
        );
    }
    assert!(
        !has_text(&texts(&mut h, &mut app), "Extrude"),
        "the solid tools are on the other tab"
    );
    // Back to SOLID.
    let solid = marked(&h.ctx, ("ribbon_tab", "SOLID")).unwrap();
    click(&mut h, &mut app, solid.center());
    assert!(has_text(&texts(&mut h, &mut app), "Extrude"));
}

#[test]
fn the_mesh_menus_list_the_specified_tools_and_disable_the_missing_ones() {
    use crate::ui::availability;
    use crate::ui_design as d;
    let (_h, app) = mesh_app();
    let mut have = Vec::new();
    let mut missing = Vec::new();
    for menu in [
        d::MESH_CREATE_MENU,
        d::MESH_PREPARE_MENU,
        d::MESH_MODIFY_MENU,
        d::MESH_INSPECT_MENU,
    ] {
        for t in menu_tools(menu) {
            let crate::ui::Action::Command(name) = t.action else {
                continue;
            };
            if !name.starts_with("mesh.") && name != "inspect.deviation" {
                continue;
            }
            // With a mesh body in the document, a registered command is
            // enabled; a missing one says so.
            let (ok, note) = crate::ui::availability_in(&app, t.action);
            assert_eq!(ok, availability(t.action).0, "{name}");
            if ok {
                have.push(name);
            } else {
                assert_eq!(note, Some("(not available yet)"), "{name}");
                missing.push(name);
            }
        }
    }
    have.sort();
    assert_eq!(
        have,
        [
            "inspect.deviation",
            "mesh.convert",
            "mesh.face_groups",
            "mesh.info",
            "mesh.reduce",
            "mesh.remesh",
            "mesh.smooth",
        ]
    );
    // The specified MESH tools DeuteriumCAD does not have yet (the audit's gap list).
    missing.sort();
    assert_eq!(
        missing,
        [
            "mesh.align",
            "mesh.combine",
            "mesh.combine_face_groups",
            "mesh.direct_edit",
            "mesh.erase_and_fill",
            "mesh.plane_cut",
            "mesh.repair",
            "mesh.reverse_normal",
            "mesh.section_sketch",
            "mesh.separate",
            "mesh.shell",
            "mesh.tessellate",
            "mesh.texture_extrude",
        ]
    );
}

#[test]
fn the_mesh_tools_need_a_mesh_body() {
    let (mut h, mut app) = new_app(1.0);
    open_mesh_tab(&mut h, &mut app);
    h.settle(&mut app, 2);
    for label in [
        "Generate Face Groups",
        "Convert Mesh",
        "Mesh Info",
        "Remesh",
        "Reduce",
        "Smooth",
    ] {
        let at = ribbon_button(&h, label).center();
        click(&mut h, &mut app, at);
        assert!(
            app.dialog.is_none(),
            "{label} without a mesh opened a dialog"
        );
    }
    assert!(app.session.document.features().is_empty());
    // The tooltip's note says what they wait for; a mesh body enables them.
    use crate::ui::{Action, availability_in};
    let reduce = Action::Command("mesh.reduce");
    assert_eq!(
        availability_in(&app, reduce),
        (false, Some("(needs a mesh body)"))
    );
    app.run("io.import", json!({"path": cube_stl().to_str().unwrap()}))
        .unwrap();
    assert_eq!(availability_in(&app, reduce), (true, None));
}

#[test]
fn reduce_remesh_and_smooth_open_their_dialogs_and_cancel_puts_the_mesh_back() {
    for (button, labels, did) in [
        (
            "Reduce",
            &[
                "Mesh body",
                "Type",
                "Face Count",
                "Remesh Type",
                "Preserve Sharp Edges",
                "Preserve Boundaries",
            ][..],
            "reduced 1728",
        ),
        (
            "Remesh",
            &[
                "Mesh body",
                "Type",
                "Density",
                "Edge Length",
                "Preserve Sharp Edges",
            ][..],
            "remeshed 1728",
        ),
        (
            "Smooth",
            &[
                "Mesh body",
                "Smoothness",
                "Preserve Sharp Edges",
                "Preserve Boundaries",
            ][..],
            "smoothed",
        ),
    ] {
        let (mut h, mut app) = sphere_app();
        open_mesh_tab(&mut h, &mut app);
        let at = ribbon_button(&h, button).center();
        click(&mut h, &mut app, at);
        // The feature exists (live preview) and its dialog is open.
        let id = mesh_edit_feature(&app).unwrap_or_else(|| panic!("the {button} feature"));
        assert!(
            matches!(
                app.dialog,
                Some(Dialog::FeatureEdit { id: d, created: true, .. }) if d == id
            ),
            "{button}"
        );
        let t = texts(&mut h, &mut app);
        for label in labels {
            assert!(has_text(&t, label), "{button}: {label} in the dialog");
        }
        assert!(
            t.iter().any(|t| t.text.starts_with(did)),
            "{button}: what it did is shown: {:?}",
            t.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
        let cancel = text_rect(&t, "Cancel");
        click(&mut h, &mut app, cancel.center());
        assert!(app.dialog.is_none());
        assert!(mesh_edit_feature(&app).is_none(), "{button}: Cancel");
        assert_eq!(triangle_count(&app), 1728, "{button}: the mesh is back");
    }
}

#[test]
fn a_mesh_edit_keeps_its_settings_in_the_timeline() {
    let (mut h, mut app) = sphere_app();
    open_mesh_tab(&mut h, &mut app);
    let at = ribbon_button(&h, "Reduce").center();
    click(&mut h, &mut app, at);
    // Half the triangles by default.
    let n = triangle_count(&app);
    assert!((700..=864).contains(&n), "{n}");
    let ok = text_rect(&texts(&mut h, &mut app), "OK");
    click(&mut h, &mut app, ok.center());
    assert!(app.dialog.is_none(), "OK closes the dialog");
    let id = mesh_edit_feature(&app).expect("OK keeps the feature");
    assert_eq!(triangle_count(&app), n);
    // Editing it opens the same dialog with its settings.
    let value = |app: &CadApp, key: &str| {
        let Dialog::FeatureEdit { fields, .. } = Dialog::feature_edit(&app.session, id, false)
        else {
            panic!("a feature dialog");
        };
        fields
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.value.clone())
    };
    assert_eq!(value(&app, "type").as_deref(), Some("face_count"));
    assert_eq!(value(&app, "faces").as_deref(), Some("864"));
    // The edit command takes what the dialog sends; a new type brings its
    // own field.
    app.run(
        "feature.edit",
        json!({"id": id.0, "changes": {"type": "proportion", "proportion": 25}}),
    )
    .unwrap();
    assert_eq!(value(&app, "type").as_deref(), Some("proportion"));
    assert_eq!(value(&app, "proportion").as_deref(), Some("25"));
    assert_eq!(value(&app, "faces"), None);
    assert!(triangle_count(&app) <= 1728 / 4 + 2);
    // The browser lists the new triangle count.
    let t = texts(&mut h, &mut app);
    let count = format!("{} tris", triangle_count(&app));
    assert!(
        t.iter().any(|t| t.text.contains(&count)),
        "{count} in {:?}",
        t.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
}

#[test]
fn deviation_colours_the_converted_body_by_its_distance_from_the_mesh() {
    let analysis_keys = |frame: &crate::render::FrameData| -> Vec<u64> {
        frame
            .draws
            .iter()
            .map(|d| d.key)
            .filter(|k| k & (1 << 63) != 0)
            .collect()
    };
    let (mut h, mut app) = mesh_app();
    let mesh = cad_api::body_id_to_string(first_body(&app));
    let r = app
        .run("mesh.convert", json!({"body": mesh, "method": "faceted"}))
        .unwrap();
    let solid = r["feature"]["created"][0].as_str().unwrap().to_string();
    open_mesh_tab(&mut h, &mut app);
    let at = ribbon_button(&h, "Deviation Analysis").center();
    click(&mut h, &mut app, at);
    assert!(app.analysis_dialog.is_some(), "the dialog opens");
    let analyses = app.session.document.analyses();
    assert_eq!(analyses.len(), 1);
    let cad_doc::AnalysisKind::Deviation { reference, .. } = &analyses[0].kind else {
        panic!("a Deviation analysis");
    };
    assert_eq!(cad_api::body_id_to_string(*reference), mesh);
    let t = texts(&mut h, &mut app);
    assert!(has_text(&t, "Reference") && has_text(&t, "Tolerance"));
    // The frames above already uploaded the coloured mesh; a new tolerance
    // makes the next frame build it again, where the test can see it.
    let id = app.session.document.analyses()[0].id;
    app.run(
        "inspect.analysis_edit",
        json!({"analysis": id.0, "tolerance": 0.05}),
    )
    .unwrap();
    // The B-rep body lies on the mesh: all green. The mesh itself, the
    // reference, is not coloured.
    let colours = |app: &mut CadApp| {
        let frame = app.build_frame();
        let keys = analysis_keys(&frame);
        assert_eq!(keys.len(), 1, "only the converted body is coloured");
        let up = frame.uploads.iter().find(|u| u.key == keys[0]);
        let up = up.unwrap_or_else(|| panic!("the coloured mesh is uploaded"));
        let n = up.vertices.len();
        let green = |c: [f32; 4]| c[1] > 0.7 && c[0] < 0.3 && c[2] < 0.5;
        let greens = up.vertices.iter().filter(|v| green(v.color)).count();
        let reds = up.vertices.iter().filter(|v| v.color[0] > 0.85).count();
        let blues = up.vertices.iter().filter(|v| v.color[2] > 0.9).count();
        (n, greens, reds, blues)
    };
    let (n, greens, reds, blues) = colours(&mut app);
    assert!(
        n > 0 && greens == n && reds == 0 && blues == 0,
        "{n} {greens} {reds} {blues}"
    );
    // Moved 3 mm along the diagonal: the corner inside the mesh turns cold,
    // the ones outside turn warm, and none lies on the mesh any more.
    app.run(
        "model.move",
        json!({"bodies": [solid], "translation": [3, 3, 3]}),
    )
    .unwrap();
    let (n, greens, reds, blues) = colours(&mut app);
    assert!(
        greens == 0 && reds > 0 && blues > 0 && reds + blues == n,
        "{n} {greens} {reds} {blues}"
    );
    // The numbers are in the dialog and Cancel takes the colours away.
    let t = texts(&mut h, &mut app);
    assert!(
        t.iter()
            .any(|t| t.text.starts_with("Bodies from the reference")),
        "{:?}",
        t.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
    let cancel = marked(&h.ctx, ("analysis_dialog", "Cancel")).unwrap();
    click(&mut h, &mut app, cancel.center());
    assert!(app.session.document.analyses().is_empty());
    assert!(analysis_keys(&app.build_frame()).is_empty());
}

#[test]
fn generate_face_groups_dialog_creates_the_feature_and_ok_keeps_it() {
    let (mut h, mut app) = mesh_app();
    open_mesh_tab(&mut h, &mut app);
    let at = ribbon_button(&h, "Generate Face Groups").center();
    click(&mut h, &mut app, at);
    // The feature exists (live preview) and its dialog is open.
    let id = face_groups_feature(&app).expect("the Face Groups feature");
    assert!(matches!(
        app.dialog,
        Some(Dialog::FeatureEdit { id: d, created: true, .. }) if d == id
    ));
    assert_eq!(the_mesh_body(&app).mesh_groups.as_ref().unwrap().count, 6);
    let t = texts(&mut h, &mut app);
    for label in [
        "Mesh body",
        "Method",
        "Angle Threshold",
        "Minimum Face Group Size",
        "OK",
        "Cancel",
    ] {
        assert!(has_text(&t, label), "{label} in the dialog");
    }
    assert!(has_text(&t, "6 face groups"));
    // Type a new angle (100 degrees: the cube's 90 degree edges no longer
    // divide it) into the field; leaving the field applies it.
    let label = text_rect(&t, "Angle Threshold");
    click(
        &mut h,
        &mut app,
        egui::pos2(label.right() + 100.0, label.center().y),
    );
    h.app_frame_with(
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
    );
    h.app_frame_with(&mut app, vec![egui::Event::Text("100".into())]);
    // Clicking OK takes the focus off the field first (the edit is applied
    // on the frame the field loses focus), a second click confirms.
    let ok = text_rect(&texts(&mut h, &mut app), "OK");
    click(&mut h, &mut app, ok.center());
    assert_eq!(
        the_mesh_body(&app).mesh_groups.as_ref().unwrap().count,
        1,
        "the typed angle was applied"
    );
    if app.dialog.is_some() {
        let ok = text_rect(&texts(&mut h, &mut app), "OK");
        click(&mut h, &mut app, ok.center());
    }
    assert!(app.dialog.is_none(), "OK closes the dialog");
    assert_eq!(face_groups_feature(&app), Some(id), "OK keeps the feature");
    // The browser row says how many groups.
    let t = texts(&mut h, &mut app);
    assert!(
        t.iter()
            .any(|t| t.text.contains("mesh · 12 tris · 1 group")),
        "{:?}",
        t.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
}

#[test]
fn cancel_removes_the_face_groups_feature() {
    let (mut h, mut app) = mesh_app();
    open_mesh_tab(&mut h, &mut app);
    let at = ribbon_button(&h, "Generate Face Groups").center();
    click(&mut h, &mut app, at);
    assert!(face_groups_feature(&app).is_some());
    let cancel = text_rect(&texts(&mut h, &mut app), "Cancel");
    click(&mut h, &mut app, cancel.center());
    assert!(app.dialog.is_none());
    assert!(face_groups_feature(&app).is_none());
    assert!(the_mesh_body(&app).mesh_groups.is_none());
}

#[test]
fn editing_the_feature_opens_the_same_dialog_with_its_settings() {
    let (_h, mut app) = mesh_app();
    let body = cad_api::body_id_to_string(first_body(&app));
    app.run(
        "mesh.face_groups",
        json!({"body": body, "angle": 35.0, "min_size": 2.5}),
    )
    .unwrap();
    let id = face_groups_feature(&app).unwrap();
    let Dialog::FeatureEdit { fields, .. } = Dialog::feature_edit(&app.session, id, false) else {
        panic!("a feature dialog");
    };
    let value = |key: &str| {
        fields
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.value.clone())
    };
    assert_eq!(value("angle").as_deref(), Some("35"));
    assert_eq!(value("min_size").as_deref(), Some("2.5"));
    assert_eq!(value("targets"), Some(body.clone()));
    assert_eq!(value("method").as_deref(), Some("fast"));
    // The edit command takes what the dialog sends.
    app.run(
        "feature.edit",
        json!({"id": id.0, "changes": {"angle": 100.0, "targets": [body]}}),
    )
    .unwrap();
    assert_eq!(the_mesh_body(&app).mesh_groups.as_ref().unwrap().count, 1);
}

#[test]
fn convert_mesh_dialog_picks_the_method() {
    let (mut h, mut app) = mesh_app();
    open_mesh_tab(&mut h, &mut app);
    let at = ribbon_button(&h, "Convert Mesh").center();
    click(&mut h, &mut app, at);
    let t = texts(&mut h, &mut app);
    assert!(has_text(&t, "Mesh body") && has_text(&t, "Method"));
    // How far the mesh is from the result is in the dialog.
    assert!(
        t.iter().any(|t| t.text.starts_with("deviation max")),
        "{:?}",
        t.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
    let Some(Dialog::FeatureEdit { id, fields, .. }) = &app.dialog else {
        panic!("the Convert Mesh dialog");
    };
    let id = *id;
    assert!(matches!(
        app.session.document.feature(id).unwrap().kind,
        FeatureKind::ConvertMesh(_)
    ));
    assert_eq!(
        fields.iter().find(|f| f.key == "method").unwrap().value,
        "prismatic"
    );
    // A B-rep body came out of it, besides the mesh.
    let brep = |app: &CadApp| {
        app.session
            .document
            .bodies()
            .values()
            .filter(|b| !b.is_mesh())
            .count()
    };
    assert_eq!(brep(&app), 1);
    // Faceted through the edit command: a face per triangle.
    app.run(
        "feature.edit",
        json!({"id": id.0, "changes": {"method": "faceted"}}),
    )
    .unwrap();
    let faces = app
        .session
        .document
        .bodies()
        .values()
        .find(|b| !b.is_mesh())
        .unwrap()
        .faces
        .len();
    assert_eq!(faces, 12);
}

#[test]
fn mesh_info_reports_in_the_status_bar() {
    let (mut h, mut app) = mesh_app();
    open_mesh_tab(&mut h, &mut app);
    let at = ribbon_button(&h, "Mesh Info").center();
    click(&mut h, &mut app, at);
    assert!(app.status.contains("12 triangles"), "{}", app.status);
    assert!(app.status.contains("closed"), "{}", app.status);
}

#[test]
fn a_grouped_mesh_body_draws_each_group_in_its_own_colour() {
    let (_h, mut app) = mesh_app();
    let colours = |app: &mut CadApp| {
        let frame = app.build_frame();
        let key = app.scene.bodies.values().next().unwrap().key;
        let mut cols: Vec<[u32; 3]> = frame
            .draws
            .iter()
            .filter(|d| d.key == key)
            .map(|d| {
                let c = frame.objects[d.object as usize].color;
                [c[0].to_bits(), c[1].to_bits(), c[2].to_bits()]
            })
            .collect();
        let draws = cols.len();
        cols.sort();
        cols.dedup();
        (draws, cols.len())
    };
    // Without groups: one draw, the body colour.
    assert_eq!(colours(&mut app), (1, 1));
    let body = cad_api::body_id_to_string(first_body(&app));
    app.run("mesh.face_groups", json!({"body": body})).unwrap();
    // A cube has six faces: six groups, six colours.
    assert_eq!(colours(&mut app), (6, 6));
    // The groups are ranges of the one index buffer, covering all of it.
    let c = app.scene.bodies.values().next().unwrap();
    assert_eq!(c.groups.len(), 6);
    assert_eq!(c.groups.iter().map(|r| r.end - r.start).sum::<u32>(), 36);
    assert!(c.groups.windows(2).all(|w| w[0].end == w[1].start));
    // Selecting the body tints it whole, over its groups, which keep their
    // colours.
    let id = first_body(&app);
    app.session.selection.bodies.push(id);
    let frame = app.build_frame();
    let key = app.scene.bodies.values().next().unwrap().key;
    let selected = app.appearance.theme.highlight().selected;
    assert!(frame.highlights.iter().any(|d| {
        let c = frame.objects[d.object as usize].color;
        d.key == key && d.range.is_none() && c[..3] == selected[..3]
    }));
    assert_eq!(colours(&mut app), (6, 6));
}

#[test]
fn group_colours_are_well_separated() {
    use crate::scene::group_color;
    let hue = |c: [f32; 4]| {
        let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let d = mx - mn;
        let h = if mx == c[0] {
            ((c[1] - c[2]) / d).rem_euclid(6.0)
        } else if mx == c[1] {
            (c[2] - c[0]) / d + 2.0
        } else {
            (c[0] - c[1]) / d + 4.0
        };
        h / 6.0
    };
    let dist = |a: f32, b: f32| {
        let d = (a - b).abs();
        d.min(1.0 - d)
    };
    for i in 0..40u32 {
        let c = group_color(i);
        // Muted, not dark: shading stays readable.
        let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        assert!(mx > 0.75 && (mx - mn) < 0.45, "{i}: {c:?}");
        // Consecutive groups are far apart on the wheel.
        let next = group_color(i + 1);
        assert!(dist(hue(c), hue(next)) > 0.12, "{i}");
    }
    // The first sixteen are all different.
    for i in 0..16u32 {
        for j in i + 1..16 {
            assert!(
                dist(hue(group_color(i)), hue(group_color(j))) > 0.03,
                "{i} {j}"
            );
        }
    }
}

// ----- OBJ and 3MF go where STL goes -------------------------------------------

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("deuteriumcad-app-meshui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cube_obj() -> PathBuf {
    let path = temp_dir().join("cube.obj");
    let mut s = String::new();
    for i in 0..8u8 {
        s += &format!(
            "v {} {} {}\n",
            (i & 1) * 10,
            ((i >> 1) & 1) * 10,
            ((i >> 2) & 1) * 10
        );
    }
    for q in [
        [1, 3, 4, 2],
        [5, 6, 8, 7],
        [1, 2, 6, 5],
        [3, 7, 8, 4],
        [1, 5, 7, 3],
        [2, 4, 8, 6],
    ] {
        s += &format!("f {} {} {} {}\n", q[0], q[1], q[2], q[3]);
    }
    std::fs::write(&path, s).unwrap();
    path
}

fn cube_3mf() -> PathBuf {
    use cad_io::zip::{Compression, ZipWriter};
    let mut xml = String::from(
        r#"<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources><object id="1" name="Cube"><mesh><vertices>"#,
    );
    for i in 0..8u8 {
        xml += &format!(
            r#"<vertex x="{}" y="{}" z="{}"/>"#,
            (i & 1) * 10,
            ((i >> 1) & 1) * 10,
            ((i >> 2) & 1) * 10
        );
    }
    xml += "</vertices><triangles>";
    for q in [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ] {
        xml += &format!(r#"<triangle v1="{}" v2="{}" v3="{}"/>"#, q[0], q[1], q[2]);
        xml += &format!(r#"<triangle v1="{}" v2="{}" v3="{}"/>"#, q[0], q[2], q[3]);
    }
    xml += r#"</triangles></mesh></object></resources><build><item objectid="1"/></build></model>"#;
    let mut w = ZipWriter::new();
    w.add("3D/3dmodel.model", xml.as_bytes(), Compression::Stored)
        .unwrap();
    let path = temp_dir().join("cube.3mf");
    std::fs::write(&path, w.finish()).unwrap();
    path
}

#[test]
fn obj_and_3mf_files_open_as_mesh_bodies_like_stl() {
    for path in [cube_stl(), cube_obj(), cube_3mf()] {
        let (_h, mut app) = new_app(1.0);
        app.open_path(&path);
        let bodies = app.session.document.bodies();
        assert_eq!(bodies.len(), 1, "{}: {}", path.display(), app.status);
        let body = bodies.values().next().unwrap();
        assert!(body.is_mesh(), "{}", path.display());
        assert_eq!(
            body.mesh.as_ref().unwrap().triangle_count(),
            12,
            "{}",
            path.display()
        );
    }
}

#[test]
fn dropped_model_files_open_and_other_files_are_left_alone() {
    let (_h, mut app) = new_app(1.0);
    let files = vec![
        cube_obj(),
        cube_3mf(),
        PathBuf::from("drawing.svg"),
        PathBuf::from("notes.txt"),
    ];
    assert_eq!(app.open_dropped(&files), 2);
    assert_eq!(app.session.document.bodies().len(), 2);
}

/// Pictures of the MESH tab and the dialogs when `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_mesh_tab() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let (mut h, mut app) = mesh_app();
    open_mesh_tab(&mut h, &mut app);
    h.settle(&mut app, 2);
    let img = h.app_frame(&mut app);
    img.save_png(&dir.join("mesh-tab.png"), 1);
    let at = ribbon_button(&h, "Generate Face Groups").center();
    click(&mut h, &mut app, at);
    h.settle(&mut app, 2);
    h.app_frame(&mut app)
        .save_png(&dir.join("mesh-face-groups-dialog.png"), 1);
    let ok = text_rect(&texts(&mut h, &mut app), "OK");
    click(&mut h, &mut app, ok.center());
    let at = ribbon_button(&h, "Convert Mesh").center();
    click(&mut h, &mut app, at);
    h.settle(&mut app, 2);
    h.app_frame(&mut app)
        .save_png(&dir.join("mesh-convert-dialog.png"), 1);
}
