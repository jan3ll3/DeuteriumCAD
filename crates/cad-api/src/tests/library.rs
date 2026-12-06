//! The library commands: hubs, projects, folders, versions with
//! descriptions and milestones, open / save / save as latest / promote,
//! rename, move, copy, trash, upload (`docs/behaviour/data-panel.md`
//! LIB-01..LIB-14).

use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static N: AtomicU32 = AtomicU32::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!(
            "deuteriumcad-api-library-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }

    fn path(&self) -> String {
        self.0.display().to_string()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A session with one hub `Local` on a fresh folder and a project `P`.
fn session() -> (Temp, Session) {
    let t = Temp::new();
    let mut s = Session::new();
    run(
        &mut s,
        "library.add_hub",
        json!({"name": "Local", "path": t.path()}),
    );
    run(&mut s, "library.new_project", json!({"name": "P"}));
    (t, s)
}

fn names(v: &Value) -> Vec<String> {
    v["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_string())
        .collect()
}

fn feature_count(s: &mut Session) -> usize {
    run(s, "document.info", json!({}))["features"]
        .as_array()
        .unwrap()
        .len()
}

#[test]
fn hubs_are_added_listed_and_removed() {
    let t = Temp::new();
    let mut s = Session::new();
    assert!(
        execute(&mut s, "library.list", &json!({})).is_err(),
        "no hub yet"
    );
    let r = run(
        &mut s,
        "library.add_hub",
        json!({"name": "Local", "path": t.path()}),
    );
    assert_eq!(r["ok"], json!(true));
    assert!(t.0.join(".deuteriumcad-hub.ron").exists());
    let hubs = run(&mut s, "library.hubs", json!({}));
    assert_eq!(hubs["hubs"][0]["name"], json!("Local"));
    assert_eq!(hubs["hubs"][0]["kind"], json!("folder"));
    assert_eq!(hubs["design"], Value::Null);
    // A second hub on a missing folder: refused unless created.
    let missing = t.0.join("drive").display().to_string();
    assert!(
        execute(
            &mut s,
            "library.add_hub",
            &json!({"name": "Drive", "path": missing})
        )
        .is_err()
    );
    run(
        &mut s,
        "library.add_hub",
        json!({"name": "Drive", "path": missing, "create": true}),
    );
    assert_eq!(
        run(&mut s, "library.hubs", json!({}))["hubs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Two hubs: commands need 'hub'.
    assert!(execute(&mut s, "library.list", &json!({})).is_err());
    assert!(names(&run(&mut s, "library.list", json!({"hub": "Drive"}))).is_empty());
    run(&mut s, "library.remove_hub", json!({"name": "Drive"}));
    assert!(names(&run(&mut s, "library.list", json!({}))).is_empty());
    assert!(execute(&mut s, "library.remove_hub", &json!({"name": "Drive"})).is_err());
}

#[test]
fn projects_folders_pins_and_listing() {
    let (_t, mut s) = session();
    run(&mut s, "library.new_project", json!({"name": "Alpha"}));
    assert_eq!(
        names(&run(&mut s, "library.list", json!({}))),
        ["Alpha", "P"]
    );
    run(&mut s, "library.pin", json!({"project": "P"}));
    let l = run(&mut s, "library.list", json!({}));
    assert_eq!(names(&l), ["P", "Alpha"]);
    assert_eq!(l["entries"][0]["pinned"], json!(true));
    run(
        &mut s,
        "library.new_folder",
        json!({"path": "P", "name": "Parts"}),
    );
    let l = run(&mut s, "library.list", json!({"path": "P"}));
    assert_eq!(l["entries"][0]["kind"], json!("folder"));
    assert_eq!(l["entries"][0]["path"], json!("P/Parts"));
    assert!(
        execute(
            &mut s,
            "library.new_folder",
            &json!({"path": "P", "name": "Parts"})
        )
        .is_err()
    );
    assert!(execute(&mut s, "library.new_project", &json!({"name": "bad:name"})).is_err());
}

#[test]
fn first_save_makes_v1_and_later_saves_add_versions_with_milestones() {
    let (_t, mut s) = session();
    // Not in the library yet: a save needs a path.
    assert!(execute(&mut s, "library.save", &json!({})).is_err());
    assert!(
        execute(
            &mut s,
            "library.save",
            &json!({"path": "P/Plate", "milestone": "x"})
        )
        .is_err(),
        "no milestone on the first save"
    );
    let r = run(
        &mut s,
        "library.save",
        json!({"path": "P/Plate", "description": "first"}),
    );
    assert_eq!(r["version"]["label"], json!("v1"));
    assert_eq!(r["design"]["path"], json!("P/Plate"));
    assert_eq!(r["design"]["out_of_date"], json!(false));
    assert!(s.path.is_none());
    // The document now knows its design.
    let info = run(&mut s, "document.info", json!({}));
    assert_eq!(info["library"]["name"], json!("Plate"));
    // A change, then Save: v2 with a milestone.
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let r = run(
        &mut s,
        "library.save",
        json!({"description": "sketch added", "milestone": "Review"}),
    );
    assert_eq!(r["version"]["number"], json!(2));
    assert_eq!(r["version"]["milestone"], json!("Review"));
    let v = run(&mut s, "library.versions", json!({}));
    assert_eq!(v["latest"], json!(2));
    assert_eq!(v["versions"].as_array().unwrap().len(), 2);
    assert_eq!(v["versions"][0]["description"], json!("first"));
    let l = run(&mut s, "library.list", json!({"path": "P"}));
    assert_eq!(l["entries"][0]["kind"], json!("design"));
    assert_eq!(l["entries"][0]["latest"], json!(2));
    assert_eq!(l["entries"][0]["milestone"], json!(true));
    // Saving on top of another existing design by path is refused.
    run(&mut s, "library.save_as", json!({"path": "P/Other"}));
    assert!(execute(&mut s, "library.save", &json!({"path": "P/Plate"})).is_err());
    assert_eq!(
        run(&mut s, "document.info", json!({}))["library"]["name"],
        json!("Other")
    );
    // `milestone: true` flags without a name; `clear` removes it.
    run(&mut s, "library.save", json!({"milestone": true}));
    let v = run(&mut s, "library.versions", json!({}));
    assert_eq!(v["versions"][1]["milestone"], json!(""));
    run(
        &mut s,
        "library.set_milestone",
        json!({"version": 2, "clear": true}),
    );
    let v = run(&mut s, "library.versions", json!({}));
    assert_eq!(v["versions"][1]["milestone"], Value::Null);
    run(
        &mut s,
        "library.set_milestone",
        json!({"version": 1, "name": "Start", "description": "renamed"}),
    );
    let v = run(&mut s, "library.versions", json!({}));
    assert_eq!(v["versions"][0]["milestone"], json!("Start"));
    assert_eq!(v["versions"][0]["description"], json!("renamed"));
}

#[test]
fn opening_an_older_version_is_out_of_date_until_saved_as_latest() {
    let (_t, mut s) = session();
    run(&mut s, "library.save", json!({"path": "P/Plate"}));
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    run(&mut s, "library.save", json!({"description": "v2"}));
    run(&mut s, "sketch.create", json!({"plane": "XZ"}));
    run(&mut s, "library.save", json!({"description": "v3"}));
    assert_eq!(feature_count(&mut s), 2);
    // Open v1: no features, out of date.
    let r = run(
        &mut s,
        "library.open",
        json!({"path": "P/Plate", "version": 1}),
    );
    assert_eq!(r["design"]["version"], json!(1));
    assert_eq!(r["design"]["out_of_date"], json!(true));
    assert!(r["note"].as_str().unwrap().contains("out of date"));
    assert_eq!(feature_count(&mut s), 0);
    assert!(execute(&mut s, "library.save", &json!({"description": "x"})).is_err());
    // Save As Latest: v4 with v1's content plus an edit.
    run(&mut s, "sketch.create", json!({"plane": "YZ"}));
    let r = run(
        &mut s,
        "library.save_as_latest",
        json!({"description": "back to v1 + yz"}),
    );
    assert_eq!(r["version"]["number"], json!(4));
    assert_eq!(r["from_version"], json!(1));
    assert_eq!(r["design"]["out_of_date"], json!(false));
    let v = run(&mut s, "library.versions", json!({}));
    assert_eq!(v["versions"].as_array().unwrap().len(), 4);
    // Reopen latest: one feature.
    run(&mut s, "library.open", json!({"path": "P/Plate"}));
    assert_eq!(feature_count(&mut s), 1);
    assert!(
        execute(
            &mut s,
            "library.open",
            &json!({"path": "P/Plate", "version": 9})
        )
        .is_err()
    );
    assert!(execute(&mut s, "library.open", &json!({"path": "P/Nope"})).is_err());
}

#[test]
fn promote_appends_the_old_content_and_reloads_an_open_latest() {
    let (_t, mut s) = session();
    run(&mut s, "library.save", json!({"path": "P/Plate"}));
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    run(&mut s, "library.save", json!({"description": "v2"}));
    let r = run(
        &mut s,
        "library.promote",
        json!({"version": 1, "description": "undo the sketch", "milestone": "Base"}),
    );
    assert_eq!(r["version"]["number"], json!(3));
    assert_eq!(r["version"]["promoted_from"], json!(1));
    assert_eq!(r["reopened"], json!(true));
    assert_eq!(feature_count(&mut s), 0, "the document is v3 = v1 now");
    assert_eq!(r["design"]["version"], json!(3));
    // Promoting with a path while another document is open leaves it alone.
    run(&mut s, "document.new", json!({}));
    assert_eq!(
        run(&mut s, "document.info", json!({}))["library"],
        Value::Null
    );
    let r = run(
        &mut s,
        "library.promote",
        json!({"path": "P/Plate", "version": 2}),
    );
    assert_eq!(r["version"]["number"], json!(4));
    assert_eq!(r.get("reopened"), None);
}

#[test]
fn rename_move_copy_and_trash_follow_the_open_document() {
    let (t, mut s) = session();
    run(
        &mut s,
        "library.new_folder",
        json!({"path": "P", "name": "A"}),
    );
    run(&mut s, "library.save", json!({"path": "P/A/Plate"}));
    run(
        &mut s,
        "library.rename",
        json!({"path": "P/A/Plate", "name": "Plate2"}),
    );
    assert_eq!(
        run(&mut s, "document.info", json!({}))["library"]["path"],
        json!("P/A/Plate2")
    );
    run(
        &mut s,
        "library.rename",
        json!({"path": "P/A", "name": "B"}),
    );
    assert_eq!(
        run(&mut s, "document.info", json!({}))["library"]["path"],
        json!("P/B/Plate2")
    );
    run(
        &mut s,
        "library.move",
        json!({"path": "P/B/Plate2", "to": "P"}),
    );
    assert_eq!(
        run(&mut s, "document.info", json!({}))["library"]["path"],
        json!("P/Plate2")
    );
    // A save after all that lands in the moved design.
    let r = run(&mut s, "library.save", json!({"description": "moved"}));
    assert_eq!(r["version"]["number"], json!(2));
    let c = run(
        &mut s,
        "library.copy",
        json!({"path": "P/Plate2", "to": "P/B", "name": "Copy"}),
    );
    assert_eq!(c["entry"]["latest"], json!(2));
    // Trashing the open design: the document stays open, unattached.
    let tr = run(&mut s, "library.trash", json!({"path": "P/Plate2"}));
    assert_eq!(tr["trashed"]["original"], json!("P/Plate2"));
    assert_eq!(
        run(&mut s, "document.info", json!({}))["library"],
        Value::Null
    );
    let list = run(&mut s, "library.trash_list", json!({"project": "P"}));
    assert_eq!(list["entries"][0]["original"], json!("P/Plate2"));
    run(&mut s, "library.restore", json!({"path": "P/Plate2"}));
    assert_eq!(
        names(&run(&mut s, "library.list", json!({"path": "P"}))),
        ["B", "Plate2"]
    );
    run(&mut s, "library.trash", json!({"path": "P/B"}));
    run(&mut s, "library.delete", json!({"path": "P/B"}));
    assert!(
        run(&mut s, "library.trash_list", json!({"project": "P"}))["entries"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(t.0.join("P").join(".trash").exists());
    run(&mut s, "library.trash_project", json!({"project": "P"}));
    assert!(names(&run(&mut s, "library.list", json!({}))).is_empty());
}

#[test]
fn upload_takes_a_native_file_and_plain_files_stay_outside_the_library() {
    let (t, mut s) = session();
    // A plain document saved to disk is not a library design.
    let file = t.0.join("loose.cadt");
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    run(
        &mut s,
        "document.save",
        json!({"path": file.display().to_string()}),
    );
    assert_eq!(
        run(&mut s, "document.info", json!({}))["library"],
        Value::Null
    );
    let r = run(
        &mut s,
        "library.upload",
        json!({"path": "P", "file": file.display().to_string()}),
    );
    assert_eq!(r["path"], json!("P/loose"));
    assert_eq!(r["version"]["description"], json!("Uploaded"));
    assert!(
        execute(
            &mut s,
            "library.upload",
            &json!({"path": "P", "file": file.display().to_string()})
        )
        .is_err()
    );
    assert!(
        execute(
            &mut s,
            "library.upload",
            &json!({"path": "P", "file": "x.step"})
        )
        .is_err()
    );
    // Opening it from the library detaches from the file; document.open
    // from disk detaches from the library.
    run(&mut s, "library.open", json!({"path": "P/loose"}));
    assert!(s.path.is_none());
    assert_eq!(feature_count(&mut s), 1);
    run(
        &mut s,
        "document.open",
        json!({"path": file.display().to_string()}),
    );
    assert_eq!(
        run(&mut s, "document.info", json!({}))["library"],
        Value::Null
    );
    assert!(s.path.is_some());
}

#[test]
#[cfg(feature = "gdrive")]
fn a_google_drive_hub_without_a_sign_in_is_listed_with_its_problem() {
    let (_t, mut s) = session();
    // Added signed out: the tab exists, its store does not.
    let r = run(
        &mut s,
        "library.add_hub",
        json!({"name": "Drive", "kind": "gdrive", "client_id": "id", "account": "me@example.com"}),
    );
    assert_eq!(r["ok"], json!(false));
    assert!(r["error"].as_str().unwrap().contains("Google Drive"));
    let hubs = run(&mut s, "library.hubs", json!({}));
    let drive = hubs["hubs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["name"] == json!("Drive"))
        .unwrap();
    assert_eq!(drive["kind"], json!("gdrive"));
    assert_eq!(drive["account"], json!("me@example.com"));
    assert_eq!(drive["ok"], json!(false));
    // Using it is refused with the reason; the folder hub still works.
    assert!(execute(&mut s, "library.list", &json!({"hub": "Drive"})).is_err());
    assert!(execute(&mut s, "library.drive_tokens", &json!({"name": "Drive"})).is_err());
    assert!(execute(&mut s, "library.drive_finish", &json!({"name": "Drive"})).is_err());
    assert!(
        execute(
            &mut s,
            "library.add_hub",
            &json!({"name": "X", "kind": "box"})
        )
        .is_err()
    );
    assert_eq!(
        names(&run(&mut s, "library.list", json!({"hub": "Local"}))),
        ["P"]
    );
    run(&mut s, "library.remove_hub", json!({"name": "Drive"}));
    assert_eq!(
        run(&mut s, "library.hubs", json!({}))["hubs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
