//! The `library.*` commands: the Data Panel over the session's hubs
//! (`docs/behaviour/data-panel.md` §7).
//!
//! Every command takes an optional `hub` (the tab name; defaults to the open
//! document's hub, else the only configured hub) and paths as
//! `Project/Folder/Name` strings. Opening and saving go through the native
//! document bytes, so a version is exactly what `document.save` would write.

use super::*;
use crate::library::DesignRef;
use cad_library::{DesignMeta, Entry, EntryKind, Hub, HubKind, LibPath, TrashedEntry, VersionInfo};

/// The bytes of a version for `doc`: every library conversion to the native
/// container goes through here.
fn document_bytes(doc: &cad_doc::Document) -> ApiResult<Vec<u8>> {
    Ok(cad_io::native::document_to_bytes(doc)?)
}

/// The document of a version's bytes: every library conversion from the
/// native container goes through here.
fn document_of(bytes: &[u8]) -> ApiResult<cad_doc::Document> {
    // Version 2 containers and version 1 text alike.
    Ok(cad_io::native::document_from_bytes(bytes)?)
}

fn lib_path(args: &Value, key: &str) -> ApiResult<LibPath> {
    LibPath::parse(str_req(args, key)?).map_err(|e| ApiError::InvalidParam(e.to_string()))
}

fn lib_path_opt(args: &Value, key: &str) -> ApiResult<Option<LibPath>> {
    match str_opt(args, key)? {
        Some(p) => Ok(Some(
            LibPath::parse(p).map_err(|e| ApiError::InvalidParam(e.to_string()))?,
        )),
        None => Ok(None),
    }
}

fn lib_err(e: cad_library::LibraryError) -> ApiError {
    use cad_library::LibraryError as L;
    match e {
        L::InvalidName(..) | L::Invalid(_) => ApiError::InvalidParam(e.to_string()),
        L::NotFound(_) | L::Exists(_) => ApiError::State(e.to_string()),
        L::Io(_) | L::Format(_) => ApiError::Failed(e.to_string()),
    }
}

fn entry_json(e: &Entry) -> Value {
    let (kind, extra) = match &e.kind {
        EntryKind::Project { pinned } => ("project", json!({"pinned": pinned})),
        EntryKind::Folder => ("folder", json!({})),
        EntryKind::Design {
            latest,
            milestone,
            versions,
        } => (
            "design",
            json!({"latest": latest, "milestone": milestone, "versions": versions}),
        ),
    };
    let mut v = json!({
        "name": e.name,
        "path": e.path.to_string(),
        "kind": kind,
        "updated": e.updated,
        "updated_text": cad_library::format_time(e.updated),
    });
    if let (Value::Object(m), Value::Object(x)) = (&mut v, extra) {
        m.extend(x);
    }
    v
}

fn version_json(v: &VersionInfo) -> Value {
    json!({
        "number": v.number,
        "label": v.label(),
        "description": v.description,
        "milestone": v.milestone,
        "author": v.author,
        "time": v.time,
        "time_text": cad_library::format_time(v.time),
        "promoted_from": v.promoted_from,
        "size": v.size,
        "size_text": cad_library::format_size(v.size),
    })
}

fn meta_json(path: &LibPath, m: &DesignMeta) -> Value {
    json!({
        "name": m.name,
        "path": path.to_string(),
        "created": m.created,
        "latest": m.latest().map(|v| v.number).unwrap_or(0),
        "versions": m.versions.iter().map(version_json).collect::<Vec<_>>(),
        "total_size": m.total_size(),
        "total_size_text": cad_library::format_size(m.total_size()),
    })
}

fn trashed_json(t: &TrashedEntry) -> Value {
    let mut v = entry_json(&t.entry);
    v["original"] = json!(t.original.to_string());
    v["trashed"] = json!(t.trashed);
    v["trashed_text"] = json!(cad_library::format_time(t.trashed));
    v
}

/// The open document's place in the library, for `document.info` and the
/// title bar.
pub fn design_json(s: &Session) -> Value {
    match &s.library.design {
        Some(d) => json!({
            "hub": d.hub,
            "path": d.path.to_string(),
            "name": d.name(),
            "version": d.version,
            "latest": d.latest,
            "out_of_date": d.out_of_date(),
        }),
        None => Value::Null,
    }
}

