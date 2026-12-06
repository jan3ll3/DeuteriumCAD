//! A hub on a Google Drive, through the Drive v3 REST API.
//!
//! The layout mirrors [`crate::folder`]: a root folder holds project folders
//! (`appProperties.DeuteriumCAD = "project"`), projects hold folders and design
//! folders named `<Name>.cadtd` (`appProperties.DeuteriumCAD = "design"`, plus
//! `latest`, `versions`, `milestone` and `updated` so a listing needs no
//! downloads), and a design folder holds `design.ron` and one `vN.cadt`
//! text file per version. Trash uses Drive's own trash: a trashed item keeps
//! its original path in `appProperties` (`deuteriumcad_project`,
//! `deuteriumcad_original`) so it can be listed per project and restored.
//!
//! [`DriveStore`] talks to the API through the [`Transport`] trait:
//! [`HttpTransport`] (feature `gdrive`) over HTTPS with an OAuth access
//! token, and [`MemoryDrive`] for tests (an in-memory Drive with the query
//! subset this module uses).

use crate::{
    DesignMeta, Entry, EntryKind, LibPath, LibraryError, LibraryResult, META_VERSION, Store,
    TrashedEntry, VersionInfo, author, check_name, now,
};
use serde_json::{Value, json};
use std::sync::Mutex;

pub mod mock;
#[cfg(feature = "gdrive")]
pub mod oauth;
#[cfg(test)]
mod tests;

pub use mock::MemoryDrive;

/// MIME type of a Drive folder.
pub const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
/// MIME type of the text files this module writes (the design metadata).
pub const TEXT_MIME: &str = "text/plain";
/// MIME type of a version file (the native container is binary).
pub const BINARY_MIME: &str = "application/octet-stream";
/// Name of the design metadata file.
pub const DESIGN_FILE: &str = "design.ron";
/// Extension of a design folder.
pub const DESIGN_DIR_EXT: &str = "cadtd";
/// The fields every listing asks for.
pub const FIELDS: &str = "id,name,mimeType,parents,appProperties,trashed,modifiedTime,size";

/// What the Drive API must provide (the subset [`DriveStore`] uses).
pub trait Transport: Send + Sync {
    /// `files.list` with a `q` filter; follows page tokens; each file has
    /// [`FIELDS`].
    fn list(&self, q: &str) -> LibraryResult<Vec<Value>>;
    /// `files.get` metadata with [`FIELDS`].
    fn get(&self, id: &str) -> LibraryResult<Value>;
    /// `files.create` with metadata and, for a file, its content.
    fn create(&self, meta: Value, content: Option<&[u8]>) -> LibraryResult<Value>;
    /// `files.update`: metadata patch (name, appProperties, trashed), new
    /// content, and parent changes.
    fn update(
        &self,
        id: &str,
        meta: Value,
        content: Option<&[u8]>,
        add_parent: Option<&str>,
        remove_parent: Option<&str>,
    ) -> LibraryResult<Value>;
    /// `files.get?alt=media` of a file.
    fn download(&self, id: &str) -> LibraryResult<Vec<u8>>;
    /// `files.delete` (permanent).
    fn delete(&self, id: &str) -> LibraryResult<()>;
}

/// Escapes a string for a Drive `q` literal.
pub fn q_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

fn s_of(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

/// The prefix of this application's `appProperties` keys.
const PROP: &str = "deuteriumcad";
/// The prefix used before the rename to DeuteriumCAD; files that carry it
/// are still read as this application's own.
const LEGACY_PROP: &str = "cadtool";

/// An `appProperties` value; a key under [`PROP`] falls back to the same
/// key under [`LEGACY_PROP`].
fn prop(v: &Value, key: &str) -> Option<String> {
    let props = &v["appProperties"];
    props[key].as_str().map(str::to_string).or_else(|| {
        key.strip_prefix(PROP)
            .and_then(|rest| props[format!("{LEGACY_PROP}{rest}")].as_str())
            .map(str::to_string)
    })
}

/// RFC 3339 `modifiedTime` to seconds since the epoch (whole seconds; a
/// parse failure gives 0).
pub fn parse_rfc3339(s: &str) -> u64 {
    // 2026-10-09T08:38:12.345Z
    let b = s.as_bytes();
    if b.len() < 19 {
        return 0;
    }
    let num = |a: usize, n: usize| s.get(a..a + n).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d), Some(hh), Some(mm), Some(ss)) = (
        num(0, 4),
        num(5, 2),
        num(8, 2),
        num(11, 2),
        num(14, 2),
        num(17, 2),
    ) else {
        return 0;
    };
    let days = days_from_civil(y, m as u32, d as u32);
    (days * 86_400 + hh * 3600 + mm * 60 + ss).max(0) as u64
}

