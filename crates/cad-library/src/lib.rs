//! The design library: the Data Panel model over plain storage.
//!
//! A [`Hub`] is one storage location (a folder on a local disk or a mapped
//! network drive today; a cloud drive later). A hub holds **projects**, which
//! hold **folders** and **designs**; a design is a numbered list of
//! **versions** (`v1`, `v2`, ...), each an immutable copy of the document
//! with a description, an author and a time, and optionally flagged as a
//! **milestone**. The [`Store`] trait is the whole behaviour the Data Panel
//! and the `library.*` commands need; [`folder::FolderStore`] implements it
//! on a directory tree. See `docs/behaviour/data-panel.md`.
//!
//! The crate knows nothing about documents: a version is a byte string (the
//! native `.cadt` container), so it has no geometry dependencies and the same store
//! can hold anything else a hub may carry later.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

pub mod folder;
pub mod gdrive;
#[cfg(test)]
mod tests;

/// Errors of the library.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    /// A name a file system (or a reader) cannot take.
    #[error("invalid name '{0}': {1}")]
    InvalidName(String, &'static str),
    /// The path names nothing.
    #[error("'{0}' does not exist")]
    NotFound(String),
    /// Something with that name is already there.
    #[error("'{0}' already exists")]
    Exists(String),
    /// The operation does not apply to that kind of entry.
    #[error("{0}")]
    Invalid(String),
    /// The storage failed.
    #[error("storage error: {0}")]
    Io(#[from] std::io::Error),
    /// Metadata could not be read or written.
    #[error("metadata error: {0}")]
    Format(String),
}

/// Result of a library operation.
pub type LibraryResult<T> = Result<T, LibraryError>;

/// Where a hub keeps its data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HubKind {
    /// A directory tree: a local folder or a mapped / networked drive.
    Folder {
        /// The root directory (holds the projects).
        root: PathBuf,
    },
    /// A Google Drive, through its API (feature `gdrive`): the projects
    /// live in a folder under My Drive.
    GoogleDrive {
        /// Name of that folder (created on first use).
        root_name: String,
        /// Its id once known, or the id of any folder to use instead.
        root_id: Option<String>,
        /// The Google account (for the tab's subtitle; the tokens are kept
        /// by the application).
        account: String,
    },
}

/// A configured storage location, shown as a tab of the Data Panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hub {
    /// The tab's name (unique among the hubs).
    pub name: String,
    /// Where it is.
    pub kind: HubKind,
}

/// A path inside a hub: the project, then the folders, then (for a design
/// path) the design name. The root is the empty path.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LibPath(pub Vec<String>);

impl LibPath {
    /// The hub root (the project list).
    pub const ROOT: LibPath = LibPath(Vec::new());

    /// Parses `Project/Folder/Name`; empty segments are dropped, so `""` and
    /// `"/"` are the root. Each segment must be a valid name.
    pub fn parse(s: &str) -> LibraryResult<Self> {
        let mut out = Vec::new();
        for seg in s.split(['/', '\\']) {
            let seg = seg.trim();
            if seg.is_empty() {
                continue;
            }
            check_name(seg)?;
            out.push(seg.to_string());
        }
        Ok(LibPath(out))
    }

    /// Is this the hub root?
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The project of the path (its first segment).
    pub fn project(&self) -> Option<&str> {
        self.0.first().map(String::as_str)
    }

    /// The last segment.
    pub fn name(&self) -> Option<&str> {
        self.0.last().map(String::as_str)
    }

    /// The path without its last segment.
    pub fn parent(&self) -> LibPath {
        let mut p = self.clone();
        p.0.pop();
        p
    }

    /// The path with `name` appended.
    pub fn join(&self, name: &str) -> LibPath {
        let mut p = self.clone();
        p.0.push(name.to_string());
        p
    }

    /// The path with a different last segment.
    pub fn with_name(&self, name: &str) -> LibPath {
        self.parent().join(name)
    }

    /// Does `self` start with `prefix` (or equal it)?
    pub fn starts_with(&self, prefix: &LibPath) -> bool {
        self.0.len() >= prefix.0.len() && self.0[..prefix.0.len()] == prefix.0[..]
    }
}

