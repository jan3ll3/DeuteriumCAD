use crate::folder::{DESIGN_DIR_EXT, FolderStore, HUB_FILE, PROJECT_FILE};
use crate::{EntryKind, LibPath, LibraryError, Store, check_name, format_time};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static N: AtomicU32 = AtomicU32::new(0);

/// A fresh temporary directory, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!(
            "deuteriumcad-library-{}-{n}-{}",
            std::process::id(),
            crate::now()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn hub() -> (Temp, FolderStore) {
    let t = Temp::new();
    let s = FolderStore::open("Local", &t.0).unwrap();
    (t, s)
}

fn p(s: &str) -> LibPath {
    LibPath::parse(s).unwrap()
}

#[test]
fn opening_a_folder_marks_it_as_a_hub_and_lists_nothing() {
    let (t, s) = hub();
    assert!(t.0.join(HUB_FILE).exists());
    assert_eq!(s.name(), "Local");
    assert!(s.list(&LibPath::ROOT).unwrap().is_empty());
    assert!(matches!(
        FolderStore::open("x", &t.0.join("missing")),
        Err(LibraryError::NotFound(_))
    ));
}

#[test]
fn projects_and_folders_are_created_listed_and_pinned() {
    let (t, s) = hub();
    s.new_project("Bracket").unwrap();
    s.new_project("alpha").unwrap();
    assert!(t.0.join("Bracket").join(PROJECT_FILE).exists());
    let names = |v: Vec<crate::Entry>| v.into_iter().map(|e| e.name).collect::<Vec<_>>();
    assert_eq!(names(s.list(&LibPath::ROOT).unwrap()), ["alpha", "Bracket"]);
    s.pin("Bracket", true).unwrap();
    let l = s.list(&LibPath::ROOT).unwrap();
    assert_eq!(l[0].name, "Bracket");
    assert_eq!(l[0].kind, EntryKind::Project { pinned: true });
    assert!(matches!(
        s.new_project("Bracket"),
        Err(LibraryError::Exists(_))
    ));
    assert!(matches!(
        s.new_project("bad/name"),
        Err(LibraryError::InvalidName(..))
    ));
    s.new_folder(&p("Bracket"), "Rev B").unwrap();
    s.new_folder(&p("Bracket/Rev B"), "Parts").unwrap();
    let l = s.list(&p("Bracket")).unwrap();
    assert_eq!(names(l), ["Rev B"]);
    assert_eq!(
        s.entry(&p("Bracket/Rev B/Parts")).unwrap().kind,
        EntryKind::Folder
    );
    assert!(matches!(
        s.new_folder(&LibPath::ROOT, "x"),
        Err(LibraryError::Invalid(_))
    ));
    assert!(matches!(
        s.new_folder(&p("Nope"), "x"),
        Err(LibraryError::NotFound(_))
    ));
}

#[test]
fn a_design_is_saved_as_numbered_versions_with_milestones() {
    let (t, s) = hub();
    s.new_project("P").unwrap();
    let d = p("P/Plate");
    let v1 = s.save_version(&d, b"doc one", "first", None).unwrap();
    assert_eq!((v1.number, v1.label().as_str()), (1, "v1"));
    assert!(
        t.0.join("P")
            .join(format!("Plate.{DESIGN_DIR_EXT}"))
            .join("v1.cadt")
            .exists()
    );
    let v2 = s
        .save_version(&d, b"doc two", "added holes", Some("Review"))
        .unwrap();
    assert_eq!(v2.number, 2);
    assert_eq!(v2.milestone.as_deref(), Some("Review"));
    assert!(!v2.author.is_empty());
    let meta = s.versions(&d).unwrap();
    assert_eq!(meta.name, "Plate");
    assert_eq!(meta.versions.len(), 2);
    assert_eq!(s.read_version(&d, 1).unwrap(), b"doc one");
    assert_eq!(s.read_version(&d, 2).unwrap(), b"doc two");
    assert!(matches!(
        s.read_version(&d, 3),
        Err(LibraryError::NotFound(_))
    ));
    // The listing shows the latest version and its flag.
    let l = s.list(&p("P")).unwrap();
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
    // A design path is not a folder.
    assert!(matches!(s.list(&d), Err(LibraryError::Invalid(_))));
    // Milestones can be set later and cleared.
    let v = s
        .set_milestone(&d, 1, Some(""), Some("first (renamed)"))
        .unwrap();
    assert_eq!(
        (v.milestone.as_deref(), v.description.as_str()),
        (Some(""), "first (renamed)")
    );
    let v = s.set_milestone(&d, 2, None, None).unwrap();
    assert_eq!(v.milestone, None);
    assert!(!matches!(
        s.list(&p("P")).unwrap()[0].kind,
        EntryKind::Design {
            milestone: true,
            ..
        }
    ));
    // A design cannot be saved on top of a folder or outside a project.
    s.new_folder(&p("P"), "Sub").unwrap();
    assert!(matches!(
        s.save_version(&p("P/Sub"), b"x", "", None),
        Err(LibraryError::Exists(_))
    ));
    assert!(matches!(
        s.save_version(&p("Plate"), b"x", "", None),
        Err(LibraryError::Invalid(_))
    ));
    assert!(matches!(
        s.save_version(&p("Q/Plate"), b"x", "", None),
        Err(LibraryError::NotFound(_))
    ));
}