/// Seconds since the epoch to RFC 3339 (UTC).
pub fn to_rfc3339(secs: u64) -> String {
    let t = crate::format_time(secs);
    format!("{}T{}:{:02}Z", &t[..10], &t[11..], secs % 60)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = (m as u64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// A hub on a Google Drive.
pub struct DriveStore {
    name: String,
    api: Box<dyn Transport>,
    /// The root folder id (resolved once).
    root: Mutex<Option<String>>,
    /// Name of the root folder created under My Drive when none is given.
    root_name: String,
}

impl std::fmt::Debug for DriveStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveStore")
            .field("name", &self.name)
            .finish()
    }
}

/// A file found by name under a parent.
struct Found {
    id: String,
    file: Value,
}

impl DriveStore {
    /// A hub named `name` over `api`; `root` is the id of the folder that
    /// holds the projects, or `None` to use (and create on first use) a
    /// folder `root_name` under My Drive.
    pub fn new(name: &str, api: Box<dyn Transport>, root: Option<String>, root_name: &str) -> Self {
        Self {
            name: name.to_string(),
            api,
            root: Mutex::new(root),
            root_name: root_name.to_string(),
        }
    }

    fn root_id(&self) -> LibraryResult<String> {
        let mut root = self.root.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = root.as_ref() {
            return Ok(r.clone());
        }
        let q = format!(
            "'root' in parents and name = '{}' and mimeType = '{FOLDER_MIME}' and trashed = false",
            q_str(&self.root_name)
        );
        let id = match self.api.list(&q)?.first() {
            Some(f) => s_of(f, "id"),
            None => {
                let f = self.api.create(
                    json!({"name": self.root_name, "mimeType": FOLDER_MIME, "parents": ["root"],
                           "appProperties": {"deuteriumcad": "hub"}}),
                    None,
                )?;
                s_of(&f, "id")
            }
        };
        *root = Some(id.clone());
        Ok(id)
    }

    fn children(&self, parent: &str) -> LibraryResult<Vec<Value>> {
        self.api.list(&format!(
            "'{}' in parents and trashed = false",
            q_str(parent)
        ))
    }

    fn child_named(&self, parent: &str, name: &str) -> LibraryResult<Option<Found>> {
        let q = format!(
            "'{}' in parents and name = '{}' and trashed = false",
            q_str(parent),
            q_str(name)
        );
        Ok(self.api.list(&q)?.into_iter().next().map(|file| Found {
            id: s_of(&file, "id"),
            file,
        }))
    }

    fn is_folder(v: &Value) -> bool {
        v["mimeType"].as_str() == Some(FOLDER_MIME)
    }

    fn is_design(v: &Value) -> bool {
        Self::is_folder(v) && prop(v, "deuteriumcad").as_deref() == Some("design")
    }

    fn is_project(v: &Value) -> bool {
        Self::is_folder(v) && prop(v, "deuteriumcad").as_deref() == Some("project")
    }

    /// Resolves a path to its file: a project, folder or design folder.
    fn resolve(&self, path: &LibPath) -> LibraryResult<Found> {
        if path.is_root() {
            let id = self.root_id()?;
            return Ok(Found {
                id: id.clone(),
                file: json!({"id": id, "name": "", "mimeType": FOLDER_MIME}),
            });
        }
        let mut parent = self.root_id()?;
        let mut found = None;
        let n = path.0.len();
        for (i, seg) in path.0.iter().enumerate() {
            check_name(seg)?;
            let f = match self.child_named(&parent, seg)? {
                Some(f) => f,
                None if i + 1 == n && i > 0 => self
                    .child_named(&parent, &format!("{seg}.{DESIGN_DIR_EXT}"))?
                    .ok_or_else(|| LibraryError::NotFound(path.to_string()))?,
                None => return Err(LibraryError::NotFound(path.to_string())),
            };
            if i == 0 && !Self::is_project(&f.file) {
                return Err(LibraryError::NotFound(path.to_string()));
            }
            if i + 1 < n && !Self::is_folder(&f.file) {
                return Err(LibraryError::NotFound(path.to_string()));
            }
            parent = f.id.clone();
            found = Some(f);
        }
        found.ok_or_else(|| LibraryError::NotFound(path.to_string()))
    }

    fn design_name(file: &Value) -> String {
        s_of(file, "name")
            .trim_end_matches(&format!(".{DESIGN_DIR_EXT}"))
            .to_string()
    }

