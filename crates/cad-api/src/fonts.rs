//! The fonts installed on the machine, for sketch text (native builds only:
//! the kernel crates stay free of file access, see
//! `cad_sketch::text::FontProvider`).
//!
//! [`install_system_fonts`] registers a provider that looks in the
//! standard font folders (Windows `%WINDIR%\Fonts` and the per-user folder,
//! macOS `/System/Library/Fonts`, `/Library/Fonts`, `~/Library/Fonts`, Linux
//! `/usr/share/fonts`, `/usr/local/share/fonts`, `~/.fonts`,
//! `~/.local/share/fonts`), finds the family name of every `.ttf`, `.otf`,
//! `.ttc` and `.otc` face and loads a family's file when a text asks for it.
//! The folders are read once, in the background, the first time anything
//! asks; a family has one face, the regular one (or, for a family that has
//! none, the first of its files in path order), so the same machine always
//! gives the same text.

use cad_sketch::text::{FontProvider, add_font_provider};
use skrifa::MetadataProvider;
use skrifa::raw::FileRef;
use skrifa::string::StringId;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, OnceLock};

/// Where a family's face is.
#[derive(Clone, Debug)]
struct Face {
    /// The family as the font spells it.
    family: String,
    /// Its file.
    path: PathBuf,
    /// The face in the file (0 unless it is a collection).
    index: u32,
    /// 0 for a regular face, 1 for any other style.
    rank: u8,
}

/// The families of a set of folders, by lower-case name.
type Index = BTreeMap<String, Face>;

fn font_folders() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    if let Some(w) = env("WINDIR").or_else(|| env("SystemRoot")) {
        v.push(w.join("Fonts"));
    }
    if let Some(l) = env("LOCALAPPDATA") {
        v.push(l.join("Microsoft").join("Windows").join("Fonts"));
    }
    for d in [
        "/System/Library/Fonts",
        "/Library/Fonts",
        "/usr/share/fonts",
        "/usr/local/share/fonts",
    ] {
        v.push(PathBuf::from(d));
    }
    if let Some(h) = env("HOME").or_else(|| env("USERPROFILE")) {
        v.push(h.join("Library").join("Fonts"));
        v.push(h.join(".fonts"));
        v.push(h.join(".local").join("share").join("fonts"));
    }
    v
}

fn is_font_file(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "ttf" | "otf" | "ttc" | "otc"
        )
    })
}

/// Font files below `dir`, in path order (a few levels deep: the folders are
/// flat on Windows and nested by vendor on Linux).
fn font_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            if depth < 6 {
                font_files(&p, depth + 1, out);
            }
        } else if is_font_file(&p) {
            out.push(p);
        }
    }
}

fn name_of(font: &skrifa::FontRef, id: StringId) -> Option<String> {
    let s: String = font
        .localized_strings(id)
        .english_or_first()?
        .chars()
        .collect();
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The faces of one font file.
fn faces_of(path: &Path) -> Vec<Face> {
    let Ok(data) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = FileRef::new(&data) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, font) in file.fonts().enumerate() {
        let Ok(font) = font else { continue };
        let family = name_of(&font, StringId::TYPOGRAPHIC_FAMILY_NAME)
            .or_else(|| name_of(&font, StringId::FAMILY_NAME));
        let style = name_of(&font, StringId::TYPOGRAPHIC_SUBFAMILY_NAME)
            .or_else(|| name_of(&font, StringId::SUBFAMILY_NAME))
            .unwrap_or_default();
        let Some(family) = family else { continue };
        if family.starts_with('.') {
            continue;
        }
        let regular = matches!(
            style.to_ascii_lowercase().as_str(),
            "regular" | "book" | "roman" | "normal" | ""
        );
        out.push(Face {
            family,
            path: path.to_path_buf(),
            index: i as u32,
            rank: if regular { 0 } else { 1 },
        });
    }
    out
}

fn scan(folders: &[PathBuf]) -> Index {
    let mut files = Vec::new();
    for f in folders {
        font_files(f, 0, &mut files);
    }
    let mut index = Index::new();
    for path in files {
        for face in faces_of(&path) {
            let key = face.family.to_lowercase();
            // The regular face; of equals, the one found first (path order).
            match index.get(&key) {
                Some(old) if old.rank <= face.rank => {}
                _ => {
                    index.insert(key, face);
                }
            }
        }
    }
    index
}

/// Fonts found in folders, loaded on demand.
struct Folders {
    folders: Vec<PathBuf>,
    index: OnceLock<Index>,
    cache: Mutex<HashMap<PathBuf, Arc<[u8]>>>,
}

impl Folders {
    fn new(folders: Vec<PathBuf>) -> Self {
        Folders {
            folders,
            index: OnceLock::new(),
            cache: Mutex::new(HashMap::new()),
        }
    }

    fn index(&self) -> &Index {
        self.index.get_or_init(|| scan(&self.folders))
    }
}

impl FontProvider for Folders {
    fn families(&self) -> Vec<String> {
        self.index().values().map(|f| f.family.clone()).collect()
    }

    fn load(&self, family: &str) -> Option<(Arc<[u8]>, u32)> {
        let face = self.index().get(&family.trim().to_lowercase())?.clone();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(data) = cache.get(&face.path) {
            return Some((data.clone(), face.index));
        }
        let data: Arc<[u8]> = Arc::from(std::fs::read(&face.path).ok()?);
        cache.insert(face.path, data.clone());
        Some((data, face.index))
    }
}

/// A provider for fonts in the given folders (the standard ones are
/// [`install_system_fonts`]).
pub fn folder_provider(folders: Vec<PathBuf>) -> Arc<dyn FontProvider> {
    Arc::new(Folders::new(folders))
}

/// Lets sketch text use the fonts installed on this machine (see the module
/// documentation). Safe to call more than once; the folders are read in the
/// background, the first time a font list or a font is asked for.
pub fn install_system_fonts() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let provider = Arc::new(Folders::new(font_folders()));
        // Start reading the folders now; whoever asks meanwhile waits for it.
        let warm = provider.clone();
        let _ = std::thread::Builder::new()
            .name("system-fonts".into())
            .spawn(move || {
                warm.index();
            });
        add_font_provider(provider);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_fonts_lists_and_loads_its_families() {
        let dir = std::env::temp_dir().join(format!("deuteriumcad-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(
            dir.join("nested").join("Hack-Regular.ttf"),
            epaint_default_fonts::HACK_REGULAR,
        )
        .unwrap();
        std::fs::write(dir.join("readme.txt"), b"not a font").unwrap();
        std::fs::write(dir.join("broken.ttf"), b"not a font either").unwrap();
        let p = folder_provider(vec![dir.clone(), dir.join("missing")]);
        let families = p.families();
        assert_eq!(families, vec!["Hack".to_string()]);
        let (data, index) = p.load("hack").unwrap();
        assert_eq!(index, 0);
        assert_eq!(&data[..], epaint_default_fonts::HACK_REGULAR);
        assert!(p.load("Nothing").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_standard_folders_scan_without_trouble() {
        // Whatever this machine has: the list is sorted by family and every
        // family loads.
        let p = folder_provider(font_folders());
        let families = p.families();
        let mut sorted: Vec<String> = families.clone();
        sorted.sort_by_key(|f| f.to_lowercase());
        assert_eq!(families, sorted);
        if let Some(f) = families.first() {
            assert!(p.load(f).is_some());
        }
    }
}
