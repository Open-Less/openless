//! Shared style-pack repository and lifecycle rules.

use base64::Engine;
use crate::fs_ops as fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::errors::{BackendError, BackendErrorCode};
use crate::persistence::{atomic_write, guarded_write_for_sync, persistence_error};
use crate::shared_types::UserPreferences;
use crate::store::{DocHandle, Scope};
use crate::style_pack_archive::{
    cleanup_style_pack_asset_dir, persist_style_pack_icon, read_style_pack_archive,
    read_style_pack_archive_bytes, validate_icon_content, ParsedStylePackArchive,
    StylePackArchiveManifest, MAX_ICON_BYTES,
};
use crate::style_packs::{
    builtin_style_pack_id, builtin_style_packs, default_active_style_pack_id, CustomStylePrompts,
    StylePack, StylePackExample, StylePackKind,
};
use crate::types::PolishMode;

/// Validated bytes and media type for hosts that decode their own images.
pub struct StyleIcon {
    mime: &'static str,
    extension: String,
    bytes: Vec<u8>,
}

impl StyleIcon {
    pub fn mime_type(&self) -> &'static str {
        self.mime
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Only a committed reset can issue an undo for the affected pack.
pub struct StyleIconUndo {
    pack_id: String,
    reset_at: Option<String>,
    previous: StyleIcon,
}

enum IconChange<'a> {
    SetPng(Option<&'a [u8]>),
    Reset,
    Undo(&'a StyleIconUndo),
}

pub struct StylePackStore {
    doc: Option<DocHandle>,
    asset_root: Option<PathBuf>,
    state: Mutex<Vec<StylePack>>,
}

#[derive(Default)]
struct UncommittedSyncIcons(Vec<PathBuf>);
impl Drop for UncommittedSyncIcons {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

impl StylePackStore {
    pub fn at_data_dir(data_dir: impl AsRef<Path>) -> Result<Self, BackendError> {
        let data_dir = data_dir.as_ref();
        Self::at_paths_internal(
            Scope::data_dir(data_dir.to_path_buf()),
            data_dir.join("style-packs.json"),
            data_dir.join("style-pack-assets"),
            None,
        )
    }

    pub fn at_data_dir_with_preferences(
        data_dir: impl AsRef<Path>,
        preferences: &UserPreferences,
    ) -> Result<Self, BackendError> {
        let data_dir = data_dir.as_ref();
        Self::at_paths_internal(
            Scope::data_dir(data_dir.to_path_buf()),
            data_dir.join("style-packs.json"),
            data_dir.join("style-pack-assets"),
            Some(preferences),
        )
    }

    pub fn at_path(path: PathBuf) -> Result<Self, BackendError> {
        let asset_root = path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join("style-pack-assets");
        Self::at_paths(path, asset_root)
    }

    pub fn at_paths(path: PathBuf, asset_root: PathBuf) -> Result<Self, BackendError> {
        let scope = Scope::file(path.clone());
        Self::at_paths_internal(scope, path, asset_root, None)
    }

    fn at_paths_internal(
        scope: Scope,
        path: PathBuf,
        asset_root: PathBuf,
        preferences: Option<&UserPreferences>,
    ) -> Result<Self, BackendError> {
        let doc = DocHandle::open(&scope, "style-packs.json");
        let operation_path = path.clone();
        if doc.is_readonly_json()
            || crate::local_store::gate::recovery_pending_for_path(&path)
        {
            let packs = doc.load_rows(&[], crate::store::style_pack_rows::load_all)?;
            return Ok(Self {
                doc: Some(doc),
                asset_root: Some(asset_root),
                state: Mutex::new(packs),
            });
        }
        crate::local_store::gate::with_registered_mutation(
            &operation_path,
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let mut packs: Vec<StylePack> =
                    doc.load_rows(&[], crate::store::style_pack_rows::load_all)?;
                if crate::local_store::gate::recovery_pending_for_path(&path) {
                    return Ok(Self {
                        doc: Some(doc),
                        asset_root: Some(asset_root),
                        state: Mutex::new(packs),
                    });
                }
                let expected = packs.clone();
                let mut changed = preferences
                    .map(|preferences| {
                        migrate_style_packs_from_preferences(&mut packs, preferences)
                    })
                    .unwrap_or(false);
                changed |= reconcile_stored_packs(&mut packs);
                if changed {
                    crate::store::automatic_mutation(|| {
                        doc.store(|tx| {
                            let current = crate::store::style_pack_rows::load_all(tx)?;
                            if serde_json::to_value(&current).ok()
                                != serde_json::to_value(&expected).ok()
                            {
                                return Err(persistence_error(
                                    "style packs changed during normalization; retry open",
                                ));
                            }
                            crate::store::style_pack_rows::replace_all(tx, &packs)
                        })
                    })?;
                }
                Ok(Self {
                    doc: Some(doc),
                    asset_root: Some(asset_root),
                    state: Mutex::new(packs),
                })
            },
        )
    }

    pub fn in_memory() -> Self {
        let mut packs = builtin_style_packs();
        ensure_at_least_one_enabled(&mut packs);
        Self {
            doc: None,
            asset_root: None,
            state: Mutex::new(packs),
        }
    }

    pub fn list(&self) -> Result<Vec<StylePack>, BackendError> {
        Ok(self.lock()?.clone())
    }

    pub(crate) fn sync_snapshot(
        &self,
        permit: &crate::local_store::gate::ExclusivePermit,
    ) -> Result<Vec<crate::local_documents::StylePackRecord>, BackendError> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| persistence_error("style pack persistence unavailable"))?;
        crate::local_store::gate::require_exclusive(doc.path(), permit)?;
        self.sync_snapshot_readonly()
    }

