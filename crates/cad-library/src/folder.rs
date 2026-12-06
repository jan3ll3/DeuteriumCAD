//! A hub on a directory tree (a local folder or a networked drive).
//!
//! Layout (see `docs/behaviour/data-panel.md` §8):
//!
//! ```text
//! <root>/.deuteriumcad-hub.ron                 hub marker
//! <root>/<Project>/project.ron            project metadata
//! <root>/<Project>/<Folder>/...           folders
//! <root>/<Project>/.../<Name>.cadtd/      a design bundle:
//!     design.ron                          its versions
//!     v1.cadt, v2.cadt, ...               the document at each version
//! <root>/<Project>/.trash/<path>          trashed folders and designs
//! <root>/.trash/<Project>                 trashed projects
//! ```
//!
//! Version files are written to a temporary name and renamed into place, so
//! a crash or a flaky network share never leaves a half-written version.

use crate::{
    DesignMeta, Entry, EntryKind, LibPath, LibraryError, LibraryResult, META_VERSION, Store,
    TrashedEntry, VersionInfo, author, check_name, now,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Extension of a design bundle directory.
pub const DESIGN_DIR_EXT: &str = "cadtd";
/// Extension of a version file inside a bundle.
pub const VERSION_EXT: &str = "cadt";
/// The hub marker file.
pub const HUB_FILE: &str = ".deuteriumcad-hub.ron";
/// The hub marker of hubs made before the rename to DeuteriumCAD; a hub
/// that has one needs no new marker.
pub const LEGACY_HUB_FILE: &str = ".cadtool-hub.ron";
/// The `format` of design metadata written before the rename to DeuteriumCAD.
const LEGACY_DESIGN_FORMAT: &str = "cadtool-design";
/// The project metadata file.
pub const PROJECT_FILE: &str = "project.ron";
/// The design metadata file.
pub const DESIGN_FILE: &str = "design.ron";
/// The trash directory of a project (and of the hub root).
pub const TRASH_DIR: &str = ".trash";
/// Index of the trash: where each trashed item came from.
const TRASH_FILE: &str = ".trash.ron";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct HubMarker {
    format: String,
    version: u32,
    name: String,
    created: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ProjectMeta {
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    created: u64,
}

/// One trashed folder or design.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct TrashItem {
    /// Where it was, relative to the project.
    original: LibPath,
    /// Its directory name inside `.trash` (unique).
    stored: String,
    /// A design bundle (else a folder).
    design: bool,
    /// When it was trashed.
    trashed: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct TrashIndex {
    items: Vec<TrashItem>,
}

/// A hub stored in a directory.
#[derive(Clone, Debug)]
pub struct FolderStore {
    name: String,
    root: PathBuf,
}

fn ron_to_string<T: Serialize>(v: &T) -> LibraryResult<String> {
    ron::ser::to_string_pretty(v, ron::ser::PrettyConfig::new())
        .map_err(|e| LibraryError::Format(e.to_string()))
}

fn ron_from_str<T: for<'de> Deserialize<'de>>(s: &str) -> LibraryResult<T> {
    ron::from_str(s).map_err(|e| LibraryError::Format(e.to_string()))
}

fn read_ron<T: for<'de> Deserialize<'de>>(path: &Path) -> LibraryResult<T> {
    ron_from_str(&fs::read_to_string(path)?)
}

fn write_ron<T: Serialize>(path: &Path, v: &T) -> LibraryResult<()> {
    write_atomic(path, ron_to_string(v)?.as_bytes())
}

/// Writes through a temporary file in the same directory, then renames it
/// over `path`.
fn write_atomic(path: &Path, bytes: &[u8]) -> LibraryResult<()> {
    let tmp = path.with_extension(format!(
        "{}.tmp-{}",
        path.extension().and_then(|e| e.to_str()).unwrap_or(""),
        std::process::id()
    ));
    fs::write(&tmp, bytes)?;
    if path.exists() {
        // Windows refuses to rename over an existing file.
        fs::remove_file(path)?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> LibraryResult<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &target)?;
        } else {
            fs::copy(e.path(), target)?;
        }
    }
    Ok(())
}