    fn entry_of(path: LibPath, file: &Value) -> Entry {
        let updated = prop(file, "updated")
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| parse_rfc3339(&s_of(file, "modifiedTime")));
        if Self::is_design(file) {
            Entry {
                name: Self::design_name(file),
                path,
                kind: EntryKind::Design {
                    latest: prop(file, "latest")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    milestone: prop(file, "milestone").as_deref() == Some("1"),
                    versions: prop(file, "versions")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                },
                updated,
            }
        } else if Self::is_project(file) {
            Entry {
                name: s_of(file, "name"),
                path,
                kind: EntryKind::Project {
                    pinned: prop(file, "pinned").as_deref() == Some("1"),
                },
                updated,
            }
        } else {
            Entry {
                name: s_of(file, "name"),
                path,
                kind: EntryKind::Folder,
                updated,
            }
        }
    }

    fn require_free(&self, parent: &str, name: &str, what: &LibPath) -> LibraryResult<()> {
        if self.child_named(parent, name)?.is_some()
            || self
                .child_named(parent, &format!("{name}.{DESIGN_DIR_EXT}"))?
                .is_some()
        {
            return Err(LibraryError::Exists(what.to_string()));
        }
        Ok(())
    }

    fn meta_of(&self, design_id: &str) -> LibraryResult<(String, DesignMeta)> {
        let f = self
            .child_named(design_id, DESIGN_FILE)?
            .ok_or_else(|| LibraryError::Format("design.ron is missing".into()))?;
        let bytes = self.api.download(&f.id)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| LibraryError::Format(e.to_string()))?;
        let meta: DesignMeta =
            ron::from_str(text).map_err(|e| LibraryError::Format(e.to_string()))?;
        if meta.version > META_VERSION {
            return Err(LibraryError::Format(format!(
                "design metadata version {} is newer than this build supports ({META_VERSION})",
                meta.version
            )));
        }
        Ok((f.id, meta))
    }

    /// Writes `design.ron` and the folder's summary properties.
    fn write_meta(
        &self,
        design_id: &str,
        meta_file: Option<&str>,
        meta: &DesignMeta,
    ) -> LibraryResult<()> {
        let text = ron::ser::to_string_pretty(meta, ron::ser::PrettyConfig::new())
            .map_err(|e| LibraryError::Format(e.to_string()))?;
        match meta_file {
            Some(id) => {
                self.api
                    .update(id, json!({}), Some(text.as_bytes()), None, None)?;
            }
            None => {
                self.api.create(
                    json!({"name": DESIGN_FILE, "mimeType": TEXT_MIME, "parents": [design_id]}),
                    Some(text.as_bytes()),
                )?;
            }
        }
        let latest = meta.latest();
        self.api.update(
            design_id,
            json!({"appProperties": {
                "deuteriumcad": "design",
                "latest": latest.map(|v| v.number).unwrap_or(0).to_string(),
                "versions": meta.versions.len().to_string(),
                "milestone": if latest.is_some_and(|v| v.milestone.is_some()) { "1" } else { "0" },
                "updated": latest.map(|v| v.time).unwrap_or(meta.created).to_string(),
            }}),
            None,
            None,
            None,
        )?;
        Ok(())
    }

    fn append_version(
        &self,
        design: &LibPath,
        bytes: &[u8],
        description: &str,
        milestone: Option<&str>,
        promoted_from: Option<u32>,
    ) -> LibraryResult<VersionInfo> {
        let name = design
            .name()
            .ok_or_else(|| LibraryError::Invalid("a design path needs a name".into()))?
            .to_string();
        check_name(&name)?;
        if design.0.len() < 2 {
            return Err(LibraryError::Invalid(
                "a design lives inside a project".into(),
            ));
        }
        let parent = self.resolve(&design.parent())?;
        if Self::is_design(&parent.file) {
            return Err(LibraryError::NotFound(design.parent().to_string()));
        }
        let (design_id, meta_file, mut meta) =
            match self.child_named(&parent.id, &format!("{name}.{DESIGN_DIR_EXT}"))? {
                Some(f) if Self::is_design(&f.file) => {
                    let (mid, meta) = self.meta_of(&f.id)?;
                    (f.id, Some(mid), meta)
                }
                Some(_) => return Err(LibraryError::Exists(design.to_string())),
                None => {
                    if self.child_named(&parent.id, &name)?.is_some() {
                        return Err(LibraryError::Exists(design.to_string()));
                    }
                    let f = self.api.create(
                        json!({"name": format!("{name}.{DESIGN_DIR_EXT}"), "mimeType": FOLDER_MIME,
                           "parents": [parent.id], "appProperties": {"deuteriumcad": "design"}}),
                        None,
                    )?;
                    (
                        s_of(&f, "id"),
                        None,
                        DesignMeta {
                            format: "deuteriumcad-design".into(),
                            version: META_VERSION,
                            name: name.clone(),
                            created: now(),
                            versions: Vec::new(),
                        },
                    )
                }
            };
        let number = meta.latest().map(|v| v.number).unwrap_or(0) + 1;
        let info = VersionInfo {
            number,
            description: description.to_string(),
            milestone: milestone.map(str::to_string),
            author: author(),
            time: now(),
            promoted_from,
            size: bytes.len() as u64,
        };
        self.api.create(
            json!({"name": format!("v{number}.cadt"), "mimeType": BINARY_MIME, "parents": [design_id]}),
            Some(bytes),
        )?;
        meta.versions.push(info.clone());
        self.write_meta(&design_id, meta_file.as_deref(), &meta)?;
        Ok(info)
    }

    fn version_file(&self, design_id: &str, number: u32) -> LibraryResult<Found> {
        self.child_named(design_id, &format!("v{number}.cadt"))?
            .ok_or_else(|| LibraryError::NotFound(format!("v{number}")))
    }

    /// Copies a folder tree (the Drive API copies files, not folders).
    fn copy_tree(&self, src: &Value, dest_parent: &str, name: &str) -> LibraryResult<Value> {
        let mut meta = json!({"name": name, "mimeType": FOLDER_MIME, "parents": [dest_parent]});
        if let Some(p) = src.get("appProperties") {
            meta["appProperties"] = p.clone();
        }
        let folder = self.api.create(meta, None)?;
        let fid = s_of(&folder, "id");
        for child in self.children(&s_of(src, "id"))? {
            if Self::is_folder(&child) {
                self.copy_tree(&child, &fid, &s_of(&child, "name"))?;
            } else {
                let bytes = self.api.download(&s_of(&child, "id"))?;
                let mime = child["mimeType"].as_str().unwrap_or(BINARY_MIME);
                self.api.create(
                    json!({"name": s_of(&child, "name"), "mimeType": mime, "parents": [fid]}),
                    Some(&bytes),
                )?;
            }
        }
        Ok(folder)
    }

    fn latest_in(&self, folder: &str) -> LibraryResult<u64> {
        let mut t = 0;
        for c in self.children(folder)? {
            if Self::is_design(&c) {
                t = t.max(
                    prop(&c, "updated")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                );
            } else if Self::is_folder(&c) {
                t = t.max(self.latest_in(&s_of(&c, "id"))?);
            }
        }
        Ok(t)
    }

    /// Lists the trashed items of a project.
    fn trashed_of(&self, project: &str) -> LibraryResult<Vec<(Value, LibPath, u64)>> {
        let mut found = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for prefix in [PROP, LEGACY_PROP] {
            let q = format!(
                "trashed = true and appProperties has {{ key='{prefix}_project' and value='{}' }}",
                q_str(project)
            );
            for f in self.api.list(&q)? {
                if seen.insert(s_of(&f, "id")) {
                    found.push(f);
                }
            }
        }
        let mut out = Vec::new();
        for f in found {
            let original = match prop(&f, "deuteriumcad_original").map(|p| LibPath::parse(&p)) {
                Some(Ok(p)) => p,
                _ => continue,
            };
            let t = prop(&f, "deuteriumcad_trashed")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            out.push((f, original, t));
        }
        out.sort_by_key(|(_, _, t)| std::cmp::Reverse(*t));
        Ok(out)
    }
}