#[test]
fn promoting_an_older_version_appends_its_content_as_the_latest() {
    let (_t, s) = hub();
    s.new_project("P").unwrap();
    let d = p("P/Plate");
    for i in 1..=3 {
        s.save_version(&d, format!("doc {i}").as_bytes(), &format!("v{i}"), None)
            .unwrap();
    }
    let v4 = s.promote(&d, 2, "back to two", Some("Keep")).unwrap();
    assert_eq!((v4.number, v4.promoted_from), (4, Some(2)));
    assert_eq!(s.read_version(&d, 4).unwrap(), b"doc 2");
    assert_eq!(s.read_version(&d, 3).unwrap(), b"doc 3");
    let meta = s.versions(&d).unwrap();
    assert_eq!(
        meta.versions.iter().map(|v| v.number).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    assert_eq!(meta.latest().unwrap().milestone.as_deref(), Some("Keep"));
}

#[test]
fn rename_move_and_copy_keep_the_history() {
    let (_t, s) = hub();
    s.new_project("P").unwrap();
    s.new_project("Q").unwrap();
    s.new_folder(&p("P"), "A").unwrap();
    let d = p("P/A/Plate");
    s.save_version(&d, b"one", "", None).unwrap();
    s.save_version(&d, b"two", "", None).unwrap();
    // Rename the design.
    let e = s.rename(&d, "Plate2").unwrap();
    assert_eq!(e.path, p("P/A/Plate2"));
    assert_eq!(s.versions(&p("P/A/Plate2")).unwrap().name, "Plate2");
    assert_eq!(s.read_version(&p("P/A/Plate2"), 2).unwrap(), b"two");
    assert!(matches!(s.entry(&d), Err(LibraryError::NotFound(_))));
    // Rename the folder: the design follows.
    s.rename(&p("P/A"), "B").unwrap();
    assert_eq!(s.read_version(&p("P/B/Plate2"), 1).unwrap(), b"one");
    // Move the design into the other project.
    let e = s.move_item(&p("P/B/Plate2"), &p("Q")).unwrap();
    assert_eq!(e.path, p("Q/Plate2"));
    assert!(s.list(&p("P/B")).unwrap().is_empty());
    assert_eq!(s.versions(&p("Q/Plate2")).unwrap().versions.len(), 2);
    // Copy it back under a new name: both exist with full histories.
    let e = s
        .copy_item(&p("Q/Plate2"), &p("P/B"), Some("Copy"))
        .unwrap();
    assert_eq!(e.path, p("P/B/Copy"));
    assert_eq!(s.versions(&p("P/B/Copy")).unwrap().name, "Copy");
    assert_eq!(s.read_version(&p("P/B/Copy"), 2).unwrap(), b"two");
    assert_eq!(s.read_version(&p("Q/Plate2"), 2).unwrap(), b"two");
    // Name clashes and self-moves are refused.
    assert!(matches!(
        s.copy_item(&p("Q/Plate2"), &p("P/B"), Some("Copy")),
        Err(LibraryError::Exists(_))
    ));
    assert!(matches!(
        s.move_item(&p("P/B"), &p("P/B")),
        Err(LibraryError::Invalid(_))
    ));
    assert!(matches!(
        s.move_item(&p("P"), &p("Q")),
        Err(LibraryError::Invalid(_))
    ));
    // Copy a folder with its designs.
    s.copy_item(&p("P/B"), &p("Q"), None).unwrap();
    assert_eq!(s.read_version(&p("Q/B/Copy"), 1).unwrap(), b"one");
}

#[test]
fn trash_restore_and_delete_forever() {
    let (_t, s) = hub();
    s.new_project("P").unwrap();
    s.new_folder(&p("P"), "A").unwrap();
    let d = p("P/A/Plate");
    s.save_version(&d, b"one", "", None).unwrap();
    let t = s.trash(&d).unwrap();
    assert_eq!(t.original, d);
    assert!(s.list(&p("P/A")).unwrap().is_empty());
    let trash = s.list_trash("P").unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].original, d);
    assert!(trash[0].entry.is_design());
    // Trash the folder too (now empty), then restore the design: its folder
    // is recreated.
    s.trash(&p("P/A")).unwrap();
    assert_eq!(s.list_trash("P").unwrap().len(), 2);
    let e = s.restore("P", &d).unwrap();
    assert_eq!(e.path, d);
    assert_eq!(s.read_version(&d, 1).unwrap(), b"one");
    assert_eq!(s.list_trash("P").unwrap().len(), 1);
    // Restoring the folder now collides with the recreated one.
    assert!(matches!(
        s.restore("P", &p("P/A")),
        Err(LibraryError::Exists(_))
    ));
    s.delete_forever("P", &p("P/A")).unwrap();
    assert!(s.list_trash("P").unwrap().is_empty());
    assert!(matches!(
        s.delete_forever("P", &p("P/A")),
        Err(LibraryError::NotFound(_))
    ));
    // Trashing a project moves it out of the list.
    s.trash_project("P").unwrap();
    assert!(s.list(&LibPath::ROOT).unwrap().is_empty());
    assert!(matches!(s.list_trash("P"), Err(LibraryError::NotFound(_))));
}