    pub(crate) fn sync_snapshot_readonly(
        &self,
    ) -> Result<Vec<crate::local_documents::StylePackRecord>, BackendError> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| persistence_error("style pack persistence unavailable"))?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| persistence_error("style pack state poisoned"))?;
        let packs: Vec<StylePack> = doc.load_rows(&[], crate::store::style_pack_rows::load_all)?;
        *state = packs.clone();
        packs
            .iter()
            .map(|pack| {
                let icon = match self.icon_data_url_for_pack(pack)? {
                    Some(data) => {
                        let (mime, base64) = data
                            .strip_prefix("data:")
                            .and_then(|value| value.split_once(";base64,"))
                            .ok_or_else(|| persistence_error("invalid controlled icon response"))?;
                        Some(crate::local_documents::IconAsset {
                            mime: mime.into(),
                            base64: base64.into(),
                        })
                    }
                    None if pack.icon_path.is_some() => {
                        return Err(persistence_error("registered style icon is missing"))
                    }
                    None => None,
                };
                Ok(crate::local_documents::StylePackRecord {
                    pack: crate::local_documents::SecretJson::from_serializable(pack)
                        .map_err(|_| persistence_error("encode style pack snapshot"))?,
                    icon,
                })
            })
            .collect()
    }

    pub(crate) fn sync_replace_all(
        &self,
        records: &[crate::local_documents::StylePackRecord],
        permit: &crate::local_store::gate::ExclusivePermit,
    ) -> Result<(), BackendError> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| persistence_error("style pack persistence unavailable"))?;
        let path = doc.path();
        let asset_root = self
            .asset_root
            .as_deref()
            .ok_or_else(|| persistence_error("style pack assets unavailable"))?;
        crate::local_store::gate::require_exclusive(path, permit)?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| persistence_error("style pack state poisoned"))?;
        let mut prepared = Vec::with_capacity(records.len());
        for record in records {
            let mut pack: StylePack = serde_json::from_value(record.pack.expose().clone())
                .map_err(|_| persistence_error("decode restored style pack"))?;
            pack.icon_path = None;
            pack.active = false;
            if let Some(icon) = &record.icon {
                crate::local_documents::validate_icon(icon)
                    .map_err(|_| persistence_error("validate restored icon"))?;
            }
            prepared.push((pack, record.icon.as_ref()));
        }
        let mut restored = Vec::with_capacity(prepared.len());
        let mut created = UncommittedSyncIcons::default();
        for (mut pack, icon) in prepared {
            if let Some(icon) = icon {
                let expected = format!("data:{};base64,{}", icon.mime, icon.base64);
                if let Some(existing) = state.iter().find(|old| old.id == pack.id) {
                    if self.icon_data_url_for_pack(existing)?.as_deref() == Some(expected.as_str())
                    {
                        pack.icon_path = existing.icon_path.clone();
                    }
                }
                if pack.icon_path.is_none() {
                    let extension = match icon.mime.as_str() {
                        "image/png" => "png",
                        "image/jpeg" => "jpg",
                        "image/webp" => "webp",
                        _ => return Err(persistence_error("unsupported restored icon")),
                    };
                    let destination = asset_root.join(format!(
                        "sync-{}.{}",
                        uuid::Uuid::new_v4().simple(),
                        extension
                    ));
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(&icon.base64)
                        .map_err(|_| persistence_error("decode restored icon"))?;
                    created.0.push(destination.clone());
                    crate::persistence::atomic_write_for_sync(&destination, &bytes, permit)?;
                    pack.icon_path = Some(destination.to_string_lossy().into_owned());
                }
            }
            restored.push(pack);
        }
        if let Err(error) = guarded_write_for_sync(path, permit, || {
            doc.store(|tx| crate::store::style_pack_rows::replace_all(tx, &restored))
        }) {
            if error.code == BackendErrorCode::OutcomeUnknown {
                created.0.clear();
            }
            return Err(error);
        }
        created.0.clear();
        *state = restored;
        Ok(())
    }

    pub fn list_with_active(&self, active_id: &str) -> Result<Vec<StylePack>, BackendError> {
        let mut packs = self.list()?;
        for pack in &mut packs {
            pack.active = pack.id == active_id;
        }
        Ok(packs)
    }

    pub fn get(&self, id: &str) -> Result<StylePack, BackendError> {
        self.lock()?
            .iter()
            .find(|pack| pack.id == id)
            .cloned()
            .ok_or_else(|| not_found(id))
    }

    pub fn get_or_default_active(&self, active_id: &str) -> Result<StylePack, BackendError> {
        self.get_for_dictation([], active_id)
    }

    /// Resolve a recorded style pack for history retranscription, falling back to
    /// the current active/default style when the imported pack was deleted.
    pub(crate) fn get_or_fallback_active(
        &self,
        id: &str,
        active_id: &str,
    ) -> Result<StylePack, BackendError> {
        if let Some(pack) = self.lock()?.iter().find(|pack| pack.id == id).cloned() {
            return Ok(pack);
        }
        log::warn!(
            "retranscription: recorded style pack {id:?} was deleted; falling back to active style"
        );
        self.get_or_default_active(active_id)
    }

    pub(crate) fn capture_dictation_styles<'a>(
        &self,
        assigned_ids: impl IntoIterator<Item = &'a str>,
        active_id: &'a str,
        polish_id: &'a str,
    ) -> Result<(StylePack, StylePack, Vec<StylePack>), BackendError> {
        let packs = self.lock()?;
        let resolve = |ids: Vec<&str>| {
            ids.into_iter()
                .find_map(|id| packs.iter().find(|pack| pack.id == id && pack.enabled))
                .or_else(|| {
                    packs
                        .iter()
                        .find(|pack| pack.id == default_active_style_pack_id() && pack.enabled)
                })
                .or_else(|| packs.iter().find(|pack| pack.enabled))
                .cloned()
                .ok_or_else(|| {
                    BackendError::new(BackendErrorCode::InvalidState, "no enabled style pack")
                })
        };
        let automatic = resolve(assigned_ids.into_iter().chain([active_id]).collect())?;
        let polish = resolve(vec![polish_id])?;
        Ok((
            automatic,
            polish,
            packs.iter().filter(|pack| pack.enabled).cloned().collect(),
        ))
    }

    pub(crate) fn get_for_dictation<'a>(
        &self,
        assigned_ids: impl IntoIterator<Item = &'a str>,
        active_id: &'a str,
    ) -> Result<StylePack, BackendError> {
        let packs = self.lock()?;
        assigned_ids
            .into_iter()
            .chain([active_id])
            .find_map(|id| packs.iter().find(|pack| pack.id == id && pack.enabled))
            .or_else(|| {
                packs
                    .iter()
                    .find(|pack| pack.id == default_active_style_pack_id() && pack.enabled)
            })
            .or_else(|| packs.iter().find(|pack| pack.enabled))
            .cloned()
            .ok_or_else(|| {
                BackendError::new(BackendErrorCode::InvalidState, "no enabled style pack")
            })
    }

    pub fn create(&self, mut pack: StylePack) -> Result<StylePack, BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let mut live = self.lock_for_mutation()?;
                let mut packs = live.clone();
                let requested = if pack.id.trim().is_empty() {
                    format!("imported-{}", uuid::Uuid::new_v4().simple())
                } else {
                    pack.id.clone()
                };
                pack.id = unique_imported_id(&packs, &requested);
                pack.name = required_text(&pack.name, "style pack name")?;
                pack.kind = StylePackKind::Imported;
                pack.active = false;
                pack.enabled = true;
                let now = crate::timestamps::now_utc_text();
                pack.created_at = Some(now.clone());
                pack.updated_at = Some(now);
                pack.version = normalized_version(&pack.version);
                pack.examples = normalized_examples(pack.examples);
                pack.tags = normalized_tags(&pack.tags);
                packs.push(pack.clone());
                self.persist_locked(&live, &packs)?;
                *live = packs;
                Ok(pack)
            },
        )
    }

    pub fn update(&self, incoming: StylePack) -> Result<StylePack, BackendError> {
        self.update_inner(incoming, false)
    }

    pub(crate) fn update_if_current(&self, incoming: StylePack) -> Result<StylePack, BackendError> {
        self.update_inner(incoming, true)
    }

    fn update_inner(
        &self,
        incoming: StylePack,
        check_revision: bool,
    ) -> Result<StylePack, BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let mut live = self.lock_for_mutation()?;
                let mut packs = live.clone();
                let slot = packs
                    .iter_mut()
                    .find(|pack| pack.id == incoming.id)
                    .ok_or_else(|| not_found(&incoming.id))?;
                // Compare under the mutation gate so a sync cannot replace the
                // record between the editor's revision check and the write.
                if check_revision
                    && (slot.updated_at != incoming.updated_at
                        || slot.created_at != incoming.created_at
                        || slot.kind != StylePackKind::Imported)
                {
                    return Err(BackendError::new(
                        BackendErrorCode::InvalidState,
                        crate::style_packs::editing::STYLE_PACK_CHANGED,
                    ));
                }
                slot.name = required_text(&incoming.name, "style pack name")?;
                slot.description = incoming.description.trim().to_string();
                slot.author = normalized_optional(incoming.author);
                slot.version = normalized_version(&incoming.version);
                slot.base_mode = incoming.base_mode;
                slot.enabled = incoming.enabled;
                slot.selection_prompt = incoming.selection_prompt;
                slot.voice_edit_prompt = incoming.voice_edit_prompt;
                slot.prompt = incoming.prompt;
                slot.examples = normalized_examples(incoming.examples);
                slot.tags = normalized_tags(&incoming.tags);
                slot.recommended_model = normalized_optional(incoming.recommended_model);
                slot.compatible_app_version = normalized_optional(incoming.compatible_app_version);
                slot.updated_at = Some(crate::timestamps::now_utc_text());
                let updated = slot.clone();
                self.persist_locked(&live, &packs)?;
                *live = packs;
                Ok(updated)
            },
        )
    }

    /// Saves or clears a style pack's PNG icon (max 64 KiB).
    pub fn update_icon(&self, id: &str, png: Option<&[u8]>) -> Result<StylePack, BackendError> {
        self.apply_icon(id, IconChange::SetPng(png))
            .map(|(pack, _)| pack)
    }

    pub(crate) fn reset_icon(&self, id: &str) -> Result<Option<StyleIconUndo>, BackendError> {
        self.apply_icon(id, IconChange::Reset).map(|(_, undo)| undo)
    }

    pub(crate) fn undo_icon(&self, undo: &StyleIconUndo) -> Result<(), BackendError> {
        self.apply_icon(&undo.pack_id, IconChange::Undo(undo))
            .map(|_| ())
    }

    fn apply_icon(
        &self,
        id: &str,
        change: IconChange<'_>,
    ) -> Result<(StylePack, Option<StyleIconUndo>), BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                if id.is_empty()
                    || id == "."
                    || id == ".."
                    || !id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                {
                    return Err(invalid_icon("invalid style pack id"));
                }
                let mut packs = self.lock_for_mutation()?;
                let index = packs
                    .iter()
                    .position(|pack| pack.id == id)
                    .ok_or_else(|| not_found(id))?;
                let current = &packs[index];
                let old_path = current.icon_path.clone();
                // Capture under the same mutation gate as the reset. A missing
                // or unreadable old asset must not prevent clearing its path.
                let mut previous = None;
                let replacement = match change {
                    IconChange::SetPng(png) => png.map(|bytes| ("png", bytes)),
                    IconChange::Reset => {
                        previous = self.icon_bytes_for_pack(current).ok().flatten();
                        None
                    }
                    IconChange::Undo(undo) => {
                        if old_path.is_some() || current.updated_at != undo.reset_at {
                            return Err(BackendError::new(
                                BackendErrorCode::InvalidState,
                                crate::style_packs::editing::STYLE_PACK_CHANGED,
                            ));
                        }
                        Some((
                            undo.previous.extension.as_str(),
                            undo.previous.bytes.as_slice(),
                        ))
                    }
                };
                let new_path = if let Some((extension, bytes)) = replacement {
                    if bytes.len() > MAX_ICON_BYTES {
                        return Err(invalid_icon("style pack icon exceeds 64 KiB"));
                    }
                    validate_icon_content(extension, bytes).map_err(archive_error)?;
                    let root = self
                        .asset_root
                        .as_ref()
                        .filter(|root| !root.as_os_str().is_empty())
                        .ok_or_else(|| invalid_icon("style pack asset root unavailable"))?;
                    fs::create_dir_all(root)
                        .map_err(|_| persistence_error("create style pack asset root"))?;
                    let root = crate::fs_ops::canonicalize(root)
                        .map_err(|_| persistence_error("resolve style pack asset root"))?;
                    let directory = root.join(id);
                    fs::create_dir_all(&directory)
                        .map_err(|_| persistence_error("create style pack icon directory"))?;
                    let directory = crate::fs_ops::canonicalize(&directory)
                        .map_err(|_| persistence_error("resolve style pack icon directory"))?;
                    if !directory.starts_with(&root) {
                        return Err(invalid_icon(
                            "style pack icon directory is outside its asset root",
                        ));
                    }
                    let target = directory.join(format!(
                        "icon-{}.{extension}",
                        uuid::Uuid::new_v4().simple()
                    ));
                    atomic_write(&target, bytes)?;
                    Some(target)
                } else {
                    None
                };
                let mut next = packs.clone();
                next[index].icon_path = new_path
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned());
                next[index].updated_at = Some(crate::timestamps::now_utc_text());
                if let Err(error) = self.persist_locked(&packs, &next) {
                    if error.code != BackendErrorCode::OutcomeUnknown {
                        if let Some(path) = new_path {
                            let _ = fs::remove_file(path);
                        }
                    }
                    return Err(error);
                }
                let saved = next[index].clone();
                *packs = next;
                if let (Some(root), Some(old)) = (&self.asset_root, old_path) {
                    let old = Path::new(&old);
                    if let (Ok(owned), Some(parent)) =
                        (crate::fs_ops::canonicalize(root.join(id)), old.parent())
                    {
                        if crate::fs_ops::canonicalize(parent).ok().as_ref() == Some(&owned) {
                            let _ = fs::remove_file(old);
                        }
                    }
                }
                let undo = previous.map(|previous| StyleIconUndo {
                    pack_id: saved.id.clone(),
                    reset_at: saved.updated_at.clone(),
                    previous,
                });
                Ok((saved, undo))
            },
        )
    }

    /// Reads a pack icon (max 64 KiB) as a data URL, or `None` if missing.
    pub fn icon_data_url(&self, id: &str) -> Result<Option<String>, BackendError> {
        let pack = self.get(id)?;
        self.icon_data_url_for_pack(&pack)
    }

    pub(crate) fn icon_data_url_for_pack(
        &self,
        pack: &StylePack,
    ) -> Result<Option<String>, BackendError> {
        Ok(self
            .icon_bytes_for_pack(pack)?
            .map(|StyleIcon { mime, bytes, .. }| {
                format!(
                    "data:{mime};base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(bytes)
                )
            }))
    }

    pub(crate) fn icon_bytes_for_pack(
        &self,
        pack: &StylePack,
    ) -> Result<Option<StyleIcon>, BackendError> {
        let Some(path) = &pack.icon_path else {
            return Ok(None);
        };
        let root = self
            .asset_root
            .as_ref()
            .ok_or_else(|| invalid_icon("style pack asset root unavailable"))?;
        let root = crate::fs_ops::canonicalize(root)
            .map_err(|_| persistence_error("resolve style pack asset root"))?;
        let source = match crate::fs_ops::canonicalize(Path::new(&path)) {
            Ok(path) => path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(persistence_error("resolve style pack icon")),
        };
        if !source.starts_with(&root) || !crate::fs_ops::is_file(&source) {
            return Err(invalid_icon("style pack icon is outside its asset root"));
        }
        let extension = source
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mime = match extension.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            _ => return Err(invalid_icon("unsupported style pack icon type")),
        };
        let mut bytes = Vec::new();
        fs::open_file(&source)
            .map_err(|_| persistence_error("open style pack icon"))?
            .take((MAX_ICON_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| persistence_error("read style pack icon"))?;
        if bytes.len() > MAX_ICON_BYTES {
            return Err(invalid_icon("style pack icon exceeds 64 KiB"));
        }
        validate_icon_content(&extension, &bytes).map_err(archive_error)?;
        Ok(Some(StyleIcon {
            mime,
            extension,
            bytes,
        }))
    }

    pub fn set_origin(
        &self,
        id: &str,
        origin_pack_id: Option<String>,
        origin_author_login: Option<String>,
    ) -> Result<StylePack, BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let mut live = self.lock_for_mutation()?;
                let mut packs = live.clone();
                let slot = packs
                    .iter_mut()
                    .find(|pack| pack.id == id)
                    .ok_or_else(|| not_found(id))?;
                slot.origin_pack_id = normalized_optional(origin_pack_id);
                slot.origin_author_login = normalized_optional(origin_author_login);
                slot.updated_at = Some(crate::timestamps::now_utc_text());
                let updated = slot.clone();
                self.persist_locked(&live, &packs)?;
                *live = packs;
                Ok(updated)
            },
        )
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<StylePack, BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let mut live = self.lock_for_mutation()?;
                let mut packs = live.clone();
                let index = packs
                    .iter()
                    .position(|pack| pack.id == id)
                    .ok_or_else(|| not_found(id))?;
                packs[index].enabled = enabled;
                packs[index].updated_at = Some(crate::timestamps::now_utc_text());
                ensure_at_least_one_enabled(&mut packs);
                let updated = packs[index].clone();
                self.persist_locked(&live, &packs)?;
                *live = packs;
                Ok(updated)
            },
        )
    }

    pub fn reset_builtin(&self, id: &str) -> Result<StylePack, BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let mut live = self.lock_for_mutation()?;
                let mut packs = live.clone();
                let index = packs
                    .iter()
                    .position(|pack| pack.id == id)
                    .ok_or_else(|| not_found(id))?;
                let existing = &packs[index];
                let mut reset = builtin_style_packs()
                    .into_iter()
                    .find(|pack| {
                        pack.id == id
                            || (existing.kind == StylePackKind::Builtin
                                && crate::style_packs::same_style_origin(existing, pack))
                    })
                    .ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidArgument,
                            "style pack is not builtin",
                        )
                    })?;
                reset.id = existing.id.clone();
                reset.active = existing.active;
                reset.enabled = existing.enabled;
                reset.created_at = existing.created_at.clone();
                reset.updated_at = Some(crate::timestamps::now_utc_text());
                packs[index] = reset.clone();
                self.persist_locked(&live, &packs)?;
                *live = packs;
                Ok(reset)
            },
        )
    }

    pub fn remove_imported(&self, id: &str) -> Result<(), BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || self.remove_with(id, |expected, packs| self.persist_locked(expected, packs)),
        )
    }

    pub(crate) fn remove_with_preferences<R>(
        &self,
        id: &str,
        preferences: &crate::PreferencesStore,
        update: impl FnOnce(&mut UserPreferences, &[StylePack]) -> R,
    ) -> Result<R, BackendError> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| persistence_error("style pack store is memory only"))?;
        self.remove_with(id, |expected, packs| {
            preferences
                .try_update_with_rows(Some(doc), |tx, next| {
                    Self::replace_if_current(tx, expected, packs)?;
                    Ok(update(next, packs))
                })
                .map(|(result, _)| result)
        })
    }

    fn remove_with<R>(
        &self,
        id: &str,
        commit: impl FnOnce(&[StylePack], &[StylePack]) -> Result<R, BackendError>,
    ) -> Result<R, BackendError> {
        let mut live = self.lock_for_mutation()?;
        let index = live
            .iter()
            .position(|pack| pack.id == id)
            .ok_or_else(|| not_found(id))?;
        if live[index].kind == StylePackKind::Builtin {
            return Err(BackendError::new(
                BackendErrorCode::InvalidArgument,
                "builtin style pack cannot be deleted",
            ));
        }
        let mut packs = live.clone();
        packs.remove(index);
        ensure_at_least_one_enabled(&mut packs);
        let result = commit(&live, &packs)?;
        *live = packs;
        if let Some(asset_root) = &self.asset_root {
            cleanup_style_pack_asset_dir(asset_root, id);
        }
        Ok(result)
    }

    pub fn import_from_zip(&self, path: &Path) -> Result<StylePack, BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let parsed = read_style_pack_archive(path).map_err(archive_error)?;
                self.import_parsed_archive(parsed)
            },
        )
    }

    pub fn import_from_zip_bytes(&self, bytes: &[u8]) -> Result<StylePack, BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let parsed = read_style_pack_archive_bytes(bytes).map_err(archive_error)?;
                self.import_parsed_archive(parsed)
            },
        )
    }

    /// Imports a validated Marketplace ZIP archive together with its upstream origin metadata.
    pub fn import_from_zip_bytes_with_origin(
        &self,
        bytes: &[u8],
        origin_pack_id: String,
        origin_author_login: Option<String>,
    ) -> Result<StylePack, BackendError> {
        crate::local_store::gate::with_optional_mutation(
            self.doc.as_ref().map(|doc| doc.path()),
            crate::local_store::gate::ChangeOrigin::User,
            || {
                let mut parsed = read_style_pack_archive_bytes(bytes).map_err(archive_error)?;
                parsed.manifest.origin_pack_id = Some(origin_pack_id);
                parsed.manifest.origin_author_login = origin_author_login;
                self.import_parsed_archive(parsed)
            },
        )
    }

    fn import_parsed_archive(
        &self,
        parsed: ParsedStylePackArchive,
    ) -> Result<StylePack, BackendError> {
        let manifest = parsed.manifest;
        let mut packs = self.lock_for_mutation()?;
        let pack_id = unique_imported_id(&packs, &manifest.id);
        let icon_path = match (parsed.icon, self.asset_root.as_deref()) {
            (Some(icon), Some(asset_root)) => {
                Some(persist_style_pack_icon(asset_root, &pack_id, icon).map_err(archive_error)?)
            }
            (Some(_), None) => {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "style pack asset storage is unavailable",
                ));
            }
            (None, _) => None,
        };
        let now = crate::timestamps::now_utc_text();
        let pack = StylePack {
            id: pack_id,
            name: required_text(&manifest.name, "style pack name")?,
            description: manifest.description.trim().to_string(),
            author: normalized_optional(manifest.author),
            version: normalized_version(&manifest.version),
            kind: StylePackKind::Imported,
            base_mode: manifest.base_mode,
            selection_prompt: manifest.selection_prompt.unwrap_or_default(),
            voice_edit_prompt: manifest.voice_edit_prompt.unwrap_or_default(),
            prompt: parsed.prompt,
            examples: normalized_examples(parsed.examples),
            tags: normalized_tags(&manifest.tags),
            icon_path,
            created_at: Some(now.clone()),
            updated_at: Some(now),
            enabled: true,
            active: false,
            recommended_model: normalized_optional(manifest.recommended_model),
            compatible_app_version: normalized_optional(manifest.compatible_app_version),
            origin_pack_id: normalized_optional(manifest.origin_pack_id),
            origin_author_login: normalized_optional(manifest.origin_author_login),
        };
        let mut next = packs.clone();
        next.insert(0, pack.clone());
        if let Err(error) = self.persist_locked(&packs, &next) {
            if error.code != BackendErrorCode::OutcomeUnknown && pack.icon_path.is_some() {
                if let Some(asset_root) = &self.asset_root {
                    cleanup_style_pack_asset_dir(asset_root, &pack.id);
                }
            }
            return Err(error);
        }
        *packs = next;
        Ok(pack)
    }

    pub fn export_zip_bytes(&self, id: &str) -> Result<Vec<u8>, BackendError> {
        let pack = self.get(id)?;
        let cursor = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let icon_file = pack
            .icon_path
            .as_deref()
            .and_then(|path| Path::new(path).file_name())
            .and_then(|name| name.to_str())
            .map(|name| format!("assets/{name}"));
        let manifest = StylePackArchiveManifest {
            schema_version: 1,
            id: pack.id.clone(),
            name: pack.name.clone(),
            description: pack.description.clone(),
            author: pack.author.clone(),
            version: pack.version.clone(),
            base_mode: pack.base_mode,
            selection_prompt: (!pack.selection_prompt.trim().is_empty())
                .then(|| pack.selection_prompt.clone()),
            voice_edit_prompt: (!pack.voice_edit_prompt.trim().is_empty())
                .then(|| pack.voice_edit_prompt.clone()),
            tags: pack.tags.clone(),
            prompt_file: "prompt.md".into(),
            examples_file: "examples.json".into(),
            icon_file: icon_file.clone(),
            recommended_model: pack.recommended_model.clone(),
            compatible_app_version: pack.compatible_app_version.clone(),
            origin_pack_id: pack.origin_pack_id.clone(),
            origin_author_login: pack.origin_author_login.clone(),
        };

        zip.start_file("manifest.json", options)
            .map_err(archive_error)?;
        zip.write_all(
            serde_json::to_string_pretty(&manifest)
                .map_err(|_| persistence_error("encode style pack manifest"))?
                .as_bytes(),
        )
        .map_err(|_| persistence_error("write style pack manifest"))?;
        zip.start_file("prompt.md", options)
            .map_err(archive_error)?;
        zip.write_all(pack.prompt.as_bytes())
            .map_err(|_| persistence_error("write style pack prompt"))?;
        zip.start_file("examples.json", options)
            .map_err(archive_error)?;
        zip.write_all(
            serde_json::to_string_pretty(&pack.examples)
                .map_err(|_| persistence_error("encode style pack examples"))?
                .as_bytes(),
        )
        .map_err(|_| persistence_error("write style pack examples"))?;

        if let (Some(source_path), Some(entry_name)) = (&pack.icon_path, &icon_file) {
            let source_path = Path::new(source_path);
            if crate::fs_ops::is_file(source_path) {
                zip.start_file(entry_name, options).map_err(archive_error)?;
                let icon =
                    fs::read(source_path).map_err(|_| persistence_error("read style pack icon"))?;
                zip.write_all(&icon)
                    .map_err(|_| persistence_error("write style pack icon"))?;
            }
        }
        let cursor = zip.finish().map_err(archive_error)?;
        Ok(cursor.into_inner())
    }

    pub fn export_to_zip(&self, id: &str, target: &Path) -> Result<(), BackendError> {
        atomic_write(target, &self.export_zip_bytes(id)?)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Vec<StylePack>>, BackendError> {
        let mut state = self.state.lock().map_err(|_| {
            BackendError::new(BackendErrorCode::Internal, "style pack store lock poisoned")
        })?;
        if let Some(doc) = &self.doc {
            *state = doc.load_rows(&[], crate::store::style_pack_rows::load_all)?;
        }
        Ok(state)
    }

    fn lock_for_mutation(&self) -> Result<std::sync::MutexGuard<'_, Vec<StylePack>>, BackendError> {
        self.lock()
    }

    fn persist_locked(
        &self,
        expected: &[StylePack],
        packs: &[StylePack],
    ) -> Result<(), BackendError> {
        match &self.doc {
            Some(doc) => doc.store(|tx| Self::replace_if_current(tx, expected, packs)),
            None => Ok(()),
        }
    }

    fn replace_if_current(
        tx: &rusqlite::Transaction<'_>,
        expected: &[StylePack],
        packs: &[StylePack],
    ) -> Result<(), BackendError> {
        if crate::store::style_pack_rows::load_all(tx)?.as_slice() != expected {
            return Err(persistence_error(
                "style packs changed in another process; retry the edit",
            ));
        }
        crate::store::style_pack_rows::replace_all(tx, packs)
    }
}

