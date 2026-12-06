use super::{DriveStore, MemoryDrive, parse_rfc3339, to_rfc3339};
use crate::{EntryKind, LibPath, LibraryError, Store};
use std::sync::Arc;

fn p(s: &str) -> LibPath {
    LibPath::parse(s).unwrap()
}

fn hub() -> (Arc<MemoryDrive>, DriveStore) {
    let drive = Arc::new(MemoryDrive::new());
    let api = Box::new(SharedDrive(Arc::clone(&drive)));
    (
        drive,
        DriveStore::new("Drive", api, None, "DeuteriumCAD Library"),
    )
}

/// The mock behind an `Arc`, so a test can inspect it while the store owns
/// a transport.
struct SharedDrive(Arc<MemoryDrive>);

impl super::Transport for SharedDrive {
    fn list(&self, q: &str) -> crate::LibraryResult<Vec<serde_json::Value>> {
        self.0.list(q)
    }
    fn get(&self, id: &str) -> crate::LibraryResult<serde_json::Value> {
        self.0.get(id)
    }
    fn create(
        &self,
        meta: serde_json::Value,
        content: Option<&[u8]>,
    ) -> crate::LibraryResult<serde_json::Value> {
        self.0.create(meta, content)
    }
    fn update(
        &self,
        id: &str,
        meta: serde_json::Value,
        content: Option<&[u8]>,
        add_parent: Option<&str>,
        remove_parent: Option<&str>,
    ) -> crate::LibraryResult<serde_json::Value> {
        self.0.update(id, meta, content, add_parent, remove_parent)
    }
    fn download(&self, id: &str) -> crate::LibraryResult<Vec<u8>> {
        self.0.download(id)
    }
    fn delete(&self, id: &str) -> crate::LibraryResult<()> {
        self.0.delete(id)
    }
}

#[test]
fn the_root_folder_is_created_once_under_my_drive() {
    let (drive, s) = hub();
    assert!(s.list(&LibPath::ROOT).unwrap().is_empty());
    assert_eq!(drive.names_under("root"), ["DeuteriumCAD Library"]);
    s.new_project("P").unwrap();
    assert_eq!(drive.names_under("root"), ["DeuteriumCAD Library"]);
    assert_eq!(s.list(&LibPath::ROOT).unwrap()[0].name, "P");
}

#[test]
fn projects_folders_and_designs_round_trip() {
    let (drive, s) = hub();
    s.new_project("P").unwrap();
    s.new_project("alpha").unwrap();
    s.pin("P", true).unwrap();
    let l = s.list(&LibPath::ROOT).unwrap();
    assert_eq!(
        l.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["P", "alpha"]
    );
    assert_eq!(l[0].kind, EntryKind::Project { pinned: true });
    s.new_folder(&p("P"), "A").unwrap();
    assert!(matches!(
        s.new_folder(&p("P"), "A"),
        Err(LibraryError::Exists(_))
    ));
    let d = p("P/A/Plate");
    let v1 = s.save_version(&d, b"one", "first", None).unwrap();
    assert_eq!(v1.number, 1);
    let v2 = s
        .save_version(&d, b"two", "second", Some("Review"))
        .unwrap();
    assert_eq!(v2.number, 2);
    assert_eq!(s.read_version(&d, 1).unwrap(), b"one");
    assert_eq!(s.read_version(&d, 2).unwrap(), b"two");
    assert!(matches!(
        s.read_version(&d, 3),
        Err(LibraryError::NotFound(_))
    ));
    let meta = s.versions(&d).unwrap();
    assert_eq!(meta.name, "Plate");
    assert_eq!(meta.versions.len(), 2);
    // The listing reads the folder's summary properties: no downloads.
    let before = drive.calls();
    let l = s.list(&p("P/A")).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(
        l[0].kind,
        EntryKind::Design {
            latest: 2,
            milestone: true,
            versions: 2
        }
    );
    assert_eq!(l[0].updated, v2.time);
    assert!(drive.calls() - before <= 3, "{}", drive.calls() - before);
    // Milestones.
    s.set_milestone(&d, 2, None, Some("second (no flag)"))
        .unwrap();
    assert!(!matches!(
        s.list(&p("P/A")).unwrap()[0].kind,
        EntryKind::Design {
            milestone: true,
            ..
        }
    ));
    let v = s.set_milestone(&d, 1, Some("Start"), None).unwrap();
    assert_eq!(v.milestone.as_deref(), Some("Start"));
    // Promote.
    let v3 = s.promote(&d, 1, "back", None).unwrap();
    assert_eq!((v3.number, v3.promoted_from), (3, Some(1)));
    assert_eq!(s.read_version(&d, 3).unwrap(), b"one");
    // Wrong places.
    assert!(matches!(s.list(&d), Err(LibraryError::Invalid(_))));
    assert!(matches!(
        s.save_version(&p("P/A"), b"x", "", None),
        Err(LibraryError::Exists(_))
    ));
    assert!(matches!(
        s.save_version(&p("Q/X"), b"x", "", None),
        Err(LibraryError::NotFound(_))
    ));
    assert!(matches!(
        s.entry(&p("P/Nope")),
        Err(LibraryError::NotFound(_))
    ));
}