/// `milestone` argument: absent → not a milestone; `true` or a string → a
/// milestone with that name (`""` for `true`); `false` → none.
fn milestone_opt(args: &Value) -> ApiResult<Option<String>> {
    match get(args, "milestone") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(String::new())),
        Some(Value::Bool(false)) => Ok(None),
        Some(Value::String(n)) => Ok(Some(n.clone())),
        Some(_) => Err(ApiError::InvalidParam(
            "'milestone' is a boolean or the milestone name".into(),
        )),
    }
}

/// The hub store and its resolved name.
fn hub_of(
    s: &Session,
    args: &Value,
) -> ApiResult<(std::sync::Arc<dyn cad_library::Store>, String)> {
    let name = str_opt(args, "hub")?;
    let store = s.library.store(name)?;
    let resolved = s
        .library
        .resolve_name(name)
        .unwrap_or_else(|| store.name().to_string());
    Ok((store, resolved))
}

/// The design path of a command: `path`, else the open document's design.
fn design_path(s: &Session, args: &Value) -> ApiResult<LibPath> {
    match lib_path_opt(args, "path")? {
        Some(p) => Ok(p),
        None => s
            .library
            .design
            .as_ref()
            .map(|d| d.path.clone())
            .ok_or_else(|| {
                ApiError::InvalidParam(
                    "pass 'path', or open a design from the library first".into(),
                )
            }),
    }
}

/// Loads a version into the session as the open document.
fn open_version(
    s: &mut Session,
    store: &dyn cad_library::Store,
    hub: String,
    path: LibPath,
    meta: &DesignMeta,
    version: u32,
) -> ApiResult<Value> {
    let bytes = store.read_version(&path, version).map_err(lib_err)?;
    let doc = document_of(&bytes)?;
    s.document = doc;
    s.path = None;
    s.selection.clear();
    s.active_sketch = None;
    if let Some(c) = &mut s.clipboard {
        c.forget_origin();
    }
    let latest = meta.latest().map(|v| v.number).unwrap_or(version);
    s.library.design = Some(DesignRef {
        hub,
        path,
        version,
        latest,
    });
    let regen = s.regenerate();
    let mut out = json!({
        "design": design_json(s),
        "features": s.document.features().len(),
        "regeneration": regen,
    });
    if version < latest {
        out["note"] = json!(format!(
            "v{version} is out of date (the latest is v{latest}); Save is refused, use library.save_as_latest"
        ));
    }
    Ok(out)
}