fn reconcile_stored_packs(packs: &mut Vec<StylePack>) -> bool {
    let changed = reconcile_builtin_packs(packs) | ensure_at_least_one_enabled(packs);
    sort_packs(packs);
    changed
}

pub fn migrate_style_packs_from_preferences(
    packs: &mut Vec<StylePack>,
    preferences: &UserPreferences,
) -> bool {
    let mut changed = false;
    let legacy_prompts = preferences.style_system_prompts.clone();
    for builtin in builtin_style_packs()
        .into_iter()
        .filter(|pack| builtin_mode(&pack.id).is_some())
    {
        if let Some(index) = packs.iter().position(|pack| pack.id == builtin.id) {
            let pack = &mut packs[index];
            if pack.kind != StylePackKind::Builtin {
                pack.kind = StylePackKind::Builtin;
                changed = true;
            }
            if pack.name.trim().is_empty() {
                pack.name = builtin.name.clone();
                changed = true;
            }
            if pack.description.trim().is_empty() {
                pack.description = builtin.description.clone();
                changed = true;
            }
            if pack.prompt.trim().is_empty() {
                pack.prompt = builtin.prompt.clone();
                changed = true;
            }
            if pack.selection_prompt.trim().is_empty() {
                pack.selection_prompt = builtin.selection_prompt.clone();
                changed = true;
            }
            if pack.examples.is_empty() {
                pack.examples = builtin.examples.clone();
                changed = true;
            }
            if pack.tags.is_empty() {
                pack.tags = builtin.tags.clone();
                changed = true;
            }
            if pack.version.trim().is_empty() {
                pack.version = builtin.version.clone();
                changed = true;
            }
            if pack.author.is_none() {
                pack.author = builtin.author.clone();
                changed = true;
            }
            if pack.compatible_app_version.is_none() {
                pack.compatible_app_version = builtin.compatible_app_version.clone();
                changed = true;
            }
            if pack.created_at.is_none() {
                pack.created_at = Some(crate::timestamps::now_utc_text());
                changed = true;
            }
            if pack.base_mode != builtin.base_mode {
                pack.base_mode = builtin.base_mode;
                changed = true;
            }
        } else {
            let mut pack = builtin;
            pack.prompt = legacy_prompts.for_mode(pack.base_mode).to_string();
            if let Some(version) = crate::style_packs::released_dictation_version(&pack) {
                pack.version = version.into();
            }
            pack.enabled = preferences.enabled_modes.contains(&pack.base_mode);
            let now = crate::timestamps::now_utc_text();
            pack.created_at = Some(now.clone());
            pack.updated_at = Some(now);
            packs.push(pack);
            changed = true;
        }
    }
    sort_packs(packs);
    changed
}