impl Store for DriveStore {
    fn name(&self) -> &str {
        &self.name
    }

    fn list(&self, path: &LibPath) -> LibraryResult<Vec<Entry>> {
        let f = self.resolve(path)?;
        if Self::is_design(&f.file) {
            return Err(LibraryError::Invalid(format!(
                "'{path}' is a design; list its versions instead"
            )));
        }
        let mut folders = Vec::new();
        let mut designs = Vec::new();
        for c in self.children(&f.id)? {
            if !Self::is_folder(&c) {
                continue;
            }
            if path.is_root() && !Self::is_project(&c) {
                continue;
            }
            let name = if Self::is_design(&c) {
                Self::design_name(&c)
            } else {
                s_of(&c, "name")
            };
            let mut e = Self::entry_of(path.join(&name), &c);
            if matches!(e.kind, EntryKind::Folder | EntryKind::Project { .. }) {
                e.updated = e.updated.max(self.latest_in(&s_of(&c, "id"))?);
            }
            if e.is_design() {
                designs.push(e);
            } else {
                folders.push(e);
            }
        }
        if path.is_root() {
            folders.sort_by_key(|e| {
                (
                    !matches!(e.kind, EntryKind::Project { pinned: true }),
                    e.name.to_lowercase(),
                )
            });
        } else {
            folders.sort_by_key(|e| e.name.to_lowercase());
        }
        designs.sort_by_key(|e| e.name.to_lowercase());
        folders.extend(designs);
        Ok(folders)
    }

