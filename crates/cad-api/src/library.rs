//! The session's view of the design library: the configured hubs (storage
//! locations, one tab each in the Data Panel) and where the open document
//! lives in them, if anywhere. See `docs/behaviour/data-panel.md`.

use crate::{ApiError, ApiResult};
use cad_library::folder::FolderStore;
use cad_library::{Hub, HubKind, LibPath, Store};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

/// Google Drive sign-in state (feature `gdrive`): the OAuth client, the
/// tokens per hub and a consent in progress.
#[cfg(feature = "gdrive")]
pub mod drive {
    use cad_library::gdrive::oauth::{Client, Consent, RefreshingTokens, Tokens};
    use std::collections::HashMap;
    use std::sync::Arc;

    /// Per-session Drive state.
    #[derive(Default)]
    pub struct DriveState {
        /// The refreshing token source of each Google Drive hub, by hub name.
        pub tokens: HashMap<String, Arc<RefreshingTokens>>,
        /// A consent the browser has been sent to, with the hub it is for.
        pub pending: Option<(String, Client, Consent)>,
    }

    /// The tokens of a hub (to persist the refresh token).
    pub fn tokens_of(state: &DriveState, hub: &str) -> Option<Tokens> {
        state.tokens.get(hub).map(|t| t.tokens())
    }
}

/// Where the open document came from in the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesignRef {
    /// The hub (tab) name.
    pub hub: String,
    /// The design path inside the hub.
    pub path: LibPath,
    /// The version that was opened (or just saved).
    pub version: u32,
    /// The latest version the design had when it was opened or saved: when
    /// `version < latest` the document is out of date and Save is refused
    /// (Save As Latest instead).
    pub latest: u32,
}

impl DesignRef {
    /// Is an older version open?
    pub fn out_of_date(&self) -> bool {
        self.version < self.latest
    }

    /// The design name.
    pub fn name(&self) -> &str {
        self.path.name().unwrap_or("Untitled")
    }
}

/// A configured hub with its open store.
#[derive(Clone)]
pub struct OpenHub {
    /// The configuration.
    pub hub: Hub,
    /// The store, or why it could not be opened (the tab still shows, with
    /// the problem).
    pub store: Result<Arc<dyn Store>, String>,
}

/// The hubs of the session and the open document's place in them.
#[derive(Clone, Default)]
pub struct Library {
    hubs: Vec<OpenHub>,
    /// Where the open document lives, when it was opened from or saved to a
    /// hub.
    pub design: Option<DesignRef>,
    /// Google Drive sign-in state.
    #[cfg(feature = "gdrive")]
    pub drive: Arc<std::sync::Mutex<drive::DriveState>>,
}

impl fmt::Debug for Library {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Library")
            .field(
                "hubs",
                &self.hubs.iter().map(|h| &h.hub.name).collect::<Vec<_>>(),
            )
            .field("design", &self.design)
            .finish()
    }
}

impl Library {
    /// The configured hubs in tab order.
    pub fn hubs(&self) -> &[OpenHub] {
        &self.hubs
    }

    /// Adds (or re-opens) a hub; a folder hub's root must exist and gets the
    /// hub marker. Fails when another hub has the name.
    pub fn add_hub(&mut self, hub: Hub) -> ApiResult<&OpenHub> {
        let name = hub.name.trim();
        if name.is_empty() {
            return Err(ApiError::InvalidParam("a hub needs a name".into()));
        }
        if let Some(i) = self.hubs.iter().position(|h| h.hub.name == name) {
            if self.hubs[i].hub.kind == hub.kind {
                self.hubs[i].store = self.open(&hub);
                return Ok(&self.hubs[i]);
            }
            return Err(ApiError::InvalidParam(format!(
                "a hub named '{name}' already exists"
            )));
        }
        let hub = Hub {
            name: name.to_string(),
            kind: hub.kind,
        };
        let store = self.open(&hub);
        self.hubs.push(OpenHub { hub, store });
        Ok(self.hubs.last().expect("just pushed"))
    }