fn reconcile_builtin_packs(packs: &mut Vec<StylePack>) -> bool {
    use crate::style_packs::{
        is_known_intent_release, normalize_synced_builtin_pack, released_dictation_version,
        upgrade_shipped_builtin_metadata, BUILTIN_INTENT_ID,
    };
    let mut changed = false;
    for builtin in builtin_style_packs() {
        let indices: Vec<usize> = packs
            .iter()
            .enumerate()
            .filter(|(_, pack)| {
                pack.id == builtin.id
                    || builtin.id == BUILTIN_INTENT_ID && is_known_intent_release(pack)
            })
            .map(|(index, _)| index)
            .collect();
        if !indices.is_empty() {
            for index in indices {
                let local = &mut packs[index];
                let intent = builtin.id == BUILTIN_INTENT_ID;
                let released = if intent {
                    is_known_intent_release(local)
                } else {
                    local.kind == StylePackKind::Builtin
                        && released_dictation_version(local).is_some()
                };
                let before_kind = local.kind;
                normalize_synced_builtin_pack(local);
                changed |= before_kind != local.kind;
                if version_newer(&builtin.version, &local.version) && released {
                    local.version = builtin.version.clone();
                    local.prompt = builtin.prompt.clone();
                    if intent {
                        local.selection_prompt = builtin.selection_prompt.clone();
                        local.kind = StylePackKind::Builtin;
                    } else {
                        upgrade_shipped_builtin_metadata(local, &builtin);
                    }
                    local.updated_at = Some(crate::timestamps::now_utc_text());
                    changed = true;
                }
            }
        } else {
            packs.push(builtin);
            changed = true;
        }
    }
    changed
}