    fn entry(&self, path: &LibPath) -> LibraryResult<Entry> {
        if path.is_root() {
            return Err(LibraryError::Invalid("the root is not an entry".into()));
        }
        let f = self.resolve(path)?;
        let mut e = Self::entry_of(path.clone(), &f.file);
        if !e.is_design() {
            e.updated = e.updated.max(self.latest_in(&f.id)?);
        }
        Ok(e)
    }

    fn new_project(&self, name: &str) -> LibraryResult<Entry> {
        check_name(name)?;
        let root = self.root_id()?;
        let path = LibPath(vec![name.to_string()]);
        self.require_free(&root, name, &path)?;
        let f = self.api.create(
            json!({"name": name, "mimeType": FOLDER_MIME, "parents": [root],
                   "appProperties": {"deuteriumcad": "project", "pinned": "0", "created": now().to_string()}}),
            None,
        )?;
        Ok(Self::entry_of(path, &f))
    }

    fn new_folder(&self, parent: &LibPath, name: &str) -> LibraryResult<Entry> {
        check_name(name)?;
        if parent.is_root() {
            return Err(LibraryError::Invalid(
                "folders live inside a project; use new_project at the root".into(),
            ));
        }
        let p = self.resolve(parent)?;
        if Self::is_design(&p.file) {
            return Err(LibraryError::NotFound(parent.to_string()));
        }
        let path = parent.join(name);
        self.require_free(&p.id, name, &path)?;
        let f = self.api.create(
            json!({"name": name, "mimeType": FOLDER_MIME, "parents": [p.id]}),
            None,
        )?;
        Ok(Self::entry_of(path, &f))
    }

    fn pin(&self, project: &str, pinned: bool) -> LibraryResult<()> {
        let f = self.resolve(&LibPath(vec![project.to_string()]))?;
        self.api.update(
            &f.id,
            json!({"appProperties": {"pinned": if pinned { "1" } else { "0" }}}),
            None,
            None,
            None,
        )?;
        Ok(())
    }

    fn rename(&self, path: &LibPath, name: &str) -> LibraryResult<Entry> {
        check_name(name)?;
        let f = self.resolve(path)?;
        let entry = Self::entry_of(path.clone(), &f.file);
        let parent = s_of(&f.file["parents"][0], "");
        let parent = if parent.is_empty() {
            f.file["parents"][0]
                .as_str()
                .unwrap_or_default()
                .to_string()
        } else {
            parent
        };
        let target = path.with_name(name);
        if name.to_lowercase() != entry.name.to_lowercase() {
            self.require_free(&parent, name, &target)?;
        }
        let new_name = if entry.is_design() {
            format!("{name}.{DESIGN_DIR_EXT}")
        } else {
            name.to_string()
        };
        self.api
            .update(&f.id, json!({"name": new_name}), None, None, None)?;
        if entry.is_design() {
            let (mid, mut meta) = self.meta_of(&f.id)?;
            meta.name = name.to_string();
            self.write_meta(&f.id, Some(&mid), &meta)?;
        }
        self.entry(&target)
    }

    fn move_item(&self, path: &LibPath, dest: &LibPath) -> LibraryResult<Entry> {
        let f = self.resolve(path)?;
        let entry = Self::entry_of(path.clone(), &f.file);
        if matches!(entry.kind, EntryKind::Project { .. }) {
            return Err(LibraryError::Invalid("projects cannot be moved".into()));
        }
        if dest.is_root() {
            return Err(LibraryError::Invalid(
                "the destination must be a project or a folder".into(),
            ));
        }
        if dest.starts_with(path) {
            return Err(LibraryError::Invalid(
                "cannot move a folder into itself".into(),
            ));
        }
        let d = self.resolve(dest)?;
        if Self::is_design(&d.file) {
            return Err(LibraryError::NotFound(dest.to_string()));
        }
        let target = dest.join(&entry.name);
        self.require_free(&d.id, &entry.name, &target)?;
        let old_parent = f.file["parents"][0]
            .as_str()
            .unwrap_or_default()
            .to_string();
        self.api
            .update(&f.id, json!({}), None, Some(&d.id), Some(&old_parent))?;
        self.entry(&target)
    }