/// Appends the open document as a new version of `path` in `store`.
fn save_into(
    s: &mut Session,
    store: &dyn cad_library::Store,
    hub: String,
    path: LibPath,
    description: &str,
    milestone: Option<&str>,
) -> ApiResult<Value> {
    let bytes = document_bytes(&s.document)?;
    let v = store
        .save_version(&path, &bytes, description, milestone)
        .map_err(lib_err)?;
    s.path = None;
    s.library.design = Some(DesignRef {
        hub,
        path: path.clone(),
        version: v.number,
        latest: v.number,
    });
    s.revision += 1;
    Ok(json!({
        "design": design_json(s),
        "version": version_json(&v),
    }))
}

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "library.hubs" => {
            let hubs: Vec<Value> = s
                .library
                .hubs()
                .iter()
                .map(|h| {
                    let (kind, path, account) = match &h.hub.kind {
                        HubKind::Folder { root } => ("folder", root.display().to_string(), None),
                        HubKind::GoogleDrive {
                            root_name, account, ..
                        } => ("gdrive", root_name.clone(), Some(account.clone())),
                    };
                    json!({
                        "name": h.hub.name,
                        "kind": kind,
                        "path": path,
                        "account": account,
                        "ok": h.store.is_ok(),
                        "error": h.store.as_ref().err(),
                    })
                })
                .collect();
            Ok(json!({"hubs": hubs, "design": design_json(s)}))
        }
        "library.add_hub" => {
            let name = str_req(args, "name")?.to_string();
            let kind = match str_opt(args, "kind")?.unwrap_or("folder") {
                "folder" => {
                    let root = PathBuf::from(str_req(args, "path")?);
                    let create = bool_opt(args, "create", false)?;
                    if create && !root.exists() {
                        std::fs::create_dir_all(&root).map_err(|e| {
                            ApiError::Failed(format!("cannot create {}: {e}", root.display()))
                        })?;
                    }
                    HubKind::Folder { root }
                }
                "gdrive" => {
                    drive_restore(s, &name, args)?;
                    HubKind::GoogleDrive {
                        root_name: str_opt(args, "root_name")?
                            .unwrap_or("DeuteriumCAD Library")
                            .to_string(),
                        root_id: str_opt(args, "root_id")?.map(str::to_string),
                        account: str_opt(args, "account")?.unwrap_or("").to_string(),
                    }
                }
                other => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown hub kind '{other}' (folder or gdrive)"
                    )));
                }
            };
            let h = s.library.add_hub(Hub { name, kind })?.clone();
            if let Err(e) = &h.store
                && matches!(h.hub.kind, HubKind::Folder { .. })
            {
                return Err(ApiError::State(format!("hub '{}': {e}", h.hub.name)));
            }
            Ok(json!({"name": h.hub.name, "ok": h.store.is_ok(), "error": h.store.as_ref().err()}))
        }
        "library.drive_login" | "library.drive_finish" | "library.drive_tokens" => {
            drive_command(s, name, args)
        }
        "library.remove_hub" => {
            let hub = s.library.remove_hub(str_req(args, "name")?)?;
            Ok(json!({"name": hub.name, "removed": true}))
        }
        "library.list" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path_opt(args, "path")?.unwrap_or_default();
            let entries = store.list(&path).map_err(lib_err)?;
            Ok(json!({
                "hub": hub,
                "path": path.to_string(),
                "entries": entries.iter().map(entry_json).collect::<Vec<_>>(),
            }))
        }
        "library.new_project" => {
            let (store, hub) = hub_of(s, args)?;
            let e = store.new_project(str_req(args, "name")?).map_err(lib_err)?;
            Ok(json!({"hub": hub, "entry": entry_json(&e)}))
        }
        "library.new_folder" => {
            let (store, hub) = hub_of(s, args)?;
            let parent = lib_path(args, "path")?;
            let e = store
                .new_folder(&parent, str_req(args, "name")?)
                .map_err(lib_err)?;
            Ok(json!({"hub": hub, "entry": entry_json(&e)}))
        }
        "library.pin" => {
            let (store, hub) = hub_of(s, args)?;
            let project = str_req(args, "project")?;
            let pinned = bool_opt(args, "pinned", true)?;
            store.pin(project, pinned).map_err(lib_err)?;
            Ok(json!({"hub": hub, "project": project, "pinned": pinned}))
        }
        "library.rename" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path(args, "path")?;
            let e = store
                .rename(&path, str_req(args, "name")?)
                .map_err(lib_err)?;
            // The open document follows its design.
            if let Some(d) = &mut s.library.design
                && d.hub == hub
                && d.path.starts_with(&path)
            {
                let rest = d.path.0[path.0.len()..].to_vec();
                d.path = rest.iter().fold(e.path.clone(), |p, seg| p.join(seg));
            }
            Ok(json!({"hub": hub, "entry": entry_json(&e)}))
        }
        "library.move" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path(args, "path")?;
            let to = lib_path(args, "to")?;
            let e = store.move_item(&path, &to).map_err(lib_err)?;
            if let Some(d) = &mut s.library.design
                && d.hub == hub
                && d.path.starts_with(&path)
            {
                let rest = d.path.0[path.0.len()..].to_vec();
                d.path = rest.iter().fold(e.path.clone(), |p, seg| p.join(seg));
            }
            Ok(json!({"hub": hub, "entry": entry_json(&e)}))
        }
        "library.copy" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path(args, "path")?;
            let to = lib_path(args, "to")?;
            let e = store
                .copy_item(&path, &to, str_opt(args, "name")?)
                .map_err(lib_err)?;
            Ok(json!({"hub": hub, "entry": entry_json(&e)}))
        }
        "library.trash" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path(args, "path")?;
            let t = store.trash(&path).map_err(lib_err)?;
            if let Some(d) = &s.library.design
                && d.hub == hub
                && d.path.starts_with(&path)
            {
                // The open document stays open as an unsaved copy.
                s.library.design = None;
            }
            Ok(json!({"hub": hub, "trashed": trashed_json(&t)}))
        }
        "library.trash_list" => {
            let (store, hub) = hub_of(s, args)?;
            let project = str_req(args, "project")?;
            let items = store.list_trash(project).map_err(lib_err)?;
            Ok(json!({
                "hub": hub,
                "project": project,
                "entries": items.iter().map(trashed_json).collect::<Vec<_>>(),
            }))
        }
        "library.restore" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path(args, "path")?;
            let project = path
                .project()
                .ok_or_else(|| ApiError::InvalidParam("'path' needs a project".into()))?
                .to_string();
            let e = store.restore(&project, &path).map_err(lib_err)?;
            Ok(json!({"hub": hub, "entry": entry_json(&e)}))
        }
        "library.delete" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path(args, "path")?;
            let project = path
                .project()
                .ok_or_else(|| ApiError::InvalidParam("'path' needs a project".into()))?
                .to_string();
            store.delete_forever(&project, &path).map_err(lib_err)?;
            Ok(json!({"hub": hub, "path": path.to_string(), "deleted": true}))
        }
        "library.trash_project" => {
            let (store, hub) = hub_of(s, args)?;
            let project = str_req(args, "project")?;
            store.trash_project(project).map_err(lib_err)?;
            if let Some(d) = &s.library.design
                && d.hub == hub
                && d.path.project() == Some(project)
            {
                s.library.design = None;
            }
            Ok(json!({"hub": hub, "project": project, "trashed": true}))
        }
        "library.versions" => {
            let (store, hub) = hub_of(s, args)?;
            let path = design_path(s, args)?;
            let meta = store.versions(&path).map_err(lib_err)?;
            let mut out = meta_json(&path, &meta);
            out["hub"] = json!(hub);
            Ok(out)
        }
        "library.open" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path(args, "path")?;
            let meta = store.versions(&path).map_err(lib_err)?;
            let latest = meta
                .latest()
                .map(|v| v.number)
                .ok_or_else(|| ApiError::State(format!("'{path}' has no versions")))?;
            let version = match int_opt(args, "version")? {
                Some(v) if v >= 1 => v as u32,
                Some(_) => return Err(ApiError::InvalidParam("'version' starts at 1".into())),
                None => latest,
            };
            if meta.version(version).is_none() {
                return Err(ApiError::State(format!("'{path}' has no v{version}")));
            }
            open_version(s, store.as_ref(), hub, path, &meta, version)
        }
        "library.save" => {
            let (store, hub) = hub_of(s, args)?;
            let description = str_opt(args, "description")?.unwrap_or("");
            let milestone = milestone_opt(args)?;
            let path = match lib_path_opt(args, "path")? {
                Some(p) => {
                    // A first save (or a save into a different design): the
                    // path must be free or be the open document's design.
                    let same = s
                        .library
                        .design
                        .as_ref()
                        .is_some_and(|d| d.hub == hub && d.path == p);
                    if !same && store.versions(&p).is_ok() {
                        return Err(ApiError::State(format!(
                            "'{p}' exists; open it and save, or use library.save_as with a new name"
                        )));
                    }
                    p
                }
                None => s
                    .library
                    .design
                    .as_ref()
                    .filter(|d| d.hub == hub)
                    .map(|d| d.path.clone())
                    .ok_or_else(|| {
                        ApiError::InvalidParam(
                            "the document is not in the library yet; pass 'path' (Project/Folder/Name)".into(),
                        )
                    })?,
            };
            if let Some(d) = &s.library.design
                && d.hub == hub
                && d.path == path
            {
                if d.out_of_date() {
                    return Err(ApiError::State(format!(
                        "v{} is open but the latest is v{}: the design is out of date; use library.save_as_latest",
                        d.version, d.latest
                    )));
                }
                if let Ok(meta) = store.versions(&path)
                    && meta.latest().map(|v| v.number).unwrap_or(0) != d.latest
                {
                    return Err(ApiError::State(
                        "the design changed in the library since it was opened; reopen it or use library.save_as_latest".into(),
                    ));
                }
            }
            if milestone.is_some() && store.versions(&path).is_err() {
                return Err(ApiError::InvalidParam(
                    "a milestone is not available on the first save".into(),
                ));
            }
            save_into(
                s,
                store.as_ref(),
                hub,
                path,
                description,
                milestone.as_deref(),
            )
        }
        "library.save_as" => {
            let (store, hub) = hub_of(s, args)?;
            let path = lib_path(args, "path")?;
            if store.versions(&path).is_ok() {
                return Err(ApiError::State(format!("'{path}' already exists")));
            }
            let description = str_opt(args, "description")?.unwrap_or("");
            save_into(s, store.as_ref(), hub, path, description, None)
        }
        "library.save_as_latest" => {
            let (store, hub) = hub_of(s, args)?;
            let d = s
                .library
                .design
                .clone()
                .filter(|d| d.hub == hub)
                .ok_or_else(|| {
                    ApiError::State("the document is not open from this library".into())
                })?;
            let description = str_opt(args, "description")?.unwrap_or("");
            let milestone = milestone_opt(args)?;
            let mut out = save_into(
                s,
                store.as_ref(),
                hub,
                d.path.clone(),
                description,
                milestone.as_deref(),
            )?;
            out["from_version"] = json!(d.version);
            Ok(out)
        }
        "library.promote" => {
            let (store, hub) = hub_of(s, args)?;
            let path = design_path(s, args)?;
            let version = int_req(args, "version")?;
            if version < 1 {
                return Err(ApiError::InvalidParam("'version' starts at 1".into()));
            }
            let description = str_opt(args, "description")?.unwrap_or("");
            let milestone = milestone_opt(args)?;
            let v = store
                .promote(&path, version as u32, description, milestone.as_deref())
                .map_err(lib_err)?;
            // The promoted content becomes the open document when that design
            // is open at its latest version (the timeline is reloaded).
            let reopen = s
                .library
                .design
                .as_ref()
                .is_some_and(|d| d.hub == hub && d.path == path && !d.out_of_date());
            let mut out =
                json!({"hub": hub, "path": path.to_string(), "version": version_json(&v)});
            if reopen {
                let meta = store.versions(&path).map_err(lib_err)?;
                let opened = open_version(s, store.as_ref(), hub, path, &meta, v.number)?;
                out["design"] = opened["design"].clone();
                out["reopened"] = json!(true);
            } else if let Some(d) = &mut s.library.design
                && d.hub == hub
                && d.path == path
            {
                d.latest = v.number;
            }
            Ok(out)
        }
        "library.set_milestone" => {
            let (store, hub) = hub_of(s, args)?;
            let path = design_path(s, args)?;
            let version = int_req(args, "version")?;
            if version < 1 {
                return Err(ApiError::InvalidParam("'version' starts at 1".into()));
            }
            let clear = bool_opt(args, "clear", false)?;
            let milestone = if clear {
                None
            } else {
                Some(str_opt(args, "name")?.unwrap_or("").to_string())
            };
            let v = store
                .set_milestone(
                    &path,
                    version as u32,
                    milestone.as_deref(),
                    str_opt(args, "description")?,
                )
                .map_err(lib_err)?;
            Ok(json!({"hub": hub, "path": path.to_string(), "version": version_json(&v)}))
        }
        "library.upload" => {
            let (store, hub) = hub_of(s, args)?;
            let folder = lib_path(args, "path")?;
            let file = PathBuf::from(str_req(args, "file")?);
            let ext = file
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if ext != cad_io::NATIVE_EXTENSION {
                return Err(ApiError::InvalidParam(format!(
                    "only .{} documents can be uploaded; import other formats with io.import and save",
                    cad_io::NATIVE_EXTENSION
                )));
            }
            let bytes = std::fs::read(&file)
                .map_err(|e| ApiError::Failed(format!("cannot read {}: {e}", file.display())))?;
            // The bytes are validated as a document before they are stored.
            document_of(&bytes)?;
            let name = match str_opt(args, "name")? {
                Some(n) => n.to_string(),
                None => file
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Upload")
                    .to_string(),
            };
            let path = folder.join(&name);
            if store.versions(&path).is_ok() {
                return Err(ApiError::State(format!("'{path}' already exists")));
            }
            let description = str_opt(args, "description")?.unwrap_or("Uploaded");
            let v = store
                .save_version(&path, &bytes, description, None)
                .map_err(lib_err)?;
            Ok(json!({"hub": hub, "path": path.to_string(), "version": version_json(&v)}))
        }
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