#[test]
fn rename_move_copy_trash_restore_delete() {
    let (drive, s) = hub();
    s.new_project("P").unwrap();
    s.new_project("Q").unwrap();
    s.new_folder(&p("P"), "A").unwrap();
    let d = p("P/A/Plate");
    s.save_version(&d, b"one", "", None).unwrap();
    s.save_version(&d, b"two", "", None).unwrap();
    let e = s.rename(&d, "Plate2").unwrap();
    assert_eq!(e.path, p("P/A/Plate2"));
    assert_eq!(s.versions(&p("P/A/Plate2")).unwrap().name, "Plate2");
    s.rename(&p("P/A"), "B").unwrap();
    assert_eq!(s.read_version(&p("P/B/Plate2"), 2).unwrap(), b"two");
    let e = s.move_item(&p("P/B/Plate2"), &p("Q")).unwrap();
    assert_eq!(e.path, p("Q/Plate2"));
    assert!(s.list(&p("P/B")).unwrap().is_empty());
    let e = s
        .copy_item(&p("Q/Plate2"), &p("P/B"), Some("Copy"))
        .unwrap();
    assert_eq!(e.path, p("P/B/Copy"));
    assert_eq!(s.read_version(&p("P/B/Copy"), 1).unwrap(), b"one");
    assert_eq!(s.versions(&p("P/B/Copy")).unwrap().name, "Copy");
    assert_eq!(s.read_version(&p("Q/Plate2"), 2).unwrap(), b"two");
    assert!(matches!(
        s.copy_item(&p("Q/Plate2"), &p("P/B"), Some("Copy")),
        Err(LibraryError::Exists(_))
    ));
    s.copy_item(&p("P/B"), &p("Q"), None).unwrap();
    assert_eq!(s.read_version(&p("Q/B/Copy"), 2).unwrap(), b"two");
    // Trash a design and its folder, restore the design (folder recreated),
    // delete the folder forever.
    let t = s.trash(&p("P/B/Copy")).unwrap();
    assert_eq!(t.original, p("P/B/Copy"));
    assert!(s.list(&p("P/B")).unwrap().is_empty());
    s.trash(&p("P/B")).unwrap();
    let trash = s.list_trash("P").unwrap();
    assert_eq!(trash.len(), 2);
    assert!(
        trash
            .iter()
            .any(|t| t.original == p("P/B/Copy") && t.entry.is_design())
    );
    let e = s.restore("P", &p("P/B/Copy")).unwrap();
    assert_eq!(e.path, p("P/B/Copy"));
    assert_eq!(s.read_version(&p("P/B/Copy"), 1).unwrap(), b"one");
    assert!(matches!(
        s.restore("P", &p("P/B")),
        Err(LibraryError::Exists(_))
    ));
    s.delete_forever("P", &p("P/B")).unwrap();
    assert!(s.list_trash("P").unwrap().is_empty());
    assert!(matches!(
        s.delete_forever("P", &p("P/B")),
        Err(LibraryError::NotFound(_))
    ));
    s.trash_project("Q").unwrap();
    assert_eq!(s.list(&LibPath::ROOT).unwrap().len(), 1);
    assert!(drive.calls() > 0);
}

#[test]
fn times_round_trip() {
    assert_eq!(parse_rfc3339("2026-10-09T08:38:12.345Z"), 1_791_535_092);
    assert_eq!(to_rfc3339(1_791_535_092), "2026-10-09T08:38:12Z");
    assert_eq!(parse_rfc3339("junk"), 0);
}

#[test]
fn drive_versions_hold_bytes_and_report_sizes() {
    let (_drive, s) = hub();
    s.new_project("P").unwrap();
    let d = p("P/Plate");
    let bytes: Vec<u8> = vec![b'P', b'K', 0, 0xff, 0xfe, 0x80, 0xc3, 0x28];
    let v1 = s.save_version(&d, &bytes, "binary", None).unwrap();
    assert_eq!(v1.size, 8);
    assert_eq!(s.read_version(&d, 1).unwrap(), bytes);
    s.promote(&d, 1, "again", None).unwrap();
    assert_eq!(s.read_version(&d, 2).unwrap(), bytes);
    assert_eq!(s.versions(&d).unwrap().total_size(), 16);
}