    fn copy_item(
        &self,
        path: &LibPath,
        dest: &LibPath,
        name: Option<&str>,
    ) -> LibraryResult<Entry> {
        let f = self.resolve(path)?;
        let entry = Self::entry_of(path.clone(), &f.file);
        if matches!(entry.kind, EntryKind::Project { .. }) {
            return Err(LibraryError::Invalid("projects cannot be copied".into()));
        }
        if dest.is_root() {
            return Err(LibraryError::Invalid(
                "the destination must be a project or a folder".into(),
            ));
        }
        let name = name.unwrap_or(&entry.name);
        check_name(name)?;
        if dest.starts_with(path) {
            return Err(LibraryError::Invalid(
                "cannot copy a folder into itself".into(),
            ));
        }
        let d = self.resolve(dest)?;
        if Self::is_design(&d.file) {
            return Err(LibraryError::NotFound(dest.to_string()));
        }
        let target = dest.join(name);
        self.require_free(&d.id, name, &target)?;
        let folder_name = if entry.is_design() {
            format!("{name}.{DESIGN_DIR_EXT}")
        } else {
            name.to_string()
        };
        let copy = self.copy_tree(&f.file, &d.id, &folder_name)?;
        if entry.is_design() {
            let cid = s_of(&copy, "id");
            let (mid, mut meta) = self.meta_of(&cid)?;
            meta.name = name.to_string();
            self.write_meta(&cid, Some(&mid), &meta)?;
        }
        self.entry(&target)
    }

    fn trash(&self, path: &LibPath) -> LibraryResult<TrashedEntry> {
        let f = self.resolve(path)?;
        let entry = Self::entry_of(path.clone(), &f.file);
        if matches!(entry.kind, EntryKind::Project { .. }) {
            return Err(LibraryError::Invalid(
                "use trash_project for a project".into(),
            ));
        }
        let t = now();
        self.api.update(
            &f.id,
            json!({"trashed": true, "appProperties": {
                "deuteriumcad_project": path.project().unwrap_or_default(),
                "deuteriumcad_original": path.to_string(),
                "deuteriumcad_trashed": t.to_string(),
            }}),
            None,
            None,
            None,
        )?;
        Ok(TrashedEntry {
            entry: Entry {
                path: LibPath(vec![
                    path.project().unwrap_or_default().to_string(),
                    ".trash".into(),
                    f.id.clone(),
                ]),
                ..entry
            },
            original: path.clone(),
            trashed: t,
        })
    }

    fn list_trash(&self, project: &str) -> LibraryResult<Vec<TrashedEntry>> {
        self.resolve(&LibPath(vec![project.to_string()]))?;
        Ok(self
            .trashed_of(project)?
            .into_iter()
            .map(|(f, original, t)| {
                let id = s_of(&f, "id");
                let mut entry =
                    Self::entry_of(LibPath(vec![project.to_string(), ".trash".into(), id]), &f);
                entry.name = original.name().unwrap_or_default().to_string();
                TrashedEntry {
                    entry,
                    original,
                    trashed: t,
                }
            })
            .collect())
    }

    fn restore(&self, project: &str, original: &LibPath) -> LibraryResult<Entry> {
        if original.project() != Some(project) {
            return Err(LibraryError::Invalid(format!(
                "'{original}' is not in project '{project}'"
            )));
        }
        let (f, _, _) = self
            .trashed_of(project)?
            .into_iter()
            .find(|(_, o, _)| o == original)
            .ok_or_else(|| LibraryError::NotFound(format!("{original} (in the trash)")))?;
        // Recreate the original parent folders when needed.
        let mut parent = self.resolve(&LibPath(vec![project.to_string()]))?.id;
        let segs = &original.0[1..original.0.len() - 1];
        for seg in segs {
            parent = match self.child_named(&parent, seg)? {
                Some(c) if Self::is_folder(&c.file) && !Self::is_design(&c.file) => c.id,
                Some(_) => {
                    return Err(LibraryError::Invalid(format!(
                        "'{}' is a design now",
                        original.parent()
                    )));
                }
                None => {
                    let c = self.api.create(
                        json!({"name": seg, "mimeType": FOLDER_MIME, "parents": [parent]}),
                        None,
                    )?;
                    s_of(&c, "id")
                }
            };
        }
        let name = original.name().unwrap_or_default();
        self.require_free(&parent, name, original)?;
        let id = s_of(&f, "id");
        let old_parent = f["parents"][0].as_str().unwrap_or_default().to_string();
        let (add, remove) = if old_parent == parent {
            (None, None)
        } else {
            (Some(parent.as_str()), Some(old_parent.as_str()))
        };
        self.api.update(
            &id,
            json!({"trashed": false, "appProperties": {
                "deuteriumcad_project": Value::Null, "deuteriumcad_original": Value::Null, "deuteriumcad_trashed": Value::Null,
                "cadtool_project": Value::Null, "cadtool_original": Value::Null, "cadtool_trashed": Value::Null
            }}),
            None,
            add,
            remove,
        )?;
        self.entry(original)
    }

