//! History capture and replacement snapshots, shared by desktop and API commands.

use super::*;

/// Whether new solid operations are recorded as parametric features.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelingMode {
    /// Features continuously drive the model.
    #[default]
    Parametric,
    /// Earlier history was discarded; edits update a replacement snapshot.
    Direct {
        /// Feature holding the current solid state.
        base: FeatureId,
    },
    /// Earlier history is preserved; edits update one interruption in it.
    Suspended {
        /// Feature holding the current solid state.
        base: FeatureId,
        /// Number of preserved history entries before the interruption.
        history_len: usize,
        /// Freeze bar to restore when parametric capture resumes.
        #[serde(default)]
        previous_frozen: Option<usize>,
    },
}

impl ModelingMode {
    /// Is design history currently captured?
    pub fn is_parametric(self) -> bool {
        matches!(self, Self::Parametric)
    }

    /// Stable API name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Parametric => "parametric",
            Self::Direct { .. } => "direct",
            Self::Suspended { .. } => "suspended",
        }
    }

    /// The replacement feature, when capture is disabled.
    pub fn base(self) -> Option<FeatureId> {
        match self {
            Self::Parametric => None,
            Self::Direct { base } | Self::Suspended { base, .. } => Some(base),
        }
    }

    fn history_len(self) -> usize {
        match self {
            Self::Suspended { history_len, .. } => history_len,
            _ => 0,
        }
    }
}

impl Document {
    /// Current capture mode, persisted in native documents and undo snapshots.
    pub fn modeling_mode(&self) -> ModelingMode {
        self.def.modeling_mode
    }

    /// Changes capture mode as one undo step. Resuming preserves the current
    /// replacement snapshot, then captures future operations normally.
    pub fn set_modeling_mode(&mut self, mode: &str) -> DocResult<()> {
        let mode = match mode {
            "suspend" | "suspended" => "suspended",
            "parametric" | "direct" => mode,
            _ => {
                return Err(DocError::Invalid(
                    "mode must be parametric, direct or suspend".into(),
                ));
            }
        };
        if self.modeling_mode().name() == mode {
            return Ok(());
        }
        if self.def.rollback.is_some() {
            return Err(DocError::Invalid(
                "Roll to the end before changing modeling mode".into(),
            ));
        }
        if mode == "suspended" && !self.modeling_mode().is_parametric() {
            return Err(DocError::Invalid(
                "Resume parametric modeling before suspending history".into(),
            ));
        }
        self.regenerate();
        if !self.last_report.failed.is_empty() {
            return Err(DocError::Invalid(
                "Fix failed features before changing modeling mode".into(),
            ));
        }
        let depth = self.undo_depth();
        self.snapshot();
        if mode == "parametric" {
            let previous_frozen = match self.modeling_mode() {
                ModelingMode::Suspended {
                    previous_frozen, ..
                } => previous_frozen,
                _ => None,
            };
            self.capture_direct_edits()?;
            self.def.modeling_mode = ModelingMode::Parametric;
            self.def.frozen = previous_frozen;
        } else {
            let (ids, import) = self.solid_snapshot();
            let history_len = if mode == "suspended" {
                self.def.features.len()
            } else {
                0
            };
            if mode == "direct" {
                self.pin_component_bodies();
                self.def.features.clear();
                self.def.hidden_features.clear();
                self.def.configurations.clear();
                self.def.active_configuration = None;
                for c in &mut self.def.components {
                    c.features.clear();
                }
            }
            let base = self.alloc_feature();
            self.def.features.push(Feature {
                id: base,
                name: if mode == "suspended" {
                    "Direct Edit"
                } else {
                    "Direct Model"
                }
                .into(),
                kind: FeatureKind::Import(import),
                suppressed: false,
            });
            self.def.modeling_mode = if mode == "suspended" {
                ModelingMode::Suspended {
                    base,
                    history_len,
                    previous_frozen: self.def.frozen,
                }
            } else {
                ModelingMode::Direct { base }
            };
            // Names, visibility, materials, component ownership and TopoName
            // references keep their original body ids.
            if mode == "direct" {
                self.def.body_names.retain(|b, _| ids.contains(b));
            }
            self.def.frozen = if mode == "suspended" {
                Some(history_len).filter(|n| *n > 0)
            } else {
                None
            };
        }
        self.dirty = true;
        self.collapse_undo(depth);
        Ok(())
    }

    fn solid_snapshot(&mut self) -> (Vec<BodyId>, ImportFeature) {
        let ids: Vec<_> = self.bodies.keys().copied().collect();
        let bodies = self.bodies.values().map(|b| (**b).clone()).collect();
        let blob = crate::blob::insert(&mut self.def.blobs, Blob::Brep(Arc::new(bodies)));
        (
            ids.clone(),
            ImportFeature {
                source: "Direct Edit".into(),
                bodies: vec![],
                brep: Some(blob),
                meshes: vec![],
                snapshot_ids: Some(ids),
            },
        )
    }

    fn pin_component_bodies(&mut self) {
        let owners = self.bodies_by_component();
        for c in &mut self.def.components {
            if let Some(bodies) = owners.get(&c.id) {
                for body in bodies {
                    if !c.bodies.contains(body) {
                        c.bodies.push(*body);
                    }
                }
            }
        }
    }

    /// Are there solid operations waiting to be folded into the direct state?
    /// Desktop dialogs may keep them until OK so live previews remain editable.
    pub fn has_pending_direct_edits(&self) -> bool {
        let mode = self.modeling_mode();
        let Some(base) = mode.base() else {
            return false;
        };
        self.features()
            .iter()
            .skip(mode.history_len())
            .any(|f| f.id != base && f.affects_bodies())
    }

    /// Folds completed solid edits into one replacement state as an undoable
    /// edit. Working sketches and construction geometry remain available;
    /// the solid operations themselves are no longer replayable history.
    pub fn capture_direct_edits(&mut self) -> DocResult<bool> {
        if !self.has_pending_direct_edits() {
            return Ok(false);
        }
        self.regenerate();
        if !self.last_report.failed.is_empty() {
            return Err(DocError::Invalid(
                "Fix failed direct edits before finishing the block".into(),
            ));
        }
        let mode = self.modeling_mode();
        let base = mode.base().expect("pending direct edits have a base");
        let index = self
            .def
            .index_of(base)
            .ok_or(DocError::UnknownFeature(base))?;
        self.snapshot();
        self.pin_component_bodies();
        let (_, import) = self.solid_snapshot();
        self.def.features[index].kind = FeatureKind::Import(import);
        let mut pos = 0;
        self.def.features.retain(|f| {
            let keep = pos < mode.history_len() || f.id == base || !f.affects_bodies();
            pos += 1;
            keep
        });
        let existing: HashSet<_> = self.def.features.iter().map(|f| f.id).collect();
        for c in &mut self.def.components {
            c.features.retain(|f| existing.contains(f));
        }
        self.def.hidden_features.retain(|f| existing.contains(f));
        self.def.rollback = None;
        self.dirty = true;
        Ok(true)
    }

    pub(super) fn check_history_edit(&self, id: FeatureId) -> DocResult<()> {
        let mode = self.modeling_mode();
        if mode.base() == Some(id) {
            return Err(DocError::Invalid("Edit the solid directly; resume parametric modeling before editing its base feature".into()));
        }
        if matches!(mode, ModelingMode::Suspended { .. })
            && self
                .def
                .index_of(id)
                .is_some_and(|i| i < mode.history_len())
        {
            return Err(DocError::Invalid(
                "Earlier history is suspended; resume parametric modeling before editing it".into(),
            ));
        }
        Ok(())
    }
}
