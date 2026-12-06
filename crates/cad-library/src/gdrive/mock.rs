//! An in-memory Drive for tests: files with names, parents, app properties,
//! trash flags and text content, and the `q` subset [`super::DriveStore`]
//! uses (`'id' in parents`, `name = '..'`, `mimeType = '..'`, `trashed =
//! true|false`, `appProperties has { key='k' and value='v' }`, joined by
//! `and`).

use super::{FOLDER_MIME, Transport};
use crate::{LibraryError, LibraryResult};
use serde_json::{Map, Value, json};
use std::sync::Mutex;

#[derive(Clone, Debug)]
struct File {
    name: String,
    mime: String,
    parents: Vec<String>,
    props: Map<String, Value>,
    trashed: bool,
    content: Vec<u8>,
    modified: u64,
}

/// An in-memory Google Drive.
#[derive(Default)]
pub struct MemoryDrive {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    files: Vec<(String, File)>,
    next: u64,
    calls: u64,
}

impl MemoryDrive {
    /// An empty drive.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many API calls were made (to check listings stay cheap).
    pub fn calls(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).calls
    }

    /// Names of the files whose parent is `parent` (trashed ones included),
    /// sorted.
    pub fn names_under(&self, parent: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .files
            .iter()
            .filter(|(_, f)| f.parents.iter().any(|p| p == parent))
            .map(|(_, f)| f.name.clone())
            .collect();
        v.sort();
        v
    }

    fn to_json(id: &str, f: &File) -> Value {
        json!({
            "id": id,
            "name": f.name,
            "mimeType": f.mime,
            "parents": f.parents,
            "appProperties": Value::Object(f.props.clone()),
            "trashed": f.trashed,
            "modifiedTime": super::to_rfc3339(f.modified),
            "size": f.content.len().to_string(),
        })
    }
}

/// One `q` term.
enum Term {
    Parent(String),
    Name(String),
    Mime(String),
    Trashed(bool),
    Prop(String, String),
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix('\'').unwrap_or(s);
    let s = s.strip_suffix('\'').unwrap_or(s);
    s.replace("\\'", "'").replace("\\\\", "\\")
}

fn parse_q(q: &str) -> Vec<Term> {
    // Split on " and " outside braces.
    let mut terms = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    let b = q.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && q[i..].starts_with(" and ") {
            terms.push(q[start..i].to_string());
            i += 5;
            start = i;
            continue;
        }
        i += 1;
    }
    terms.push(q[start..].to_string());
    terms
        .iter()
        .map(|t| {
            let t = t.trim();
            if let Some(rest) = t.strip_suffix(" in parents") {
                Term::Parent(unquote(rest))
            } else if let Some(rest) = t.strip_prefix("name = ") {
                Term::Name(unquote(rest))
            } else if let Some(rest) = t.strip_prefix("mimeType = ") {
                Term::Mime(unquote(rest))
            } else if let Some(rest) = t.strip_prefix("trashed = ") {
                Term::Trashed(rest.trim() == "true")
            } else if let Some(rest) = t.strip_prefix("appProperties has ") {
                let inner = rest.trim().trim_start_matches('{').trim_end_matches('}');
                let mut key = String::new();
                let mut value = String::new();
                for part in inner.split(" and ") {
                    let part = part.trim();
                    if let Some(k) = part.strip_prefix("key=") {
                        key = unquote(k);
                    } else if let Some(v) = part.strip_prefix("value=") {
                        value = unquote(v);
                    }
                }
                Term::Prop(key, value)
            } else {
                panic!("unsupported q term in the mock drive: {t:?}")
            }
        })
        .collect()
}

impl Transport for MemoryDrive {
    fn list(&self, q: &str) -> LibraryResult<Vec<Value>> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.calls += 1;
        let terms = parse_q(q);
        let mut out: Vec<Value> = g
            .files
            .iter()
            .filter(|(_, f)| {
                terms.iter().all(|t| match t {
                    Term::Parent(p) => f.parents.iter().any(|x| x == p),
                    Term::Name(n) => &f.name == n,
                    Term::Mime(m) => &f.mime == m,
                    Term::Trashed(x) => f.trashed == *x,
                    Term::Prop(k, v) => f.props.get(k).and_then(|x| x.as_str()) == Some(v),
                })
            })
            .map(|(id, f)| Self::to_json(id, f))
            .collect();
        out.sort_by_key(|v| v["name"].as_str().unwrap_or_default().to_string());
        Ok(out)
    }

    fn get(&self, id: &str) -> LibraryResult<Value> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.calls += 1;
        g.files
            .iter()
            .find(|(i, _)| i == id)
            .map(|(i, f)| Self::to_json(i, f))
            .ok_or_else(|| LibraryError::NotFound(id.to_string()))
    }

    fn create(&self, meta: Value, content: Option<&[u8]>) -> LibraryResult<Value> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.calls += 1;
        g.next += 1;
        let id = format!("f{}", g.next);
        let f = File {
            name: meta["name"].as_str().unwrap_or_default().to_string(),
            mime: meta["mimeType"]
                .as_str()
                .unwrap_or(if content.is_some() {
                    "text/plain"
                } else {
                    FOLDER_MIME
                })
                .to_string(),
            parents: meta["parents"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            props: meta["appProperties"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
            trashed: false,
            content: content.unwrap_or_default().to_vec(),
            modified: crate::now(),
        };
        let v = Self::to_json(&id, &f);
        g.files.push((id, f));
        Ok(v)
    }

    fn update(
        &self,
        id: &str,
        meta: Value,
        content: Option<&[u8]>,
        add_parent: Option<&str>,
        remove_parent: Option<&str>,
    ) -> LibraryResult<Value> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.calls += 1;
        let (_, f) = g
            .files
            .iter_mut()
            .find(|(i, _)| i == id)
            .ok_or_else(|| LibraryError::NotFound(id.to_string()))?;
        if let Some(n) = meta["name"].as_str() {
            f.name = n.to_string();
        }
        if let Some(t) = meta["trashed"].as_bool() {
            f.trashed = t;
        }
        if let Some(p) = meta["appProperties"].as_object() {
            for (k, v) in p {
                if v.is_null() {
                    f.props.remove(k);
                } else {
                    f.props.insert(k.clone(), v.clone());
                }
            }
        }
        if let Some(c) = content {
            f.content = c.to_vec();
        }
        if let Some(r) = remove_parent {
            f.parents.retain(|p| p != r);
        }
        if let Some(a) = add_parent {
            f.parents.push(a.to_string());
        }
        f.modified = crate::now();
        Ok(Self::to_json(id, f))
    }

    fn download(&self, id: &str) -> LibraryResult<Vec<u8>> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.calls += 1;
        g.files
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, f)| f.content.clone())
            .ok_or_else(|| LibraryError::NotFound(id.to_string()))
    }

    fn delete(&self, id: &str) -> LibraryResult<()> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.calls += 1;
        // Deleting a folder deletes what is under it.
        let mut gone = vec![id.to_string()];
        loop {
            let more: Vec<String> = g
                .files
                .iter()
                .filter(|(i, f)| !gone.contains(i) && f.parents.iter().any(|p| gone.contains(p)))
                .map(|(i, _)| i.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            gone.extend(more);
        }
        let before = g.files.len();
        g.files.retain(|(i, _)| !gone.contains(i));
        if g.files.len() == before {
            return Err(LibraryError::NotFound(id.to_string()));
        }
        Ok(())
    }
}