impl fmt::Display for LibPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.join("/"))
    }
}

/// Characters a name may not contain (the union of what Windows and the
/// cloud drives refuse).
pub const FORBIDDEN: &[char] = &['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// Validates a project, folder or design name.
pub fn check_name(name: &str) -> LibraryResult<()> {
    let bad = |why| Err(LibraryError::InvalidName(name.to_string(), why));
    if name.trim().is_empty() {
        return bad("empty");
    }
    if name != name.trim() {
        return bad("leading or trailing spaces");
    }
    if name.starts_with('.') {
        return bad("starts with a dot");
    }
    if name.ends_with('.') {
        return bad("ends with a dot");
    }
    if name.chars().any(|c| c.is_control()) {
        return bad("control character");
    }
    if let Some(c) = name.chars().find(|c| FORBIDDEN.contains(c)) {
        let _ = c;
        return bad("contains one of / \\ : * ? \" < > |");
    }
    if name.len() > 200 {
        return bad("longer than 200 bytes");
    }
    Ok(())
}

/// What an entry of a listing is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    /// A project (only at the root).
    Project {
        /// Pinned projects are listed first.
        pinned: bool,
    },
    /// A folder inside a project.
    Folder,
    /// A design with its latest version.
    Design {
        /// Number of the latest version (`v1` is 1).
        latest: u32,
        /// Is the latest version a milestone?
        milestone: bool,
        /// How many versions there are.
        versions: u32,
    },
}

/// One row of a listing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The name (last segment of `path`).
    pub name: String,
    /// Its path in the hub.
    pub path: LibPath,
    /// What it is.
    pub kind: EntryKind,
    /// Last change, seconds since the Unix epoch (a design: its latest
    /// version's time; a folder or project: its newest content).
    pub updated: u64,
}

impl Entry {
    /// Is this a design?
    pub fn is_design(&self) -> bool {
        matches!(self.kind, EntryKind::Design { .. })
    }
}

/// One version of a design.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    /// `v1` is 1.
    pub number: u32,
    /// The version description typed at save time.
    pub description: String,
    /// The milestone name when the version is a milestone (may be empty: a
    /// milestone without a name).
    pub milestone: Option<String>,
    /// Who saved it (the OS user name).
    pub author: String,
    /// When, seconds since the Unix epoch.
    pub time: u64,
    /// For a promoted version: the version whose content it repeats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promoted_from: Option<u32>,
    /// Bytes the version occupies in the hub. Metadata written before sizes
    /// were recorded has 0 here; the stores fill it in when listing versions
    /// when they can.
    #[serde(default)]
    pub size: u64,
}

impl VersionInfo {
    /// `v3`.
    pub fn label(&self) -> String {
        format!("v{}", self.number)
    }
}

/// A design's metadata (`design.ron` in a folder hub).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignMeta {
    /// Always `"deuteriumcad-design"`.
    pub format: String,
    /// Metadata format version.
    pub version: u32,
    /// The design name.
    pub name: String,
    /// When the design was created.
    pub created: u64,
    /// Every version, oldest first, numbered 1..=n without gaps.
    pub versions: Vec<VersionInfo>,
}

/// Metadata format version of [`DesignMeta`].
pub const META_VERSION: u32 = 1;

impl DesignMeta {
    /// The latest version.
    pub fn latest(&self) -> Option<&VersionInfo> {
        self.versions.last()
    }

    /// The version with that number.
    pub fn version(&self, number: u32) -> Option<&VersionInfo> {
        self.versions.iter().find(|v| v.number == number)
    }

    /// Bytes all versions together occupy.
    pub fn total_size(&self) -> u64 {
        self.versions.iter().map(|v| v.size).sum()
    }
}

/// A trashed item: where it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashedEntry {
    /// The entry as it is now (its path is inside the trash).
    pub entry: Entry,
    /// Where it lived before it was trashed.
    pub original: LibPath,
    /// When it was trashed.
    pub trashed: u64,
}