    fn delete_forever(&self, project: &str, original: &LibPath) -> LibraryResult<()> {
        let (f, _, _) = self
            .trashed_of(project)?
            .into_iter()
            .find(|(_, o, _)| o == original)
            .ok_or_else(|| LibraryError::NotFound(format!("{original} (in the trash)")))?;
        self.api.delete(&s_of(&f, "id"))
    }

    fn trash_project(&self, project: &str) -> LibraryResult<()> {
        let f = self.resolve(&LibPath(vec![project.to_string()]))?;
        self.api
            .update(&f.id, json!({"trashed": true}), None, None, None)?;
        Ok(())
    }

    fn versions(&self, design: &LibPath) -> LibraryResult<DesignMeta> {
        let f = self.resolve(design)?;
        if !Self::is_design(&f.file) {
            return Err(LibraryError::NotFound(design.to_string()));
        }
        let mut meta = self.meta_of(&f.id)?.1;
        if meta.versions.iter().any(|v| v.size == 0) {
            // Old metadata without sizes: one listing of the design folder
            // carries each file's size (the metadata is not rewritten).
            let files = self.children(&f.id)?;
            for v in meta.versions.iter_mut().filter(|v| v.size == 0) {
                let name = format!("v{}.cadt", v.number);
                if let Some(size) = files
                    .iter()
                    .find(|c| c["name"].as_str() == Some(&name))
                    .and_then(|c| c["size"].as_str())
                    .and_then(|s| s.parse().ok())
                {
                    v.size = size;
                }
            }
        }
        Ok(meta)
    }

    fn read_version(&self, design: &LibPath, number: u32) -> LibraryResult<Vec<u8>> {
        let f = self.resolve(design)?;
        if !Self::is_design(&f.file) {
            return Err(LibraryError::NotFound(design.to_string()));
        }
        let v = self
            .version_file(&f.id, number)
            .map_err(|_| LibraryError::NotFound(format!("{design} v{number}")))?;
        self.api.download(&v.id)
    }

    fn save_version(
        &self,
        design: &LibPath,
        bytes: &[u8],
        description: &str,
        milestone: Option<&str>,
    ) -> LibraryResult<VersionInfo> {
        self.append_version(design, bytes, description, milestone, None)
    }

    fn set_milestone(
        &self,
        design: &LibPath,
        number: u32,
        milestone: Option<&str>,
        description: Option<&str>,
    ) -> LibraryResult<VersionInfo> {
        let f = self.resolve(design)?;
        if !Self::is_design(&f.file) {
            return Err(LibraryError::NotFound(design.to_string()));
        }
        let (mid, mut meta) = self.meta_of(&f.id)?;
        let v = meta
            .versions
            .iter_mut()
            .find(|v| v.number == number)
            .ok_or_else(|| LibraryError::NotFound(format!("{design} v{number}")))?;
        v.milestone = milestone.map(str::to_string);
        if let Some(d) = description {
            v.description = d.to_string();
        }
        let out = v.clone();
        self.write_meta(&f.id, Some(&mid), &meta)?;
        Ok(out)
    }

    fn promote(
        &self,
        design: &LibPath,
        number: u32,
        description: &str,
        milestone: Option<&str>,
    ) -> LibraryResult<VersionInfo> {
        let bytes = self.read_version(design, number)?;
        self.append_version(design, &bytes, description, milestone, Some(number))
    }
}

/// The HTTPS transport (feature `gdrive`): Drive v3 over `ureq` with a
/// bearer token that a [`TokenSource`] keeps fresh.
#[cfg(feature = "gdrive")]
pub use http::{HttpTransport, TokenSource};

#[cfg(feature = "gdrive")]
mod http {
    use super::{FIELDS, Transport};
    use crate::{LibraryError, LibraryResult};
    use serde_json::{Value, json};
    use std::sync::Arc;

    const API: &str = "https://www.googleapis.com/drive/v3/files";
    const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";

    /// Provides a valid OAuth access token on demand (refreshing it when it
    /// expires).
    pub trait TokenSource: Send + Sync {
        /// A valid access token.
        fn token(&self) -> LibraryResult<String>;
    }

    /// Drive v3 over HTTPS.
    pub struct HttpTransport {
        tokens: Arc<dyn TokenSource>,
    }

    impl HttpTransport {
        /// A transport authenticating with `tokens`.
        pub fn new(tokens: Arc<dyn TokenSource>) -> Self {
            Self { tokens }
        }

