use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AskEntryIntentMode {
    SemanticHybrid,
    #[default]
    SeparateModel,
    MainModelTool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskEntrySettings {
    pub auto_voice_on_open: bool,
    pub intent_mode: AskEntryIntentMode,
}

impl Default for AskEntrySettings {
    fn default() -> Self {
        Self {
            auto_voice_on_open: true,
            intent_mode: AskEntryIntentMode::default(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskEntrySettingsPatch {
    auto_voice_on_open: Option<bool>,
    intent_mode: Option<AskEntryIntentMode>,
}

#[derive(Deserialize)]
#[serde(remote = "AskEntrySettings", rename_all = "camelCase")]
struct StoredSettings {
    #[serde(default = "default_auto_voice_on_open")]
    auto_voice_on_open: bool,
    #[serde(default)]
    intent_mode: AskEntryIntentMode,
}

fn default_auto_voice_on_open() -> bool {
    AskEntrySettings::default().auto_voice_on_open
}

fn decode_stored(bytes: &[u8]) -> serde_json::Result<AskEntrySettings> {
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    let settings = StoredSettings::deserialize(&mut decoder)?;
    decoder.end()?;
    Ok(settings)
}

fn persist(path: &Path, settings: AskEntrySettings) -> anyhow::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let parent =
        parent.ok_or_else(|| anyhow::anyhow!("Ask entry settings directory is missing"))?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&serde_json::to_vec(&settings)?)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub struct AskEntrySettingsStore {
    path: Option<PathBuf>,
    committed: RwLock<Result<AskEntrySettings, String>>,
    writes: Mutex<()>,
}

impl AskEntrySettingsStore {
    pub const FILE_NAME: &str = "ask-entry-settings.json";

    pub fn load(path: Option<PathBuf>) -> Self {
        let committed = match path.as_deref() {
            Some(path) => match fs::read(path) {
                Ok(bytes) => decode_stored(&bytes)
                    .map_err(|error| format!("Invalid Ask entry settings: {error}")),
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    Ok(AskEntrySettings::default())
                }
                Err(error) => Err(format!("Could not read Ask entry settings: {error}")),
            },
            None => Err("Ask entry settings storage is unavailable.".into()),
        };

        Self {
            path,
            committed: RwLock::new(committed),
            writes: Mutex::new(()),
        }
    }

    pub fn read(&self) -> Result<AskEntrySettings, String> {
        self.committed.read().clone()
    }

    pub fn write(&self, patch: AskEntrySettingsPatch) -> Result<AskEntrySettings, String> {
        let _writer = self.writes.lock();
        let previous = self.read();
        let settings = match (patch.auto_voice_on_open, patch.intent_mode) {
            (Some(auto_voice_on_open), Some(intent_mode)) => AskEntrySettings {
                auto_voice_on_open,
                intent_mode,
            },
            (auto_voice, mode) => {
                let previous = *previous.as_ref().map_err(Clone::clone)?;
                AskEntrySettings {
                    auto_voice_on_open: auto_voice.unwrap_or(previous.auto_voice_on_open),
                    intent_mode: mode.unwrap_or(previous.intent_mode),
                }
            }
        };
        if previous
            .as_ref()
            .is_ok_and(|previous| *previous == settings)
        {
            return Ok(settings);
        }
        let path = self
            .path
            .as_deref()
            .ok_or("Ask entry settings storage is unavailable.")?;
        persist(path, settings)
            .map_err(|error| format!("Could not save Ask entry settings: {error}"))?;
        *self.committed.write() = Ok(settings);
        Ok(settings)
    }
}