/// Restores a Google Drive hub's sign-in from a stored refresh token
/// (`client_id`, `client_secret`, `refresh_token`).
#[cfg(feature = "gdrive")]
fn drive_restore(s: &mut Session, hub: &str, args: &Value) -> ApiResult<()> {
    use cad_library::gdrive::oauth::{Client, RefreshingTokens, Tokens};
    let client = Client {
        client_id: str_req(args, "client_id")?.to_string(),
        client_secret: str_opt(args, "client_secret")?.unwrap_or("").to_string(),
    };
    let refresh = str_opt(args, "refresh_token")?.unwrap_or("").to_string();
    if refresh.is_empty() {
        // The hub is added signed out; library.drive_login signs in.
        return Ok(());
    }
    let tokens = Tokens {
        refresh_token: refresh,
        ..Tokens::default()
    };
    let mut state = s.library.drive.lock().unwrap_or_else(|e| e.into_inner());
    state.tokens.insert(
        hub.to_string(),
        std::sync::Arc::new(RefreshingTokens::new(client, tokens)),
    );
    Ok(())
}

#[cfg(not(feature = "gdrive"))]
fn drive_restore(_s: &mut Session, _hub: &str, _args: &Value) -> ApiResult<()> {
    Err(ApiError::State(
        "this build has no Google Drive support (feature gdrive)".into(),
    ))
}