fn ensure_at_least_one_enabled(packs: &mut [StylePack]) -> bool {
    if packs.iter().any(|pack| pack.enabled) {
        return false;
    }
    let index = packs
        .iter()
        .position(|pack| pack.id == default_active_style_pack_id())
        .or_else(|| (!packs.is_empty()).then_some(0));
    if let Some(pack) = index.and_then(|index| packs.get_mut(index)) {
        pack.enabled = true;
        pack.updated_at = Some(crate::timestamps::now_utc_text());
        return true;
    }
    false
}

fn sort_packs(packs: &mut [StylePack]) {
    packs.sort_by(|left, right| {
        let kind = |pack: &StylePack| match pack.kind {
            StylePackKind::Builtin => 0,
            StylePackKind::Imported => 1,
        };
        let mode = |pack: &StylePack| match pack.base_mode {
            PolishMode::Raw => 0,
            PolishMode::Light => 1,
            PolishMode::Structured => 2,
            PolishMode::Formal => 3,
        };
        (kind(left), mode(left), &left.name).cmp(&(kind(right), mode(right), &right.name))
    });
}

fn builtin_mode(id: &str) -> Option<PolishMode> {
    [
        PolishMode::Raw,
        PolishMode::Light,
        PolishMode::Structured,
        PolishMode::Formal,
    ]
    .into_iter()
    .find(|mode| builtin_style_pack_id(*mode) == id)
}

