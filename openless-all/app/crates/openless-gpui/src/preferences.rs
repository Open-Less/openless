use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
};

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

struct PendingSave {
    dir: PathBuf,
    prefs: UiPreferences,
    on_error: Box<dyn FnOnce(String) + Send>,
}

struct SaveWorker {
    pending: Arc<Mutex<VecDeque<PendingSave>>>,
    wake: mpsc::Sender<()>,
    thread: thread::JoinHandle<()>,
}

static SAVES: Mutex<Option<SaveWorker>> = Mutex::new(None);

impl SaveWorker {
    fn start() -> Result<Self, String> {
        let pending = Arc::new(Mutex::new(VecDeque::<PendingSave>::new()));
        let queue = Arc::clone(&pending);
        let (wake, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("openless-ui-preferences".into())
            .spawn(move || {
                for () in receiver {
                    let next = queue.lock().unwrap().pop_front().unwrap();
                    // Never hold the queue lock across SQLite or the error callback.
                    if let Err(error) = next.prefs.save(&next.dir) {
                        eprintln!("OpenLess UI preferences: {error}");
                        (next.on_error)(error);
                    }
                }
            })
            .map_err(|err| err.to_string())?;
        Ok(Self {
            pending,
            wake,
            thread,
        })
    }
}

pub fn save_background(
    data_dir: &Path,
    prefs: &UiPreferences,
    on_error: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    prefs.validate().map_err(|err| err.to_string())?;
    let mut slot = SAVES.lock().unwrap();
    if slot.is_none() {
        *slot = Some(SaveWorker::start()?);
    }
    let worker = slot.as_ref().unwrap();
    let mut queue = worker.pending.lock().unwrap();
    // One wake per pending directory. Replacing a snapshot moves it to the
    // back, preserving the order of the surviving edits across directories.
    if let Some(index) = queue.iter().position(|save| save.dir == data_dir) {
        queue.remove(index);
    } else {
        worker.wake.send(()).map_err(|err| err.to_string())?;
    }
    queue.push_back(PendingSave {
        dir: data_dir.to_owned(),
        prefs: prefs.clone(),
        on_error: Box::new(on_error),
    });
    Ok(())
}

pub fn flush_saves() {
    let mut slot = SAVES.lock().unwrap();
    if let Some(worker) = slot.take() {
        drop(worker.wake);
        if worker.thread.join().is_err() {
            eprintln!("OpenLess UI preferences worker panicked");
        }
    }
}

fn read_row(db: &Connection) -> Result<Option<UiPreferences>, Error> {
    let row: Option<(i64, String)> = db
        .query_row(
            "SELECT version, payload FROM ui_preferences WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match row {
        Some((1, payload)) => {
            let prefs = serde_json::from_str::<UiPreferences>(&payload)?;
            prefs.validate()?;
            Ok(Some(prefs))
        }
        Some(_) => Err("Unsupported OpenLess UI preferences version".into()),
        None => Ok(None),
    }
}

fn access(dir: &Path, update: Option<&UiPreferences>) -> Result<UiPreferences, Error> {
    if !legacy::exists(dir)? {
        fs::create_dir_all(dir)?;
    }
    let path = dir.join("ui-preferences.sqlite3");
    let exists = legacy::check_database(&path)?;
    #[cfg(unix)]
    if !exists {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)?;
    }
    let mut db = Connection::open(path)?;
    // A normal connection also lets SQLite recover an interrupted rollback
    // journal. A committed load only takes the SELECT's shared read lock.
    if update.is_none()
        && exists
        && db.table_exists(None, "ui_preferences")?
        && let Some(prefs) = read_row(&db)?
    {
        return Ok(prefs);
    }
    db.pragma_update(None, "synchronous", "FULL")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS ui_preferences (
        id INTEGER PRIMARY KEY CHECK(id = 1), version INTEGER NOT NULL, payload TEXT NOT NULL
    )",
    )?;
    // Recheck the migration marker under the write lock: a concurrent first
    // load may have committed it while we waited.
    let row = read_row(&tx)?;
    let importing = row.is_none();
    let prefs = match row {
        Some(prefs) => prefs,
        None if update.is_some() => return Err("Load UI preferences before saving".into()),
        None => legacy::import(dir)?,
    };
    let next = update.unwrap_or(&prefs);
    if importing || next != &prefs {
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