#[test]
fn names_and_paths_are_checked() {
    assert!(check_name("Plate v2").is_ok());
    for bad in [
        "", " x", "x ", ".hidden", "x.", "a:b", "a*b", "a\"b", "a|b", "a\nb",
    ] {
        assert!(check_name(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        p("/P/A//B/"),
        LibPath(vec!["P".into(), "A".into(), "B".into()])
    );
    assert!(LibPath::parse("P/.hidden").is_err());
    assert_eq!(p("P/A/B").parent(), p("P/A"));
    assert_eq!(p("P/A").join("B").to_string(), "P/A/B");
    assert!(p("P/A/B").starts_with(&p("P/A")));
    assert!(!p("P/A").starts_with(&p("P/A/B")));
    assert_eq!(format_time(0), "1970-01-01 00:00");
    assert_eq!(format_time(1_791_000_000), "2026-10-03 04:00");
}

#[test]
fn versions_hold_arbitrary_bytes() {
    let (_t, s) = hub();
    s.new_project("P").unwrap();
    let d = p("P/Plate");
    // A ZIP-like container: not UTF-8, with NULs and a trailing newline.
    let bytes: Vec<u8> = vec![
        b'P', b'K', 3, 4, 0, 0, 0xff, 0xfe, 0x80, 0xc3, 0x28, b'\r', b'\n',
    ];
    assert!(std::str::from_utf8(&bytes).is_err());
    s.save_version(&d, &bytes, "binary", None).unwrap();
    assert_eq!(s.read_version(&d, 1).unwrap(), bytes);
    // Promote and copy carry the bytes and the sizes along.
    let v2 = s.promote(&d, 1, "again", None).unwrap();
    assert_eq!(v2.size, bytes.len() as u64);
    assert_eq!(s.read_version(&d, 2).unwrap(), bytes);
    s.copy_item(&d, &p("P"), Some("Copy")).unwrap();
    assert_eq!(s.read_version(&p("P/Copy"), 2).unwrap(), bytes);
    let meta = s.versions(&p("P/Copy")).unwrap();
    assert!(meta.versions.iter().all(|v| v.size == bytes.len() as u64));
}

#[test]
fn saving_records_the_size_and_the_design_totals_them() {
    let (_t, s) = hub();
    s.new_project("P").unwrap();
    let d = p("P/Plate");
    let v1 = s.save_version(&d, &[7; 1234], "", None).unwrap();
    let v2 = s.save_version(&d, &[7; 100], "", None).unwrap();
    assert_eq!((v1.size, v2.size), (1234, 100));
    let meta = s.versions(&d).unwrap();
    assert_eq!(meta.version(1).unwrap().size, 1234);
    assert_eq!(meta.total_size(), 1334);
    // A milestone edit keeps the sizes.
    s.set_milestone(&d, 1, Some("M"), None).unwrap();
    assert_eq!(s.versions(&d).unwrap().total_size(), 1334);
}

#[test]
fn an_old_entry_without_a_size_gets_it_from_the_file() {
    let (t, s) = hub();
    s.new_project("P").unwrap();
    let d = p("P/Plate");
    s.save_version(&d, &[1; 321], "old", None).unwrap();
    // Metadata as written before sizes existed: no `size` field at all.
    let dir = t.0.join("P").join(format!("Plate.{DESIGN_DIR_EXT}"));
    let meta_file = dir.join("design.ron");
    let text = std::fs::read_to_string(&meta_file).unwrap();
    let old: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("size:"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_ne!(old, text);
    std::fs::write(&meta_file, &old).unwrap();
    assert_eq!(s.versions(&d).unwrap().version(1).unwrap().size, 321);
    // Listing did not rewrite the metadata file.
    assert_eq!(std::fs::read_to_string(&meta_file).unwrap(), old);
}

#[test]
fn format_size_is_human_readable() {
    use crate::format_size;
    assert_eq!(format_size(0), "0 B");
    assert_eq!(format_size(999), "999 B");
    assert_eq!(format_size(1000), "1.0 KB");
    assert_eq!(format_size(12_400), "12.4 KB");
    assert_eq!(format_size(999_999), "1.0 MB");
    assert_eq!(format_size(3_100_000), "3.1 MB");
    assert_eq!(format_size(5_000_000_000), "5.0 GB");
}