fn version_newer(left: &str, right: &str) -> bool {
    let parts = |value: &str| {
        value
            .split('-')
            .next()
            .unwrap_or(value)
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    let left = parts(left);
    let right = parts(right);
    (0..left.len().max(right.len()))
        .find_map(|index| {
            let left = left.get(index).copied().unwrap_or(0);
            let right = right.get(index).copied().unwrap_or(0);
            (left != right).then_some(left > right)
        })
        .unwrap_or(false)
}

pub fn sync_style_pack_preferences(preferences: &mut UserPreferences, packs: &[StylePack]) -> bool {
    let enabled = packs.iter().filter(|pack| pack.enabled).collect::<Vec<_>>();
    let active = packs
        .iter()
        .find(|pack| pack.id == preferences.active_style_pack_id && pack.enabled)
        .or_else(|| {
            packs.iter().find(|pack| {
                pack.id == builtin_style_pack_id(preferences.default_mode) && pack.enabled
            })
        })
        .or_else(|| enabled.first().copied());

    let Some(active_pack) = active else {
        return false;
    };

    let mut changed = false;
    if preferences.active_style_pack_id != active_pack.id {
        preferences.active_style_pack_id = active_pack.id.clone();
        changed = true;
    }
    if preferences.default_mode != active_pack.base_mode {
        preferences.default_mode = active_pack.base_mode;
        changed = true;
    }
    if !packs
        .iter()
        .any(|pack| pack.id == preferences.selection_polish_style_pack_id && pack.enabled)
    {
        preferences.selection_polish_style_pack_id = active_pack.id.clone();
        changed = true;
    }

    let enabled_modes = enabled_modes_from_style_packs(packs);
    if preferences.enabled_modes != enabled_modes {
        preferences.enabled_modes = enabled_modes;
        changed = true;
    }
    changed | sync_builtin_style_prompt_preferences(preferences, packs)
}

fn sync_builtin_style_prompt_preferences(
    preferences: &mut UserPreferences,
    packs: &[StylePack],
) -> bool {
    let mut changed = false;
    let mut saw_builtin = false;
    for mode in [
        PolishMode::Raw,
        PolishMode::Light,
        PolishMode::Structured,
        PolishMode::Formal,
    ] {
        let Some(pack) = packs.iter().find(|pack| {
            pack.kind == StylePackKind::Builtin && pack.id == builtin_style_pack_id(mode)
        }) else {
            continue;
        };
        saw_builtin = true;
        if preferences.style_system_prompts.for_mode(mode) == pack.prompt {
            continue;
        }
        match mode {
            PolishMode::Raw => preferences.style_system_prompts.raw = pack.prompt.clone(),
            PolishMode::Light => preferences.style_system_prompts.light = pack.prompt.clone(),
            PolishMode::Structured => {
                preferences.style_system_prompts.structured = pack.prompt.clone()
            }
            PolishMode::Formal => preferences.style_system_prompts.formal = pack.prompt.clone(),
        }
        changed = true;
    }
    if saw_builtin && preferences.custom_style_prompts != CustomStylePrompts::default() {
        preferences.custom_style_prompts = CustomStylePrompts::default();
        changed = true;
    }
    changed
}

pub fn enabled_modes_from_style_packs(packs: &[StylePack]) -> Vec<PolishMode> {
    [
        PolishMode::Raw,
        PolishMode::Light,
        PolishMode::Structured,
        PolishMode::Formal,
    ]
    .into_iter()
    .filter(|mode| {
        packs
            .iter()
            .any(|pack| pack.enabled && pack.base_mode == *mode)
    })
    .collect()
}

fn normalized_examples(examples: Vec<StylePackExample>) -> Vec<StylePackExample> {
    examples
        .into_iter()
        .filter_map(|example| {
            let input = example.input.trim().to_string();
            let output = example.output.trim().to_string();
            (!input.is_empty() || !output.is_empty()).then_some(StylePackExample {
                title: normalized_optional(example.title),
                input,
                output,
            })
        })
        .collect()
}

fn normalized_tags(tags: &[String]) -> Vec<String> {
    let mut output = Vec::new();
    for tag in tags {
        let tag = tag.trim();
        if !tag.is_empty() && !output.iter().any(|existing| existing == tag) {
            output.push(tag.to_string());
        }
    }
    output
}

fn normalized_optional(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

fn normalized_version(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        "1.0.0".to_string()
    } else {
        value.to_string()
    }
}

fn required_text(value: &str, field: &str) -> Result<String, BackendError> {
    let value = value.trim();
    if value.is_empty() {
        Err(BackendError::new(
            BackendErrorCode::InvalidArgument,
            format!("{field} is empty"),
        ))
    } else {
        Ok(value.to_string())
    }
}

fn invalid_icon(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidArgument, message)
}