        fn auth(&self) -> LibraryResult<String> {
            Ok(format!("Bearer {}", self.tokens.token()?))
        }

        fn err(e: ureq::Error) -> LibraryError {
            LibraryError::Format(format!("Google Drive: {e}"))
        }

        fn read_json(resp: &mut ureq::http::Response<ureq::Body>) -> LibraryResult<Value> {
            resp.body_mut().read_json::<Value>().map_err(Self::err)
        }

        fn multipart(meta: &Value, content: &[u8]) -> (String, Vec<u8>) {
            let boundary = format!("deuteriumcad-{}", crate::now());
            let mut body = Vec::new();
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n"
                )
                .as_bytes(),
            );
            body.extend_from_slice(content);
            body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
            (format!("multipart/related; boundary={boundary}"), body)
        }
    }

    impl Transport for HttpTransport {
        fn list(&self, q: &str) -> LibraryResult<Vec<Value>> {
            let mut out = Vec::new();
            let mut page: Option<String> = None;
            loop {
                let mut req = ureq::get(API)
                    .header("Authorization", &self.auth()?)
                    .query("q", q)
                    .query("fields", format!("nextPageToken,files({FIELDS})"))
                    .query("pageSize", "200")
                    .query("spaces", "drive");
                if let Some(p) = &page {
                    req = req.query("pageToken", p);
                }
                let mut resp = req.call().map_err(Self::err)?;
                let v = Self::read_json(&mut resp)?;
                if let Some(files) = v["files"].as_array() {
                    out.extend(files.iter().cloned());
                }
                match v["nextPageToken"].as_str() {
                    Some(t) if !t.is_empty() => page = Some(t.to_string()),
                    _ => return Ok(out),
                }
            }
        }

        fn get(&self, id: &str) -> LibraryResult<Value> {
            let mut resp = ureq::get(&format!("{API}/{id}"))
                .header("Authorization", &self.auth()?)
                .query("fields", FIELDS)
                .call()
                .map_err(Self::err)?;
            Self::read_json(&mut resp)
        }

        fn create(&self, meta: Value, content: Option<&[u8]>) -> LibraryResult<Value> {
            let mut resp = match content {
                Some(c) => {
                    let (ct, body) = Self::multipart(&meta, c);
                    ureq::post(UPLOAD)
                        .header("Authorization", &self.auth()?)
                        .header("Content-Type", &ct)
                        .query("uploadType", "multipart")
                        .query("fields", FIELDS)
                        .send(&body[..])
                        .map_err(Self::err)?
                }
                None => ureq::post(API)
                    .header("Authorization", &self.auth()?)
                    .query("fields", FIELDS)
                    .send_json(&meta)
                    .map_err(Self::err)?,
            };
            Self::read_json(&mut resp)
        }

        fn update(
            &self,
            id: &str,
            meta: Value,
            content: Option<&[u8]>,
            add_parent: Option<&str>,
            remove_parent: Option<&str>,
        ) -> LibraryResult<Value> {
            let meta = if meta.is_null() { json!({}) } else { meta };
            let mut resp = match content {
                Some(c) => {
                    let (ct, body) = Self::multipart(&meta, c);
                    let mut req = ureq::patch(&format!("{UPLOAD}/{id}"))
                        .header("Authorization", &self.auth()?)
                        .header("Content-Type", &ct)
                        .query("uploadType", "multipart")
                        .query("fields", FIELDS);
                    if let Some(p) = add_parent {
                        req = req.query("addParents", p);
                    }
                    if let Some(p) = remove_parent {
                        req = req.query("removeParents", p);
                    }
                    req.send(&body[..]).map_err(Self::err)?
                }
                None => {
                    let mut req = ureq::patch(&format!("{API}/{id}"))
                        .header("Authorization", &self.auth()?)
                        .query("fields", FIELDS);
                    if let Some(p) = add_parent {
                        req = req.query("addParents", p);
                    }
                    if let Some(p) = remove_parent {
                        req = req.query("removeParents", p);
                    }
                    req.send_json(&meta).map_err(Self::err)?
                }
            };
            Self::read_json(&mut resp)
        }

        fn download(&self, id: &str) -> LibraryResult<Vec<u8>> {
            let mut resp = ureq::get(&format!("{API}/{id}"))
                .header("Authorization", &self.auth()?)
                .query("alt", "media")
                .call()
                .map_err(Self::err)?;
            resp.body_mut().read_to_vec().map_err(Self::err)
        }

        fn delete(&self, id: &str) -> LibraryResult<()> {
            ureq::delete(&format!("{API}/{id}"))
                .header("Authorization", &self.auth()?)
                .call()
                .map_err(Self::err)?;
            Ok(())
        }
    }
}
