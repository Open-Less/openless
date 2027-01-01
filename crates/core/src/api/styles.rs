//! Style selection, assignments and pack lifecycle.

use super::*;
use crate::style_pack_store::{StyleIcon, StyleIconUndo};

impl OpenLessBackend {
    /// A host may provide a recognition-only fallback until the first successful refresh.
    pub fn seed_app_style_catalog(&self, bytes: &[u8]) -> Result<(), BackendError> {
        self.app_styles.catalog.seed(bytes)
    }

    pub async fn refresh_app_style_catalog(&self) -> Result<AppStyleRouting, BackendError> {
        self.app_styles.catalog.refresh().await?;
        self.app_styles.snapshot()
    }

    pub fn app_style_routing(&self) -> Result<AppStyleRouting, BackendError> {
        self.app_styles.snapshot()
    }

    pub fn set_app_style_assignment(
        &self,
        assignment: AppStyleAssignment,
    ) -> Result<AppStyleRouting, BackendError> {
        if let Some(id) = assignment.style_pack_id() {
            if !self.style_packs.get(id)?.enabled {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "style pack is disabled",
                ));
            }
        }
        self.app_styles.set(assignment)?;
        self.app_styles.snapshot()
    }

    pub fn clear_input_app_history(&self) -> Result<AppStyleRouting, BackendError> {
        self.app_styles.clear_seen()?;
        self.app_styles.snapshot()
    }

    pub fn list_style_packs(&self, active_id: &str) -> Result<Vec<StylePack>, BackendError> {
        self.style_packs.list_with_active(active_id)
    }

    /// Return settings-page prompt diagnostics assembled by Core. The DTO is
    /// owned and safe for any host to render; hosts must not duplicate prompt
    /// composition or hotword filtering.
    pub fn preview_style_pack_runtime(
        &self,
        style_pack: &StylePack,
    ) -> crate::style_packs::StylePackRuntimeDiagnostics {
        let preferences = self.get_preferences();
        let hotwords = self.enabled_vocabulary_phrases();
        crate::style_packs::build_style_pack_runtime_diagnostics(style_pack, &preferences, hotwords)
    }

    /// Select the previous enabled style pack in the stable store order.
    ///
    /// Returns `None` when cycling is not meaningful (zero or one enabled pack).
    /// Window feedback and tray refresh remain host responsibilities.
    pub fn activate_previous_style_pack(&self) -> Result<Option<StylePack>, BackendError> {
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut preferences = self.preferences.get();
        let packs = self
            .style_packs
            .list_with_active(&preferences.active_style_pack_id)?;
        let enabled = packs
            .into_iter()
            .filter(|pack| pack.enabled)
            .collect::<Vec<_>>();
        if enabled.len() <= 1 {
            return Ok(None);
        }
        let current_index = enabled
            .iter()
            .position(|pack| pack.id == preferences.active_style_pack_id)
            .unwrap_or(0);
        let next_index = if current_index == 0 {
            enabled.len() - 1
        } else {
            current_index - 1
        };
        let mut selected = enabled[next_index].clone();
        preferences.active_style_pack_id = selected.id.clone();
        sync_style_pack_preferences(&mut preferences, &enabled);
        self.preferences.set(preferences)?;
        self.publish_preferences_changed();
        selected.active = true;
        Ok(Some(selected))
    }

    pub fn get_style_pack(&self, id: &str) -> Result<StylePack, BackendError> {
        self.style_packs.get(id)
    }

    pub fn get_active_style_pack(&self, active_id: &str) -> Result<StylePack, BackendError> {
        self.style_packs.get_or_default_active(active_id)
    }

    pub fn activate_style_pack(&self, id: &str) -> Result<StylePack, BackendError> {
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut pack = self.style_packs.get(id)?;
        if !pack.enabled {
            pack = self.style_packs.set_enabled(id, true)?;
        }
        let mut preferences = self.preferences.get();
        preferences.active_style_pack_id = id.to_string();
        sync_style_pack_preferences(&mut preferences, &self.style_packs.list()?);
        self.preferences.set(preferences)?;
        self.publish_preferences_changed();
        self.publish_style_packs_changed();
        pack.active = true;
        Ok(pack)
    }

    /// Whether using `pack` requires a language model channel that is not
    /// currently configured. Untouched built-in Raw, Multimodal mode, and
    /// configured channels all return `false`.
    pub async fn style_pack_missing_llm(&self, pack: &StylePack) -> bool {
        let preferences = self.get_preferences();
        let pipeline_mode = crate::shared_types::effective_pipeline_mode(
            preferences.multimodal_pipeline_enabled,
            preferences.pipeline_mode,
        );
        if pipeline_mode == crate::shared_types::PipelineMode::Multimodal {
            return false;
        }
        crate::style_packs::requires_llm(
            pack.base_mode,
            &crate::style_packs::style_pack_prompt(
                pack,
                crate::style_packs::StylePromptKind::DictationAsr,
            ),
            None,
        ) && !crate::provider_resolution::active_llm_ready(
            &self.deps.credential_store,
            &preferences,
        )
        .await
    }

    pub fn create_style_pack(&self, pack: StylePack) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.create(pack)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn update_style_pack(&self, pack: StylePack) -> Result<StylePack, BackendError> {
        self.finish_style_pack_update(self.style_packs.update(pack)?)
    }

    /// Commits an imported pack only while its original revision is current.
    pub fn update_style_pack_if_current(&self, pack: StylePack) -> Result<StylePack, BackendError> {
        self.finish_style_pack_update(self.style_packs.update_if_current(pack)?)
    }

    fn finish_style_pack_update(&self, pack: StylePack) -> Result<StylePack, BackendError> {
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn set_style_pack_icon(
        &self,
        id: &str,
        png: Option<&[u8]>,
    ) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.update_icon(id, png)?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    /// Only reset offers undo. New custom icons must still be PNGs.
    pub fn change_style_pack_icon(
        &self,
        id: &str,
        png: Option<&[u8]>,
    ) -> Result<Option<StyleIconUndo>, BackendError> {
        if let Some(bytes) = png {
            self.set_style_pack_icon(id, Some(bytes))?;
            return Ok(None);
        }
        let undo = self.style_packs.reset_icon(id)?;
        self.publish_style_packs_changed();
        Ok(undo)
    }

    pub fn undo_style_pack_icon(&self, undo: &StyleIconUndo) -> Result<(), BackendError> {
        self.style_packs.undo_icon(undo)?;
        self.publish_style_packs_changed();
        Ok(())
    }

    pub fn read_style_pack_icon_bytes(&self, id: &str) -> Result<Option<StyleIcon>, BackendError> {
        self.style_packs
            .icon_bytes_for_pack(&self.get_style_pack(id)?)
    }

    pub fn read_style_pack_icon(&self, id: &str) -> Result<Option<String>, BackendError> {
        self.style_packs.icon_data_url(id)
    }

    pub fn set_style_pack_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.set_enabled(id, enabled)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn set_style_pack_origin(
        &self,
        id: &str,
        origin_pack_id: Option<String>,
        origin_author_login: Option<String>,
    ) -> Result<StylePack, BackendError> {
        let pack = self
            .style_packs
            .set_origin(id, origin_pack_id, origin_author_login)?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn reset_builtin_style_pack(&self, id: &str) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.reset_builtin(id)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn remove_style_pack(
        &self,
        id: &str,
    ) -> Result<crate::StylePackRemovalOutcome, BackendError> {
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let effects = self.style_packs.remove_with_preferences(
            id,
            &self.preferences,
            |preferences, packs| {
                let previous = preferences.clone();
                preferences
                    .style_pack_hotkeys
                    .retain(|entry| entry.pack_id != id);
                if preferences.active_style_pack_id == id {
                    preferences.active_style_pack_id =
                        crate::style_packs::default_active_style_pack_id();
                }
                sync_style_pack_preferences(preferences, packs);
                crate::SettingsEffectPlan::between(&previous, preferences, self.platform_profile())
            },
        )?;
        self.publish_preferences_changed();
        self.publish_style_packs_changed();
        Ok(crate::StylePackRemovalOutcome { effects })
    }

    /// A runtime failure is a warning because removal has already committed.
    pub fn remove_style_pack_with_runtime<R: crate::SettingsRuntime + ?Sized>(
        &self,
        id: &str,
        runtime: &R,
    ) -> Result<Option<BackendError>, BackendError> {
        let plan = self.remove_style_pack(id)?.effects;
        Ok(if plan.hotkeys.is_some() {
            runtime
                .commit(&plan, &mut Default::default())
                .err()
                .map(crate::SettingsEffectFailure::into_error)
        } else {
            None
        })
    }

    pub fn import_style_pack_bytes(&self, bytes: &[u8]) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.import_from_zip_bytes(bytes)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn import_style_pack_path(
        &self,
        path: &std::path::Path,
    ) -> Result<StylePack, BackendError> {
        let pack = self.style_packs.import_from_zip(path)?;
        self.sync_preferences_after_style_pack_change()?;
        self.publish_style_packs_changed();
        Ok(pack)
    }

    pub fn export_style_pack_bytes(&self, id: &str) -> Result<Vec<u8>, BackendError> {
        self.style_packs.export_zip_bytes(id)
    }

    pub fn export_style_pack_path(
        &self,
        id: &str,
        path: &std::path::Path,
    ) -> Result<(), BackendError> {
        self.style_packs.export_to_zip(id, path)
    }

    fn sync_preferences_after_style_pack_change(&self) -> Result<(), BackendError> {
        let _write_guard = self
            .settings_write_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut preferences = self.preferences.get();
        if sync_style_pack_preferences(&mut preferences, &self.style_packs.list()?) {
            self.preferences.set(preferences)?;
            self.publish_preferences_changed();
        }
        Ok(())
    }

    pub(in crate::api) fn publish_style_packs_changed(&self) {
        let revision = self.style_pack_revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.events.publish(
            None,
            BackendEventKind::StylePacksChanged(StylePackChange { revision }),
        );
    }
}