fn unique_imported_id(packs: &[StylePack], requested: &str) -> String {
    let mut base = requested
        .trim()
        .chars()
        .filter_map(|character| match character {
            character if character.is_ascii_alphanumeric() => Some(character.to_ascii_lowercase()),
            '-' | '_' | '.' => Some(character),
            ' ' | '/' | '\\' => Some('-'),
            _ => None,
        })
        .collect::<String>();
    base = base.trim_matches(['-', '.', '_']).to_string();
    if base.is_empty() {
        base = format!("imported-{}", uuid::Uuid::new_v4().simple());
    } else if base.starts_with("builtin.") {
        base = format!("imported.{base}");
    }
    if !packs.iter().any(|pack| pack.id == base) {
        return base;
    }
    for index in 2usize.. {
        let candidate = format!("{base}-{index}");
        if !packs.iter().any(|pack| pack.id == candidate) {
            return candidate;
        }
    }
    unreachable!()
}

fn not_found(id: &str) -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidArgument,
        format!("style pack {id} not found"),
    )
}

fn archive_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidArgument,
        format!("invalid style pack archive: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_preserves_builtin_invariants_and_normalizes_imports() {
        let dir = crate::testing::TestDataDir::new("style-packs");
        let store = StylePackStore::at_path(dir.path().join("style-packs.json")).unwrap();
        assert_eq!(store.list().unwrap().len(), 5);
        let mut imported = StylePack {
            id: "Builtin.Custom Pack".to_string(),
            name: "  My Pack  ".to_string(),
            prompt: "prompt".to_string(),
            tags: vec![" tag ".to_string(), "tag".to_string()],
            ..StylePack::default()
        };
        imported = store.create(imported).unwrap();
        assert_eq!(imported.id, "imported.builtin.custom-pack");
        assert_eq!(imported.name, "My Pack");
        assert_eq!(imported.tags, vec!["tag"]);
        store.remove_imported(&imported.id).unwrap();
        assert_eq!(
            store
                .remove_imported(&default_active_style_pack_id())
                .unwrap_err()
                .code,
            BackendErrorCode::InvalidArgument
        );
    }

    #[test]
    fn update_preserves_voice_edit_prompt() {
        let store = StylePackStore::in_memory();
        let created = store
            .create(StylePack {
                name: "voice-edit".into(),
                prompt: "dictation".into(),
                selection_prompt: "selection".into(),
                voice_edit_prompt: "edit-plan-v1".into(),
                ..StylePack::default()
            })
            .unwrap();
        let mut next = created.clone();
        next.voice_edit_prompt = "edit-plan-v2".into();
        next.selection_prompt = "selection-2".into();
        let updated = store.update_if_current(next).unwrap();
        assert_eq!(
            store.update_if_current(created.clone()).unwrap_err().code,
            BackendErrorCode::InvalidState
        );
        assert_eq!(updated.voice_edit_prompt, "edit-plan-v2");
        assert_eq!(updated.selection_prompt, "selection-2");
        assert_eq!(
            store.get(&created.id).unwrap().voice_edit_prompt,
            "edit-plan-v2"
        );
    }

    #[test]
    fn disabling_every_pack_reenables_the_product_default() {
        let store = StylePackStore::in_memory();
        for pack in store.list().unwrap() {
            store.set_enabled(&pack.id, false).unwrap();
        }
        assert!(store.get(&default_active_style_pack_id()).unwrap().enabled);
    }
}

#[cfg(test)]
mod contract_tests;
