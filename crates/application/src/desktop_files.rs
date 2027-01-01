//! Local documents shared by the desktop GUI and the Linux command surface.
//! These operations block. UI callers run them on the blocking executor.
use crate::filesystem::{installed, OpenOptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

pub fn read_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let fs = installed()?;
    if !fs.symlink_metadata(path)?.is_file() {
        return Err(invalid("Expected a regular file"));
    }
    let file = fs.open(
        path,
        &OpenOptions {
            read: true,
            ..Default::default()
        },
    )?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err(invalid("Invalid file or size exceeds the limit"));
    }
    let mut data = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(invalid("File exceeds the size limit"));
    }
    Ok(data)
}

/// Publish beside the destination. An error syncing the directory after
/// rename is reported without attempting to roll the destination back.
pub fn publish(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let fs = installed()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| invalid("Missing destination directory"))?;
    match fs.symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(invalid("Invalid destination")),
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let temp = parent.join(format!(".openless-{}.tmp", uuid::Uuid::new_v4()));
    if let Err(e) = fs.atomic_write(&temp, path, bytes) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            let _ = fs.remove_file(&temp);
        }
        return Err(e);
    }
    fs.sync_directory(parent)
}

const GUIDE: &str = "desktop-onboarding.json";
const GUIDE_LIMIT: u64 = 1024 * 1024 - 1;

pub fn onboarding(root: &Path) -> io::Result<Value> {
    match read_bounded(&root.join(GUIDE), GUIDE_LIMIT) {
        Ok(bytes) => {
            let value: Value = serde_json::from_slice(&bytes)?;
            if !value.is_object()
                || !matches!(
                    value.get("tutorials"),
                    None | Some(Value::Null | Value::Object(_))
                )
            {
                return Err(invalid("Invalid guide record"));
            }
            Ok(value)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e),
    }
}

/// Merge changed fields into the existing document, preserving tutorials and
/// keys owned by newer versions. An unreadable document is never replaced.
pub fn update_onboarding(root: &Path, update: impl FnOnce(&mut Value)) -> io::Result<()> {
    static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITE
        .lock()
        .map_err(|_| io::Error::other("Onboarding update interrupted"))?;
    let mut data = onboarding(root)?;
    update(&mut data);
    let bytes = serde_json::to_vec_pretty(&data)?;
    if !data.is_object() || bytes.len() as u64 > GUIDE_LIMIT {
        return Err(invalid("Invalid guide record"));
    }
    publish(&root.join(GUIDE), &bytes)
}

pub const MAX_AVATAR_BYTES: usize = 512 * 1024;

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct AvatarLogin(String);