    /// Re-opens a hub's store (after a sign-in).
    pub fn reopen(&mut self, name: &str) -> ApiResult<&OpenHub> {
        let i = self
            .hubs
            .iter()
            .position(|h| h.hub.name == name)
            .ok_or_else(|| ApiError::InvalidParam(format!("no hub named '{name}'")))?;
        let hub = self.hubs[i].hub.clone();
        self.hubs[i].store = self.open(&hub);
        Ok(&self.hubs[i])
    }

    fn open(&self, hub: &Hub) -> Result<Arc<dyn Store>, String> {
        match &hub.kind {
            HubKind::Folder { root } => FolderStore::open(&hub.name, Path::new(root))
                .map(|s| Arc::new(s) as Arc<dyn Store>)
                .map_err(|e| e.to_string()),
            #[cfg(feature = "gdrive")]
            HubKind::GoogleDrive {
                root_name, root_id, ..
            } => {
                let state = self.drive.lock().unwrap_or_else(|e| e.into_inner());
                let tokens = state.tokens.get(&hub.name).ok_or_else(|| {
                    "not signed in to Google Drive (library.drive_login)".to_string()
                })?;
                let api = cad_library::gdrive::HttpTransport::new(Arc::clone(tokens) as _);
                Ok(Arc::new(cad_library::gdrive::DriveStore::new(
                    &hub.name,
                    Box::new(api),
                    root_id.clone(),
                    root_name,
                )) as Arc<dyn Store>)
            }
            #[cfg(not(feature = "gdrive"))]
            HubKind::GoogleDrive { .. } => {
                Err("this build has no Google Drive support (feature gdrive)".into())
            }
        }
    }

    /// Removes a hub from the session (its files stay). The open document
    /// forgets its design when it lived there.
    pub fn remove_hub(&mut self, name: &str) -> ApiResult<Hub> {
        let i = self
            .hubs
            .iter()
            .position(|h| h.hub.name == name)
            .ok_or_else(|| ApiError::InvalidParam(format!("no hub named '{name}'")))?;
        if self.design.as_ref().is_some_and(|d| d.hub == name) {
            self.design = None;
        }
        Ok(self.hubs.remove(i).hub)
    }

    /// The store of a hub: the named one, else the open document's, else
    /// the first (and only) one.
    pub fn store(&self, name: Option<&str>) -> ApiResult<Arc<dyn Store>> {
        let hub = match name {
            Some(n) => self
                .hubs
                .iter()
                .find(|h| h.hub.name == n)
                .ok_or_else(|| ApiError::InvalidParam(format!("no hub named '{n}'")))?,
            None => {
                if let Some(d) = &self.design
                    && let Some(h) = self.hubs.iter().find(|h| h.hub.name == d.hub)
                {
                    h
                } else {
                    match self.hubs.as_slice() {
                        [] => {
                            return Err(ApiError::State(
                                "no library hub is configured; add one with library.add_hub".into(),
                            ));
                        }
                        [one] => one,
                        _ => {
                            return Err(ApiError::InvalidParam(
                                "several hubs are configured; pass 'hub'".into(),
                            ));
                        }
                    }
                }
            }
        };
        match &hub.store {
            Ok(s) => Ok(Arc::clone(s)),
            Err(e) => Err(ApiError::State(format!(
                "hub '{}' cannot be used: {e}",
                hub.hub.name
            ))),
        }
    }

    /// The name the hub a `store(name)` call resolves to.
    pub fn resolve_name(&self, name: Option<&str>) -> Option<String> {
        match name {
            Some(n) => Some(n.to_string()),
            None => self
                .design
                .as_ref()
                .map(|d| d.hub.clone())
                .or_else(|| (self.hubs.len() == 1).then(|| self.hubs[0].hub.name.clone())),
        }
    }
}
