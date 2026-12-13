use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

mod legacy;

const LOCALES: &[&str] = &[
    "system", "zh-CN", "zh-TW", "en", "ja", "ko", "es", "fr", "de",
];
const THEMES: &[&str] = &["system", "light", "dark"];
const SCALES: &[&str] = &["small", "medium", "large"];
const FONTS: &[&str] = &[
    "system", "humanist", "cjk", "serif", "song", "mono", "menlo",
];
const STEPS: &[&str] = &[
    "welcome",
    "microphone",
    "accessibility",
    "mode",
    "recognition",
    "polish",
    "shortcut",
    "tutorialShortcut",
    "tutorialAdvanced",
    "tutorialMaterials",
    "finish",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Typography {
    pub version: u8,
    pub fonts: BTreeMap<String, String>,
    pub width: String,
}

impl Default for Typography {
    fn default() -> Self {
        let mut fonts = BTreeMap::new();
        for role in ["ui", "body", "title", "numbers", "code"] {
            let font = if role == "code" { "mono" } else { "system" };
            fonts.insert(role.into(), font.into());
        }
        Self {
            version: 1,
            fonts,
            width: "comfortable".into(),
        }
    }
}

impl Typography {
    fn valid(&self) -> bool {
        self.version == 1
            && matches!(self.width.as_str(), "narrow" | "comfortable" | "wide")
            && self.fonts.len() == 5
            && ["ui", "body", "title", "code", "numbers"]
                .iter()
                .all(|role| {
                    self.fonts
                        .get(*role)
                        .is_some_and(|font| FONTS.contains(&font.as_str()))
                })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiPreferences {
    pub locale: String,
    pub theme: String,
    pub font_scale: String,
    pub typography: Typography,
    pub recent_fonts: Vec<String>,
    pub onboarding_completed: bool,
    pub onboarding_step: Option<String>,
    pub onboarding_name: String,
    pub onboarding_answers: BTreeMap<String, String>,
    pub tutorials: BTreeMap<String, serde_json::Value>,
    pub autostart_initialized: bool,
    pub hotkey_migration_ack_1_2_7: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            locale: "system".into(),
            theme: "system".into(),
            font_scale: "large".into(),
            typography: Typography::default(),
            recent_fonts: Vec::new(),
            onboarding_completed: false,
            onboarding_step: None,
            onboarding_name: String::new(),
            onboarding_answers: BTreeMap::new(),
            tutorials: BTreeMap::new(),
            autostart_initialized: false,
            hotkey_migration_ack_1_2_7: false,
        }
    }
}

type Error = Box<dyn std::error::Error>;

impl UiPreferences {
    fn validate(&self) -> Result<(), Error> {
        if !LOCALES.contains(&self.locale.as_str())
            || !THEMES.contains(&self.theme.as_str())
            || !SCALES.contains(&self.font_scale.as_str())
            || !self.typography.valid()
            || self.recent_fonts.len() > 5
            || self
                .recent_fonts
                .iter()
                .any(|id| !FONTS.contains(&id.as_str()))
            || self
                .onboarding_step
                .as_deref()
                .is_some_and(|step| !STEPS.contains(&step))
            || self.onboarding_name.encode_utf16().count() > 40
            || self.onboarding_answers.iter().any(|(step, answer)| {
                !STEPS.contains(&step.as_str()) || !matches!(answer.as_str(), "done" | "later")
            })
        {
            return Err("Invalid OpenLess UI preferences".into());
        }
        Ok(())
    }

    /// Save the full snapshot obtained from load. Serialize edits in the owning UI entity.
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        access(data_dir, Some(self))
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
}

pub fn read_original(dir: &Path) -> Result<UiPreferences, String> {
    legacy::import(dir).map_err(|err| err.to_string())
}

pub fn load(data_dir: &Path) -> Result<UiPreferences, String> {
    access(data_dir, None).map_err(|err| err.to_string())
}

fn access(dir: &Path, update: Option<&UiPreferences>) -> Result<UiPreferences, Error> {
    if !legacy::exists(dir)? {
        fs::create_dir_all(dir)?;
    }
    let path = dir.join("ui-preferences.sqlite3");
    legacy::check_database(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)?;
    }
    let mut db = Connection::open(path)?;
    db.pragma_update(None, "synchronous", "FULL")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS ui_preferences (
        id INTEGER PRIMARY KEY CHECK(id = 1), version INTEGER NOT NULL, payload TEXT NOT NULL
    )",
    )?;
    let row: Option<(i64, String)> = tx
        .query_row(
            "SELECT version, payload FROM ui_preferences WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    // The committed row itself is the migration marker. An interrupted import leaves no marker.
    let prefs = match &row {
        Some((1, payload)) => serde_json::from_str::<UiPreferences>(payload)?,
        Some(_) => return Err("Unsupported OpenLess UI preferences version".into()),
        None if update.is_some() => return Err("Load UI preferences before saving".into()),
        None => legacy::import(dir)?,
    };
    prefs.validate()?;
    let next = update.unwrap_or(&prefs);
    if row.is_none() || next != &prefs {
        next.validate()?;
        tx.execute(
            "INSERT INTO ui_preferences(id,version,payload) VALUES(1,1,?1)
            ON CONFLICT(id) DO UPDATE SET payload=excluded.payload",
            [serde_json::to_string(next)?],
        )?;
    }
    tx.commit()?;
    Ok(prefs)
}