fn mtime(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

impl FolderStore {
    /// Opens (or creates) the hub at `root`; the marker file is written when
    /// it is missing, so an empty directory becomes a hub.
    pub fn open(name: &str, root: &Path) -> LibraryResult<Self> {
        if !root.is_dir() {
            return Err(LibraryError::NotFound(root.display().to_string()));
        }
        let marker = root.join(HUB_FILE);
        if !marker.exists() && !root.join(LEGACY_HUB_FILE).exists() {
            write_ron(
                &marker,
                &HubMarker {
                    format: "deuteriumcad-hub".into(),
                    version: 1,
                    name: name.to_string(),
                    created: now(),
                },
            )?;
        }
        Ok(Self {
            name: name.to_string(),
            root: root.to_path_buf(),
        })
    }

    /// The root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Directory of a project, folder or design path.
    fn dir(&self, path: &LibPath) -> LibraryResult<PathBuf> {
        let mut p = self.root.clone();
        let n = path.0.len();
        for (i, seg) in path.0.iter().enumerate() {
            check_name(seg)?;
            if i + 1 == n && i > 0 {
                // The last segment may be a design bundle.
                let design = p.join(format!("{seg}.{DESIGN_DIR_EXT}"));
                if design.is_dir() {
                    return Ok(design);
                }
            }
            p.push(seg);
        }
        Ok(p)
    }

    /// The directory a new design `path` would get.
    fn design_dir(&self, path: &LibPath) -> LibraryResult<PathBuf> {
        let name = path
            .name()
            .ok_or_else(|| LibraryError::Invalid("a design path needs a name".into()))?;
        check_name(name)?;
        if path.0.len() < 2 {
            return Err(LibraryError::Invalid(
                "a design lives inside a project".into(),
            ));
        }
        let parent = self.dir(&path.parent())?;
        Ok(parent.join(format!("{name}.{DESIGN_DIR_EXT}")))
    }

    fn is_design_dir(p: &Path) -> bool {
        p.is_dir() && p.extension().and_then(|e| e.to_str()) == Some(DESIGN_DIR_EXT)
    }

    fn design_meta(dir: &Path) -> LibraryResult<DesignMeta> {
        let meta: DesignMeta = read_ron(&dir.join(DESIGN_FILE))?;
        if meta.format != "deuteriumcad-design" && meta.format != LEGACY_DESIGN_FORMAT {
            return Err(LibraryError::Format(format!(
                "{} is not a DeuteriumCAD design",
                dir.display()
            )));
        }
        if meta.version > META_VERSION {
            return Err(LibraryError::Format(format!(
                "design metadata version {} is newer than this build supports ({META_VERSION})",
                meta.version
            )));
        }
        Ok(meta)
    }

    fn design_entry(path: LibPath, dir: &Path) -> LibraryResult<Entry> {
        let meta = Self::design_meta(dir)?;
        let latest = meta.latest();
        Ok(Entry {
            name: meta.name.clone(),
            path,
            kind: EntryKind::Design {
                latest: latest.map(|v| v.number).unwrap_or(0),
                milestone: latest.is_some_and(|v| v.milestone.is_some()),
                versions: meta.versions.len() as u32,
            },
            updated: latest.map(|v| v.time).unwrap_or(meta.created),
        })
    }

    fn project_entry(&self, name: &str) -> LibraryResult<Entry> {
        let dir = self.root.join(name);
        let meta: ProjectMeta = read_ron(&dir.join(PROJECT_FILE)).unwrap_or_default();
        Ok(Entry {
            name: name.to_string(),
            path: LibPath(vec![name.to_string()]),
            kind: EntryKind::Project {
                pinned: meta.pinned,
            },
            updated: self.newest(&dir).max(meta.created),
        })
    }

    /// The newest change under a directory (designs count by their latest
    /// version).
    fn newest(&self, dir: &Path) -> u64 {
        let mut t = 0;
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                if Self::is_design_dir(&p) {
                    if let Ok(m) = Self::design_meta(&p) {
                        t = t.max(m.latest().map(|v| v.time).unwrap_or(m.created));
                    }
                } else if p.is_dir() {
                    t = t.max(self.newest(&p));
                }
            }
        }
        t
    }

    fn list_dir(&self, path: &LibPath, dir: &Path) -> LibraryResult<Vec<Entry>> {
        if !dir.is_dir() {
            return Err(LibraryError::NotFound(path.to_string()));
        }
        let mut folders = Vec::new();
        let mut designs = Vec::new();
        for e in fs::read_dir(dir)? {
            let e = e?;
            let p = e.path();
            let file = e.file_name().to_string_lossy().to_string();
            if file.starts_with('.') || !p.is_dir() {
                continue;
            }
            if Self::is_design_dir(&p) {
                let name = file
                    .trim_end_matches(&format!(".{DESIGN_DIR_EXT}"))
                    .to_string();
                match Self::design_entry(path.join(&name), &p) {
                    Ok(d) => designs.push(d),
                    Err(_) => continue,
                }
            } else {
                folders.push(Entry {
                    name: file.clone(),
                    path: path.join(&file),
                    kind: EntryKind::Folder,
                    updated: self.newest(&p).max(mtime(&p)),
                });
            }
        }
        folders.sort_by_key(|e| lower(&e.name));
        designs.sort_by_key(|e| lower(&e.name));
        folders.extend(designs);
        Ok(folders)
    }

    fn require_absent(target: &Path, what: &LibPath) -> LibraryResult<()> {
        if target.exists() {
            return Err(LibraryError::Exists(what.to_string()));
        }
        Ok(())
    }

    /// The project directory and the project's trash index.
    fn trash_index(&self, project: &str) -> LibraryResult<(PathBuf, TrashIndex)> {
        check_name(project)?;
        let dir = self.root.join(project);
        if !dir.join(PROJECT_FILE).exists() {
            return Err(LibraryError::NotFound(project.to_string()));
        }
        let index = read_ron(&dir.join(TRASH_DIR).join(TRASH_FILE)).unwrap_or_default();
        Ok((dir, index))
    }

    fn write_trash_index(dir: &Path, index: &TrashIndex) -> LibraryResult<()> {
        let trash = dir.join(TRASH_DIR);
        fs::create_dir_all(&trash)?;
        write_ron(&trash.join(TRASH_FILE), index)
    }

    /// A free directory name inside a project's trash for `name`.
    fn trash_slot(trash: &Path, name: &str, t: u64) -> String {
        let mut slot = format!("{name}~{t}");
        let mut n = 1;
        while trash.join(&slot).exists() {
            n += 1;
            slot = format!("{name}~{t}-{n}");
        }
        slot
    }

    /// The trash item with that original path.
    fn trash_item<'a>(index: &'a TrashIndex, rel: &LibPath) -> Option<&'a TrashItem> {
        index.items.iter().find(|i| &i.original == rel)
    }

    fn version_file(dir: &Path, number: u32) -> PathBuf {
        dir.join(format!("v{number}.{VERSION_EXT}"))
    }

    fn append_version(
        &self,
        design: &LibPath,
        bytes: &[u8],
        description: &str,
        milestone: Option<&str>,
        promoted_from: Option<u32>,
    ) -> LibraryResult<VersionInfo> {
        let dir = self.design_dir(design)?;
        let name = design.name().unwrap_or_default().to_string();
        let mut meta = if dir.is_dir() {
            Self::design_meta(&dir)?
        } else {
            let parent = dir
                .parent()
                .ok_or_else(|| LibraryError::Invalid("a design lives inside a project".into()))?;
            if !parent.is_dir() {
                return Err(LibraryError::NotFound(design.parent().to_string()));
            }
            if parent.join(&name).is_dir() {
                return Err(LibraryError::Exists(design.to_string()));
            }
            fs::create_dir_all(&dir)?;
            DesignMeta {
                format: "deuteriumcad-design".into(),
                version: META_VERSION,
                name: name.clone(),
                created: now(),
                versions: Vec::new(),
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
        write_atomic(&Self::version_file(&dir, number), bytes)?;
        meta.versions.push(info.clone());
        write_ron(&dir.join(DESIGN_FILE), &meta)?;
        Ok(info)
    }
}

impl Store for FolderStore {
    fn name(&self) -> &str {
        &self.name
    }

    fn list(&self, path: &LibPath) -> LibraryResult<Vec<Entry>> {
        if path.is_root() {
            let mut projects = Vec::new();
            for e in fs::read_dir(&self.root)? {
                let e = e?;
                let p = e.path();
                if p.is_dir() && p.join(PROJECT_FILE).exists() {
                    projects.push(self.project_entry(&e.file_name().to_string_lossy())?);
                }
            }
            projects.sort_by_key(|e| {
                let pinned = matches!(e.kind, EntryKind::Project { pinned: true });
                (!pinned, lower(&e.name))
            });
            return Ok(projects);
        }
        let dir = self.dir(path)?;
        if Self::is_design_dir(&dir) {
            return Err(LibraryError::Invalid(format!(
                "'{path}' is a design; list its versions instead"
            )));
        }
        self.list_dir(path, &dir)
    }

    fn entry(&self, path: &LibPath) -> LibraryResult<Entry> {
        if path.is_root() {
            return Err(LibraryError::Invalid("the root is not an entry".into()));
        }
        if path.0.len() == 1 {
            let name = path.project().unwrap_or_default();
            if !self.root.join(name).join(PROJECT_FILE).exists() {
                return Err(LibraryError::NotFound(path.to_string()));
            }
            return self.project_entry(name);
        }
        let dir = self.dir(path)?;
        if Self::is_design_dir(&dir) {
            return Self::design_entry(path.clone(), &dir);
        }
        if dir.is_dir() {
            return Ok(Entry {
                name: path.name().unwrap_or_default().to_string(),
                path: path.clone(),
                kind: EntryKind::Folder,
                updated: self.newest(&dir).max(mtime(&dir)),
            });
        }
        Err(LibraryError::NotFound(path.to_string()))
    }

    fn new_project(&self, name: &str) -> LibraryResult<Entry> {
        check_name(name)?;
        let dir = self.root.join(name);
        Self::require_absent(&dir, &LibPath(vec![name.to_string()]))?;
        fs::create_dir(&dir)?;
        write_ron(
            &dir.join(PROJECT_FILE),
            &ProjectMeta {
                pinned: false,
                created: now(),
            },
        )?;
        self.project_entry(name)
    }

    fn new_folder(&self, parent: &LibPath, name: &str) -> LibraryResult<Entry> {
        check_name(name)?;
        if parent.is_root() {
            return Err(LibraryError::Invalid(
                "folders live inside a project; use new_project at the root".into(),
            ));
        }
        let pdir = self.dir(parent)?;
        if !pdir.is_dir() || Self::is_design_dir(&pdir) {
            return Err(LibraryError::NotFound(parent.to_string()));
        }
        let path = parent.join(name);
        Self::require_absent(&pdir.join(name), &path)?;
        Self::require_absent(&pdir.join(format!("{name}.{DESIGN_DIR_EXT}")), &path)?;
        fs::create_dir(pdir.join(name))?;
        self.entry(&path)
    }

    fn pin(&self, project: &str, pinned: bool) -> LibraryResult<()> {
        let (dir, _) = self.trash_index(project)?;
        let mut meta: ProjectMeta = read_ron(&dir.join(PROJECT_FILE)).unwrap_or_default();
        meta.pinned = pinned;
        write_ron(&dir.join(PROJECT_FILE), &meta)
    }

    fn rename(&self, path: &LibPath, name: &str) -> LibraryResult<Entry> {
        check_name(name)?;
        let entry = self.entry(path)?;
        let from = self.dir(path)?;
        let target = path.with_name(name);
        let to = match entry.kind {
            EntryKind::Design { .. } => from.with_file_name(format!("{name}.{DESIGN_DIR_EXT}")),
            _ => from.with_file_name(name),
        };
        if lower(name) != lower(&entry.name) {
            Self::require_absent(&to, &target)?;
            let other = match entry.kind {
                EntryKind::Design { .. } => from.with_file_name(name),
                _ => from.with_file_name(format!("{name}.{DESIGN_DIR_EXT}")),
            };
            Self::require_absent(&other, &target)?;
        }
        fs::rename(&from, &to)?;
        if let EntryKind::Design { .. } = entry.kind {
            let mut meta = Self::design_meta(&to)?;
            meta.name = name.to_string();
            write_ron(&to.join(DESIGN_FILE), &meta)?;
        }
        self.entry(&target)
    }

    fn move_item(&self, path: &LibPath, dest: &LibPath) -> LibraryResult<Entry> {
        let entry = self.entry(path)?;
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
        let ddir = self.dir(dest)?;
        if !ddir.is_dir() || Self::is_design_dir(&ddir) {
            return Err(LibraryError::NotFound(dest.to_string()));
        }
        let from = self.dir(path)?;
        let file = from
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        let target = dest.join(&entry.name);
        Self::require_absent(&ddir.join(&file), &target)?;
        Self::require_absent(&ddir.join(&entry.name), &target)?;
        fs::rename(&from, ddir.join(&file))?;
        self.entry(&target)
    }

    fn copy_item(
        &self,
        path: &LibPath,
        dest: &LibPath,
        name: Option<&str>,
    ) -> LibraryResult<Entry> {
        let entry = self.entry(path)?;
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
        let ddir = self.dir(dest)?;
        if !ddir.is_dir() || Self::is_design_dir(&ddir) {
            return Err(LibraryError::NotFound(dest.to_string()));
        }
        let from = self.dir(path)?;
        let target = dest.join(name);
        let to = match entry.kind {
            EntryKind::Design { .. } => ddir.join(format!("{name}.{DESIGN_DIR_EXT}")),
            _ => ddir.join(name),
        };
        Self::require_absent(&ddir.join(name), &target)?;
        Self::require_absent(&ddir.join(format!("{name}.{DESIGN_DIR_EXT}")), &target)?;
        copy_dir(&from, &to)?;
        if let EntryKind::Design { .. } = entry.kind {
            let mut meta = Self::design_meta(&to)?;
            meta.name = name.to_string();
            write_ron(&to.join(DESIGN_FILE), &meta)?;
        }
        self.entry(&target)
    }

    fn trash(&self, path: &LibPath) -> LibraryResult<TrashedEntry> {
        let entry = self.entry(path)?;
        if matches!(entry.kind, EntryKind::Project { .. }) {
            return Err(LibraryError::Invalid(
                "use trash_project for a project".into(),
            ));
        }
        let project = path.project().unwrap_or_default().to_string();
        let (pdir, mut index) = self.trash_index(&project)?;
        let rel = LibPath(path.0[1..].to_vec());
        let trash = pdir.join(TRASH_DIR);
        fs::create_dir_all(&trash)?;
        let t = now();
        let stored = Self::trash_slot(&trash, &entry.name, t);
        fs::rename(self.dir(path)?, trash.join(&stored))?;
        index.items.retain(|i| i.original != rel);
        index.items.push(TrashItem {
            original: rel,
            stored: stored.clone(),
            design: entry.is_design(),
            trashed: t,
        });
        Self::write_trash_index(&pdir, &index)?;
        Ok(TrashedEntry {
            entry: Entry {
                path: LibPath(vec![project, TRASH_DIR.into(), stored]),
                ..entry
            },
            original: path.clone(),
            trashed: t,
        })
    }

    fn list_trash(&self, project: &str) -> LibraryResult<Vec<TrashedEntry>> {
        let (pdir, index) = self.trash_index(project)?;
        let trash = pdir.join(TRASH_DIR);
        let mut out = Vec::new();
        for item in &index.items {
            let dir = trash.join(&item.stored);
            if !dir.is_dir() {
                continue;
            }
            let original = item
                .original
                .0
                .iter()
                .fold(LibPath(vec![project.to_string()]), |p, s| p.join(s));
            let path = LibPath(vec![
                project.to_string(),
                TRASH_DIR.into(),
                item.stored.clone(),
            ]);
            let entry = if item.design {
                Self::design_entry(path, &dir)?
            } else {
                Entry {
                    name: item.original.name().unwrap_or_default().to_string(),
                    path,
                    kind: EntryKind::Folder,
                    updated: self.newest(&dir).max(mtime(&dir)),
                }
            };
            out.push(TrashedEntry {
                entry,
                original,
                trashed: item.trashed,
            });
        }
        out.sort_by_key(|t| std::cmp::Reverse(t.trashed));
        Ok(out)
    }

    fn restore(&self, project: &str, original: &LibPath) -> LibraryResult<Entry> {
        let (pdir, mut index) = self.trash_index(project)?;
        if original.project() != Some(project) {
            return Err(LibraryError::Invalid(format!(
                "'{original}' is not in project '{project}'"
            )));
        }
        let rel = LibPath(original.0[1..].to_vec());
        let item = Self::trash_item(&index, &rel)
            .cloned()
            .ok_or_else(|| LibraryError::NotFound(format!("{original} (in the trash)")))?;
        let from = pdir.join(TRASH_DIR).join(&item.stored);
        if !from.is_dir() {
            return Err(LibraryError::NotFound(format!("{original} (in the trash)")));
        }
        let parent = self.dir(&original.parent())?;
        if Self::is_design_dir(&parent) {
            return Err(LibraryError::Invalid(format!(
                "'{}' is a design now",
                original.parent()
            )));
        }
        fs::create_dir_all(&parent)?;
        let name = original.name().unwrap_or_default();
        let to = if item.design {
            parent.join(format!("{name}.{DESIGN_DIR_EXT}"))
        } else {
            parent.join(name)
        };
        Self::require_absent(&parent.join(name), original)?;
        Self::require_absent(&parent.join(format!("{name}.{DESIGN_DIR_EXT}")), original)?;
        fs::rename(&from, &to)?;
        index.items.retain(|i| i.original != rel);
        Self::write_trash_index(&pdir, &index)?;
        self.entry(original)
    }

    fn delete_forever(&self, project: &str, original: &LibPath) -> LibraryResult<()> {
        let (pdir, mut index) = self.trash_index(project)?;
        let rel = LibPath(original.0[1..].to_vec());
        let item = Self::trash_item(&index, &rel)
            .cloned()
            .ok_or_else(|| LibraryError::NotFound(format!("{original} (in the trash)")))?;
        let dir = pdir.join(TRASH_DIR).join(&item.stored);
        if dir.is_dir() {
            fs::remove_dir_all(dir)?;
        }
        index.items.retain(|i| i.original != rel);
        Self::write_trash_index(&pdir, &index)
    }

    fn trash_project(&self, project: &str) -> LibraryResult<()> {
        let (pdir, _) = self.trash_index(project)?;
        let trash = self.root.join(TRASH_DIR);
        fs::create_dir_all(&trash)?;
        let mut target = trash.join(project);
        let mut n = 1;
        while target.exists() {
            n += 1;
            target = trash.join(format!("{project} ({n})"));
        }
        fs::rename(pdir, target)?;
        Ok(())
    }

    fn versions(&self, design: &LibPath) -> LibraryResult<DesignMeta> {
        let dir = self.dir(design)?;
        if !Self::is_design_dir(&dir) {
            return Err(LibraryError::NotFound(design.to_string()));
        }
        let mut meta = Self::design_meta(&dir)?;
        // Entries written before sizes were recorded: ask the file system
        // (the metadata file is not rewritten for that).
        for v in meta.versions.iter_mut().filter(|v| v.size == 0) {
            if let Ok(m) = fs::metadata(Self::version_file(&dir, v.number)) {
                v.size = m.len();
            }
        }
        Ok(meta)
    }

    fn read_version(&self, design: &LibPath, number: u32) -> LibraryResult<Vec<u8>> {
        let meta = self.versions(design)?;
        if meta.version(number).is_none() {
            return Err(LibraryError::NotFound(format!("{design} v{number}")));
        }
        let dir = self.dir(design)?;
        Ok(fs::read(Self::version_file(&dir, number))?)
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
        let dir = self.dir(design)?;
        let mut meta = self.versions(design)?;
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
        write_ron(&dir.join(DESIGN_FILE), &meta)?;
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