impl AvatarLogin {
    pub fn parse(raw: &str) -> Option<Self> {
        let login = raw.trim().trim_start_matches('@');
        (!login.is_empty()
            && login.len() <= 39
            && login
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-'))
        .then(|| Self(login.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub struct AvatarCache(PathBuf);

impl AvatarCache {
    pub fn new(root: &Path, login: &AvatarLogin) -> Self {
        Self(root.join("avatars").join(format!("{}.img", login.as_str())))
    }

    pub fn load(&self) -> Option<Vec<u8>> {
        let fs = installed().ok()?;
        let parent = self.0.parent()?;
        if !fs.symlink_metadata(parent).ok()?.is_dir() {
            return None;
        }
        let modified = fs.symlink_metadata(&self.0).ok()?.modified().ok()?;
        if SystemTime::now().duration_since(modified).ok()? > Duration::from_secs(7 * 24 * 3600) {
            return None;
        }
        read_bounded(&self.0, MAX_AVATAR_BYTES as u64).ok()
    }

    pub fn store(&self, bytes: &[u8]) -> io::Result<()> {
        let fs = installed()?;
        let parent = self
            .0
            .parent()
            .ok_or_else(|| invalid("Invalid avatar path"))?;
        fs.create_dir_all(parent)?;
        if !fs.symlink_metadata(parent)?.is_dir() || bytes.len() > MAX_AVATAR_BYTES {
            return Err(invalid("Invalid avatar cache"));
        }
        publish(&self.0, bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Fonts {
    pub ui: String,
    pub body: String,
    pub title: String,
    pub code: String,
    pub numbers: String,
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

/// A local display choice. System delegates to the current platform preference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollbarVisibility {
    #[default]
    System,
    WhenScrolling,
    Always,
    Hidden,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Typography {
    version: u8,
    pub fonts: Fonts,
    pub width: String,
    #[serde(default)]
    pub scrollbar_visibility: ScrollbarVisibility,
    /// Expanded sidebar groups in navigation order (Styles, Tools).
    #[serde(default)]
    pub sidebar_groups: [bool; 2],
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            version: 1,
            fonts: Fonts {
                ui: "system".into(),
                body: "system".into(),
                title: "system".into(),
                code: "mono".into(),
                numbers: "system".into(),
                extra: Default::default(),
            },
            width: "comfortable".into(),
            scrollbar_visibility: ScrollbarVisibility::System,
            sidebar_groups: [false; 2],
            extra: Default::default(),
        }
    }
}

impl Typography {
    const FILE: &'static str = "typography.json";
    const LIMIT: u64 = 16384;

    fn validate(&self) -> io::Result<()> {
        let f = &self.fonts;
        if self.version != 1
            || !matches!(self.width.as_str(), "comfortable" | "narrow" | "wide")
            || ![&f.ui, &f.body, &f.title, &f.code, &f.numbers]
                .into_iter()
                .all(|name| {
                    matches!(
                        name.as_str(),
                        "system" | "humanist" | "cjk" | "serif" | "song" | "mono" | "menlo"
                    )
                })
        {
            return Err(invalid("Invalid typography"));
        }
        Ok(())
    }

    pub fn read(dir: &Path) -> io::Result<Option<Self>> {
        match read_bounded(&dir.join(Self::FILE), Self::LIMIT) {
            Ok(bytes) => {
                let prefs: Self = serde_json::from_slice(&bytes)?;
                prefs.validate()?;
                Ok(Some(prefs))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn load(dir: &Path) -> Self {
        Self::read(dir).ok().flatten().unwrap_or_default()
    }

    pub fn write(&self, dir: &Path) -> io::Result<()> {
        self.validate()?;
        let mut next = self.clone();
        if let Some(existing) = Self::read(dir)? {
            next.extra.extend(existing.extra);
            next.fonts.extra.extend(existing.fonts.extra);
        }
        let bytes = serde_json::to_vec(&next)?;
        if bytes.len() as u64 > Self::LIMIT {
            return Err(invalid("Typography exceeds the size limit"));
        }
        publish(&dir.join(Self::FILE), &bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct InterfaceBoot {
    pub locale: String,
}

impl Default for InterfaceBoot {
    fn default() -> Self {
        Self {
            locale: "system".into(),
        }
    }
}

impl InterfaceBoot {
    const FILE: &'static str = "interface-boot.json";
    pub fn load(dir: &Path) -> Option<Self> {
        let bytes = read_bounded(&dir.join(Self::FILE), 512).ok()?;
        let raw: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        // Validate the old cache format without applying its zoom.
        if raw.get("scale").is_some_and(|scale| {
            !matches!(scale.as_str(), Some("small" | "medium" | "large"))
        }) {
            return None;
        }
        let value: Self = serde_json::from_value(raw).ok()?;
        (!value.locale.is_empty() && value.locale.len() <= 32).then_some(value)
    }

    pub fn write(&self, dir: &Path) -> io::Result<()> {
        publish(&dir.join(Self::FILE), &serde_json::to_vec(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_appearance_documents_keep_fonts_and_follow_the_os() {
        let mut json = serde_json::to_value(Typography::default()).unwrap();
        let fields = json.as_object_mut().unwrap();
        fields.remove("scrollbar_visibility");
        fields.remove("sidebar_groups");
        json["fonts"]["ui"] = "humanist".into();
        json["extension"] = true.into();
        let prefs: Typography = serde_json::from_value(json).unwrap();
        prefs.validate().unwrap();
        assert_eq!(prefs.fonts.ui, "humanist");
        assert_eq!(prefs.scrollbar_visibility, ScrollbarVisibility::System);
        assert_eq!(prefs.sidebar_groups, [false; 2]);
        assert_eq!(serde_json::to_value(prefs).unwrap()["extension"], true);
    }

    #[test]
    fn appearance_serializes_every_mode_and_both_sidebar_choices() {
        use ScrollbarVisibility::*;
        for (mode, wire) in [
            (System, "system"),
            (WhenScrolling, "when_scrolling"),
            (Always, "always"),
            (Hidden, "hidden"),
        ] {
            let prefs = Typography {
                scrollbar_visibility: mode,
                sidebar_groups: [true, false],
                ..Typography::default()
            };
            let json = serde_json::to_value(&prefs).unwrap();
            assert_eq!(json["scrollbar_visibility"], wire);
            assert_eq!(serde_json::from_value::<Typography>(json).unwrap(), prefs);
        }
    }
}