/// `library.drive_login {name, client_id, client_secret?}`: starts the
/// browser consent and returns the URL to open; `library.drive_finish
/// {name, timeout?}` waits for the redirect, keeps the tokens and opens the
/// hub; `library.drive_tokens {name}` returns the refresh token to persist.
#[cfg(feature = "gdrive")]
fn drive_command(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    use cad_library::gdrive::oauth::{Client, Consent, RefreshingTokens};
    let hub = str_req(args, "name")?.to_string();
    match name {
        "library.drive_login" => {
            let client = Client {
                client_id: str_req(args, "client_id")?.to_string(),
                client_secret: str_opt(args, "client_secret")?.unwrap_or("").to_string(),
            };
            let consent = Consent::start(&client).map_err(lib_err)?;
            let url = consent.url.clone();
            let mut state = s.library.drive.lock().unwrap_or_else(|e| e.into_inner());
            state.pending = Some((hub.clone(), client, consent));
            Ok(
                json!({"name": hub, "url": url, "next": "open the URL in a browser, then run library.drive_finish"}),
            )
        }
        "library.drive_finish" => {
            let timeout = f64_opt(args, "timeout")?.unwrap_or(180.0).max(1.0);
            let pending = {
                let mut state = s.library.drive.lock().unwrap_or_else(|e| e.into_inner());
                state.pending.take()
            };
            let Some((pending_hub, client, consent)) = pending else {
                return Err(ApiError::State(
                    "no sign-in is in progress; run library.drive_login first".into(),
                ));
            };
            if pending_hub != hub {
                return Err(ApiError::InvalidParam(format!(
                    "the sign-in in progress is for hub '{pending_hub}'"
                )));
            }
            let tokens = consent
                .wait(std::time::Duration::from_secs_f64(timeout))
                .map_err(lib_err)?;
            let refresh = tokens.refresh_token.clone();
            {
                let mut state = s.library.drive.lock().unwrap_or_else(|e| e.into_inner());
                state.tokens.insert(
                    hub.clone(),
                    std::sync::Arc::new(RefreshingTokens::new(client, tokens)),
                );
            }
            let exists = s.library.hubs().iter().any(|h| h.hub.name == hub);
            let h = if exists {
                s.library.reopen(&hub)?.clone()
            } else {
                s.library
                    .add_hub(Hub {
                        name: hub.clone(),
                        kind: HubKind::GoogleDrive {
                            root_name: str_opt(args, "root_name")?
                                .unwrap_or("DeuteriumCAD Library")
                                .to_string(),
                            root_id: None,
                            account: str_opt(args, "account")?.unwrap_or("").to_string(),
                        },
                    })?
                    .clone()
            };
            Ok(json!({
                "name": h.hub.name,
                "ok": h.store.is_ok(),
                "error": h.store.as_ref().err(),
                "refresh_token": refresh,
            }))
        }
        _ => {
            let state = s.library.drive.lock().unwrap_or_else(|e| e.into_inner());
            match crate::library::drive::tokens_of(&state, &hub) {
                Some(t) => Ok(json!({"name": hub, "refresh_token": t.refresh_token})),
                None => Err(ApiError::State(format!("hub '{hub}' is not signed in"))),
            }
        }
    }
}

#[cfg(not(feature = "gdrive"))]
fn drive_command(_s: &mut Session, _name: &str, _args: &Value) -> ApiResult<Value> {
    Err(ApiError::State(
        "this build has no Google Drive support (feature gdrive)".into(),
    ))
}
