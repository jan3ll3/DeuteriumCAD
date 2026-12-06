//! Mesh bodies in the application: drawn, picked as a whole, listed with
//! their triangle count.

use crate::headless::new_app;
use crate::pick;
use cad_math::DVec3;
use serde_json::json;

/// A 10 mm cube as a binary STL.
pub(crate) fn cube_stl() -> std::path::PathBuf {
    let v = |x: u8, y: u8, z: u8| [x as f32 * 10.0, y as f32 * 10.0, z as f32 * 10.0];
    let quads = [
        [v(0, 0, 0), v(0, 1, 0), v(1, 1, 0), v(1, 0, 0)],
        [v(0, 0, 1), v(1, 0, 1), v(1, 1, 1), v(0, 1, 1)],
        [v(0, 0, 0), v(1, 0, 0), v(1, 0, 1), v(0, 0, 1)],
        [v(0, 1, 0), v(0, 1, 1), v(1, 1, 1), v(1, 1, 0)],
        [v(0, 0, 0), v(0, 0, 1), v(0, 1, 1), v(0, 1, 0)],
        [v(1, 0, 0), v(1, 1, 0), v(1, 1, 1), v(1, 0, 1)],
    ];
    let mut bytes = vec![0u8; 80];
    bytes.extend_from_slice(&12u32.to_le_bytes());
    for q in quads {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            bytes.extend_from_slice(&[0u8; 12]);
            for p in t {
                for x in p {
                    bytes.extend_from_slice(&x.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&[0u8; 2]);
        }
    }
    let dir = std::env::temp_dir().join(format!("deuteriumcad-app-mesh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A file per call: tests run in parallel and would otherwise read a
    // file another test is rewriting.
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("cube-{n}.stl"));
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn a_mesh_body_is_drawn_picked_whole_and_listed_with_its_triangles() {
    let (mut h, mut app) = new_app(1.0);
    app.run("io.import", json!({"path": cube_stl().to_str().unwrap()}))
        .unwrap();
    app.run("view.fit", json!({})).unwrap();
    h.settle(&mut app, 3);
    app.sync_scene();
    let (id, cached) = app
        .scene
        .bodies
        .iter()
        .next()
        .expect("the mesh is in the scene");
    assert!(cached.faces.is_empty());
    assert!(!cached.loose.is_empty());
    assert_eq!(cached.indices.len(), 36);
    // The middle of the cube picks the body, with no face.
    let (px, _) = app
        .camera
        .project(DVec3::new(5.0, 5.0, 5.0))
        .expect("the cube is in view");
    let hit = pick::pick(&app.scene, &app.camera, px, &|_| false, 0.0).expect("a hit");
    assert_eq!(hit.body, *id);
    assert!(hit.face.is_none() && hit.edge.is_none());
    // The browser row says it is a mesh.
    let texts = h.app_texts_with(&mut app, Vec::new());
    assert!(
        texts.iter().any(|t| t.text.contains("mesh · 12 tris")),
        "{:?}",
        texts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
}