/// What a storage backend must do. Paths are [`LibPath`]s inside the hub;
/// `design` paths end with the design name. Every method is a single
/// operation that either completes or leaves the store as it was.
pub trait Store: Send + Sync {
    /// The hub's display name.
    fn name(&self) -> &str;

    /// Lists the root (projects, pinned first) or a project / folder
    /// (folders first, then designs, each group sorted by name ignoring
    /// case).
    fn list(&self, path: &LibPath) -> LibraryResult<Vec<Entry>>;

    /// The entry at `path`.
    fn entry(&self, path: &LibPath) -> LibraryResult<Entry>;

    /// Creates a project at the root.
    fn new_project(&self, name: &str) -> LibraryResult<Entry>;

    /// Creates a folder inside a project or folder.
    fn new_folder(&self, parent: &LibPath, name: &str) -> LibraryResult<Entry>;

    /// Pins or unpins a project.
    fn pin(&self, project: &str, pinned: bool) -> LibraryResult<()>;

    /// Renames a project, folder or design (its history comes along).
    fn rename(&self, path: &LibPath, name: &str) -> LibraryResult<Entry>;

    /// Moves a folder or design into another folder (or project), keeping its
    /// name. Projects cannot be moved.
    fn move_item(&self, path: &LibPath, dest: &LibPath) -> LibraryResult<Entry>;

    /// Copies a folder or design into another folder under `name` (the same
    /// name when `None`); a design copy keeps every version.
    fn copy_item(&self, path: &LibPath, dest: &LibPath, name: Option<&str>)
    -> LibraryResult<Entry>;

    /// Moves a folder or design to the project's trash, keeping its path.
    fn trash(&self, path: &LibPath) -> LibraryResult<TrashedEntry>;

    /// Lists a project's trash.
    fn list_trash(&self, project: &str) -> LibraryResult<Vec<TrashedEntry>>;

    /// Puts a trashed item back where it was.
    fn restore(&self, project: &str, original: &LibPath) -> LibraryResult<Entry>;

    /// Deletes a trashed item for good.
    fn delete_forever(&self, project: &str, original: &LibPath) -> LibraryResult<()>;

    /// Deletes a project and everything in it (a folder hub
    /// moves it to the hub's own trash directory `.trash` at the root).
    fn trash_project(&self, project: &str) -> LibraryResult<()>;

    /// A design's versions.
    fn versions(&self, design: &LibPath) -> LibraryResult<DesignMeta>;

    /// The document bytes of a version (the native container; the library
    /// does not interpret them).
    fn read_version(&self, design: &LibPath, number: u32) -> LibraryResult<Vec<u8>>;

    /// Appends a version. Creates the design (as `v1`) when `design` does
    /// not exist yet; its parent must exist. `milestone` flags the version
    /// (`Some("")` is a milestone without a name).
    fn save_version(
        &self,
        design: &LibPath,
        bytes: &[u8],
        description: &str,
        milestone: Option<&str>,
    ) -> LibraryResult<VersionInfo>;

    /// Flags a version as a milestone (`Some(name)`) or clears the flag
    /// (`None`), optionally replacing its description.
    fn set_milestone(
        &self,
        design: &LibPath,
        number: u32,
        milestone: Option<&str>,
        description: Option<&str>,
    ) -> LibraryResult<VersionInfo>;

    /// Promotes an older version: appends a new version with its content
    /// (Promote / Save As Latest).
    fn promote(
        &self,
        design: &LibPath,
        number: u32,
        description: &str,
        milestone: Option<&str>,
    ) -> LibraryResult<VersionInfo>;
}

/// Seconds since the Unix epoch now.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The OS user name, for version authors.
pub fn author() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "unknown".into())
}

/// A byte count for people: `812 B`, `12.4 KB`, `3.1 MB` (powers of 1000).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64 / 1000.0;
    let mut unit = 0;
    while v >= 999.95 && unit + 1 < UNITS.len() {
        v /= 1000.0;
        unit += 1;
    }
    format!("{v:.1} {}", UNITS[unit])
}

/// `2026-10-09 08:38` (UTC) for a time in seconds since the Unix epoch.
pub fn format_time(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Gregorian date of a day count since 1970-01-01 (Howard Hinnant's
/// algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
