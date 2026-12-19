//! Generic Linux `.desktop` application index + name normalization.
//!
//! Why this exists: the same Linux application reaches us through several
//! source paths with different spellings — `google-chrome` (fcitx5 /
//! AT-SPI process name), `Google Chrome` / `谷歌浏览器` (localized desktop
//! entry or AT-SPI application name), `com.google.Chrome` (XDG app id),
//! `com.microsoft.VSCode` (desktop-file stem) vs `code` (process name) vs
//! `Visual Studio Code` (Name). The historical fix hard-coded only Chrome
//! (`谷歌浏览器`), and because the activity row then *became* that display
//! name, icon lookup (which matches English name / desktop_id /
//! StartupWMClass / Exec basename) could no longer find the icon — the
//! homepage app icons disappeared.
//!
//! This module replaces every per-app hard-coded special case with a
//! generic index built by scanning the standard applications directories
//! (`~/.local/share/applications`, `/usr/local/share/applications`,
//! `/usr/share/applications`, respecting `XDG_DATA_HOME` / `XDG_DATA_DIRS`).
//! Entries are clustered when they share a `StartupWMClass`, an `Exec`
//! basename, or a normalized `Name`/`Name[zh_CN]`; each cluster resolves
//! to one canonical entry that keeps the identifiers icon resolution
//! needs (`app_id` = canonical desktop stem, `icon`) while its display
//! name prefers `Name[zh_CN]` when present.
//!
//! The index is pure/file based (no D-Bus): `DesktopAppIndex::from_dirs`
//! is fully testable with fixture directories, and
//! `DesktopAppIndex::load_default()` reads the live system dirs with a
//! process-wide cache keyed by the resolved directory list.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// One parsed `[Desktop Entry]` (main entry only; actions are ignored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    /// File stem without `.desktop` (e.g. `com.google.Chrome`).
    pub stem: String,
    pub name: Option<String>,
    pub name_zh_cn: Option<String>,
    pub icon: Option<String>,
    pub exec_basename: Option<String>,
    pub startup_wm_class: Option<String>,
    pub no_display: bool,
}

impl DesktopEntry {
    /// Display name: prefer the Simplified-Chinese localized name.
    pub fn display_name(&self) -> Option<&str> {
        self.name_zh_cn.as_deref().or(self.name.as_deref())
    }
}

/// One merged application: all source spellings of the same app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalDesktopApp {
    /// Canonical desktop stem (icon-lookup identifier).
    pub app_id: String,
    /// Shortest program-like identifier in the cluster (a stem,
    /// `StartupWMClass`, or `Exec` basename, lowercased), stable across
    /// source spellings for activity/input-app identity.
    pub program_id: String,
    /// Display name (`Name[zh_CN]` preferred, else `Name`, else stem).
    pub display_name: String,
    pub icon: Option<String>,
    /// Every alias / identifier that should resolve to this app:
    /// stems, StartupWMClasses, Exec basenames, Name, Name[zh_CN] —
    /// all pre-normalized with [`normalize_app_key`].
    pub alias_keys: BTreeSet<String>,
}

/// Normalize any source spelling into a comparison key: strip `linux:`
/// prefix and `.desktop` suffix, drop non-alphanumerics, lowercase.
/// `Google Chrome`, `google-chrome`, `com.google.Chrome` and
/// `linux:google-chrome` all become `googlechrome`/`comgooglechrome`
/// (the latter two stay distinct keys; clustering joins them).
pub fn normalize_app_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_prefix = trimmed.strip_prefix("linux:").unwrap_or(trimmed);
    let without_suffix = without_prefix.strip_suffix(".desktop").unwrap_or(without_prefix);
    let key: String = without_suffix
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    (!key.is_empty()).then_some(key)
}

/// Split an `Exec=` line into its program basename, honouring quotes and
/// %-field codes. `/usr/bin/google-chrome-stable %U` -> `google-chrome-stable`;
/// `env VAR=1 /usr/bin/foo` -> `foo` (leading `env` assignments skipped).
pub fn exec_basename(exec: &str) -> Option<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in exec.chars() {
        match ch {
            '"' | '\'' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let mut iter = tokens.into_iter();
    let mut first = iter.next()?;
    if Path::new(&first).file_name().and_then(|n| n.to_str()) == Some("env") {
        for tok in iter.by_ref() {
            if tok.contains('=') || tok.starts_with('-') {
                continue;
            }
            first = tok;
            break;
        }
    }
    let base = Path::new(&first)
        .file_name()
        .and_then(|n| n.to_str())?
        .trim()
        .to_string();
    (!base.is_empty()).then_some(base)
}

/// Parse the `[Desktop Entry]` section of one `.desktop` file's text.
pub fn parse_desktop_entry(stem: &str, text: &str) -> DesktopEntry {
    let mut entry = DesktopEntry {
        stem: stem.trim().trim_end_matches(".desktop").to_string(),
        name: None,
        name_zh_cn: None,
        icon: None,
        exec_basename: None,
        startup_wm_class: None,
        no_display: false,
    };
    let mut in_entry = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let clean = |v: &str| -> Option<String> {
            let v = v.trim();
            (!v.is_empty() && !v.chars().any(char::is_control)).then(|| v.to_string())
        };
        match key.trim() {
            "Name" => entry.name = clean(value),
            "Name[zh_CN]" => entry.name_zh_cn = clean(value),
            "Icon" => entry.icon = clean(value),
            "StartupWMClass" => entry.startup_wm_class = clean(value),
            "Exec" => entry.exec_basename = clean(value).and_then(|v| exec_basename(&v)),
            "NoDisplay" => entry.no_display = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    entry
}

/// Rank a cluster member for canonical selection: visible entries win,
/// then earlier (higher-priority) application dirs.
fn canonical_score(entry: &DesktopEntry, dir_priority: usize) -> (i32, usize) {
    let visible = if entry.no_display { 0 } else { 1 };
    (visible, dir_priority)
}

#[derive(Debug, Clone, Default)]
pub struct DesktopAppIndex {
    apps: Vec<CanonicalDesktopApp>,
    by_key: HashMap<String, usize>,
}

impl DesktopAppIndex {
    /// Build an index from explicit application directories (each a dir
    /// containing `.desktop` files directly, or `<dir>/applications`).
    /// Earlier dirs have higher priority (user dir before system dirs).
    pub fn from_dirs(dirs: &[PathBuf]) -> Self {
        let mut entries: Vec<(DesktopEntry, usize)> = Vec::new();
        for (prio, dir) in dirs.iter().enumerate() {
            let app_dir = if dir.file_name().and_then(|n| n.to_str()) == Some("applications") {
                dir.clone()
            } else {
                dir.join("applications")
            };
            let Ok(read) = crate::fs_ops::read_dir(&app_dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
            paths.sort();
            for path in paths {
                if path.extension().and_then(|x| x.to_str()) != Some("desktop") {
                    continue;
                }
                let stem = match path.file_stem().and_then(|x| x.to_str()) {
                    Some(s) => s.to_string(),
                    None => continue,
                };
                if !crate::fs_ops::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 128 * 1024) {
                    continue;
                }
                let Ok(text) = crate::fs_ops::read_to_string(&path) else {
                    continue;
                };
                entries.push((parse_desktop_entry(&stem, &text), prio));
            }
        }
        Self::from_entries(entries)
    }

    pub fn from_entries(entries: Vec<(DesktopEntry, usize)>) -> Self {
        // Union-find over entries sharing StartupWMClass / Exec basename /
        // normalized Name / Name[zh_CN].
        let n = entries.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                let p = parent[x];
                parent[x] = parent[p];
                x = p;
            }
            x
        }
        fn union(parent: &mut [usize], a: usize, b: usize) {
            let (ra, rb) = (find(parent, a), find(parent, b));
            if ra != rb {
                parent[rb.max(ra)] = ra.min(rb);
            }
        }
        let key_of = |e: &DesktopEntry| -> Vec<String> {
            let mut keys = Vec::new();
            if let Some(v) = &e.startup_wm_class {
                if let Some(k) = normalize_app_key(v) { keys.push(k); }
            }
            if let Some(v) = &e.exec_basename {
                if let Some(k) = normalize_app_key(v) { keys.push(k); }
            }
            if let Some(v) = &e.display_name() {
                if let Some(k) = normalize_app_key(v) { keys.push(k); }
            }
            keys
        };
        let mut first_with_key: HashMap<String, usize> = HashMap::new();
        for (i, (entry, _)) in entries.iter().enumerate() {
            for key in key_of(entry) {
                match first_with_key.get(&key) {
                    Some(&j) => union(&mut parent, i, j),
                    None => {
                        first_with_key.insert(key, i);
                    }
                }
            }
        }
        let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..n {
            let root = find(&mut parent, i);
            clusters.entry(root).or_default().push(i);
        }
        let mut apps: Vec<CanonicalDesktopApp> = Vec::new();
        for (_, members) in clusters {
            // Canonical = best score (visible, earliest dir), stem tie-break.
            let mut sorted = members.clone();
            sorted.sort_by_key(|&i| {
                let (e, prio) = &entries[i];
                let (vis, p) = canonical_score(e, *prio);
                (std::cmp::Reverse(vis), p, e.stem.clone())
            });
            let canon_idx = sorted[0];
            let (canon, _) = &entries[canon_idx];
            let mut alias_keys: BTreeSet<String> = BTreeSet::new();
            for &i in &members {
                let e = &entries[i].0;
                for raw in [&e.stem, e.startup_wm_class.as_deref().unwrap_or(""), e.exec_basename.as_deref().unwrap_or(""), e.name.as_deref().unwrap_or(""), e.name_zh_cn.as_deref().unwrap_or(""), canon.stem.as_str()] {
                    if let Some(k) = normalize_app_key(raw) {
                        alias_keys.insert(k);
                    }
                }
            }
            let display = canon
                .display_name()
                .map(str::to_string)
                .unwrap_or_else(|| canon.stem.clone());
            // Pick a stable program-like identifier from the cluster. The
            // shortest normalized identifier (stems, StartupWMClass, Exec
            // basename) maps every source spelling to the same identity while
            // preferring the program name over reverse-DNS desktop stems and
            // long executable variants (e.g. `google-chrome` over
            // `com.google.Chrome` / `google-chrome-stable`, `code` over
            // `com.microsoft.VSCode`).
            let mut identifiers: Vec<(String, String)> = Vec::new();
            for &i in &members {
                let e = &entries[i].0;
                for raw in [
                    Some(e.stem.as_str()),
                    e.startup_wm_class.as_deref(),
                    e.exec_basename.as_deref(),
                ]
                .into_iter()
                .flatten()
                {
                    let raw = raw
                        .trim()
                        .trim_end_matches(".desktop")
                        .trim();
                    if raw.is_empty() {
                        continue;
                    }
                    let Some(key) = normalize_app_key(raw) else {
                        continue;
                    };
                    identifiers.push((key, raw.to_ascii_lowercase()));
                }
            }
            let program_id = identifiers
                .iter()
                .min_by(|(ka, va), (kb, vb)| {
                    ka.len()
                        .cmp(&kb.len())
                        .then_with(|| ka.cmp(kb))
                        .then_with(|| va.cmp(vb))
                })
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| canon.stem.to_ascii_lowercase());
            let icon = members
                .iter()
                .filter_map(|&i| entries[i].0.icon.clone())
                .next()
                .or_else(|| canon.icon.clone());
            // Prefer canonical member's icon; fall back to any member.
            let icon = canon.icon.clone().or(icon);
            apps.push(CanonicalDesktopApp {
                app_id: canon.stem.clone(),
                program_id,
                display_name: display,
                icon,
                alias_keys,
            });
        }
        apps.sort_by(|a, b| a.app_id.cmp(&b.app_id));
        let mut by_key: HashMap<String, usize> = HashMap::new();
        for (idx, app) in apps.iter().enumerate() {
            for key in &app.alias_keys {
                by_key.entry(key.clone()).or_insert(idx);
            }
            if let Some(k) = normalize_app_key(&app.app_id) {
                by_key.entry(k).or_insert(idx);
            }
            if let Some(k) = normalize_app_key(&app.icon.clone().unwrap_or_default()) {
                by_key.entry(k).or_insert(idx);
            }
            // Historical localized label for Chrome rows persisted before
            // the generic index existed. Even when the installed desktop
            // entry lacks `Name[zh_CN]`, the legacy Chinese display name must
            // still resolve to the same cluster for icon lookup/grouping.
            if matches!(
                normalize_app_key(&app.app_id).as_deref(),
                Some("googlechrome" | "comgooglechrome")
            ) {
                if let Some(k) = normalize_app_key("谷歌浏览器") {
                    by_key.entry(k).or_insert(idx);
                }
            }
        }
        Self { apps, by_key }
    }

    pub fn apps(&self) -> &[CanonicalDesktopApp] {
        &self.apps
    }

    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
    }

    /// Resolve any source spelling (`linux:<id>`, process name, desktop
    /// stem, WM class, English or zh_CN display name) to its canonical app.
    pub fn resolve(&self, raw: &str) -> Option<&CanonicalDesktopApp> {
        let key = normalize_app_key(raw)?;
        self.by_key.get(&key).map(|&i| &self.apps[i])
    }

    /// Canonical activity grouping key for `raw`, when the generic index
    /// knows the app. Returns the canonical app's normalized id so that
    /// every spelling of one app groups together regardless of display name.
    pub fn canonical_key(&self, raw: &str) -> Option<String> {
        let app = self.resolve(raw)?;
        normalize_app_key(&app.app_id)
    }

    /// Standard applications data directories in priority order:
    /// `XDG_DATA_HOME` (or `~/.local/share`), then `XDG_DATA_DIRS`
    /// (default `/usr/local/share:/usr/share`).
    pub fn default_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(home));
        } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(home).join(".local/share"));
        }
        let data_dirs = std::env::var_os("XDG_DATA_DIRS")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        for dir in std::env::split_paths(&data_dirs) {
            if dir.is_absolute() && !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        dirs
    }

    /// Process-wide cached index over the live system dirs. The cache is
    /// keyed by the resolved dir list so tests pointing
    /// `XDG_DATA_HOME`/`XDG_DATA_DIRS` at fixtures get a fresh index.
    /// The index is intentionally leaked (`Box::leak`) on rebuild: it is
    /// built once per distinct dir list and lives for the process, which
    /// keeps the returned `&'static` reference sound without unsafe code.
    pub fn load_default() -> &'static DesktopAppIndex {
        static CACHE: Mutex<Option<(Vec<PathBuf>, &'static DesktopAppIndex)>> = Mutex::new(None);
        let dirs = Self::default_dirs();
        let mut guard = CACHE.lock().unwrap_or_else(|p| p.into_inner());
        let hit = guard.as_ref().filter(|(cached, _)| *cached == dirs).map(|(_, idx)| *idx);
        if let Some(idx) = hit {
            return idx;
        }
        let leaked: &'static DesktopAppIndex = Box::leak(Box::new(Self::from_dirs(&dirs)));
        *guard = Some((dirs, leaked));
        leaked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_desktop(dir: &Path, file: &str, body: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(file), body).unwrap();
    }

    #[test]
    fn exec_basename_handles_paths_quotes_and_field_codes() {
        assert_eq!(exec_basename("/usr/bin/google-chrome-stable %U").as_deref(), Some("google-chrome-stable"));
        assert_eq!(exec_basename("code %F").as_deref(), Some("code"));
        assert_eq!(exec_basename("/usr/share/code/code %F").as_deref(), Some("code"));
        assert_eq!(exec_basename("env FOO=1 /usr/bin/foo --bar").as_deref(), Some("foo"));
        assert_eq!(exec_basename("\"/opt/my app/run\" %U").as_deref(), Some("run"));
        assert_eq!(exec_basename("").filter(|s| !s.is_empty()), None);
    }

    #[test]
    fn parse_ignores_desktop_actions() {
        let text = "[Desktop Entry]\nName=Google Chrome\nName[zh_CN]=谷歌浏览器\nIcon=google-chrome\nExec=/usr/bin/google-chrome-stable %U\nStartupWMClass=google-chrome\n[Desktop Action new-window]\nName=New Window\nExec=/usr/bin/google-chrome-stable\nIcon=wrong\n";
        let e = parse_desktop_entry("google-chrome", text);
        assert_eq!(e.name.as_deref(), Some("Google Chrome"));
        assert_eq!(e.name_zh_cn.as_deref(), Some("谷歌浏览器"));
        assert_eq!(e.icon.as_deref(), Some("google-chrome"));
        assert_eq!(e.exec_basename.as_deref(), Some("google-chrome-stable"));
        assert_eq!(e.startup_wm_class.as_deref(), Some("google-chrome"));
        assert_eq!(e.display_name(), Some("谷歌浏览器"));
    }

    #[test]
    fn chrome_spellings_cluster_to_one_canonical_app_with_icon() {
        let base = std::env::temp_dir().join(format!("openless-desktop-apps-{}", std::process::id()));
        let usr = base.join("usr").join("applications");
        let _ = std::fs::remove_dir_all(&base);
        write_desktop(&usr, "google-chrome.desktop",
            "[Desktop Entry]\nName=Google Chrome\nName[zh_CN]=谷歌浏览器\nIcon=google-chrome\nExec=/usr/bin/google-chrome-stable %U\nStartupWMClass=google-chrome\n");
        write_desktop(&usr, "com.google.Chrome.desktop",
            "[Desktop Entry]\nName=Google Chrome\nName[zh_CN]=谷歌浏览器\nIcon=google-chrome\nExec=/usr/bin/google-chrome-stable %U\nStartupWMClass=google-chrome\nNoDisplay=true\n");
        write_desktop(&usr, "chromium.desktop",
            "[Desktop Entry]\nName=Chromium\nIcon=chromium\nExec=/usr/bin/chromium %U\nStartupWMClass=chromium\n");
        let index = DesktopAppIndex::from_dirs(&[base.join("usr")]);
        let _ = std::fs::remove_dir_all(&base);
        for raw in ["google-chrome", "Google-chrome", "Google Chrome", "谷歌浏览器", "linux:google-chrome", "com.google.Chrome", "google-chrome-stable", "linux:com.google.Chrome.desktop"] {
            let app = index.resolve(raw).unwrap_or_else(|| panic!("{raw} must resolve"));
            assert_eq!(app.app_id, "google-chrome", "{raw} canonical id");
            assert_eq!(app.display_name, "谷歌浏览器", "{raw} display");
            assert_eq!(app.icon.as_deref(), Some("google-chrome"));
        }
        // Chromium is a different app and must not merge into Chrome.
        let chromium = index.resolve("chromium").unwrap();
        assert_eq!(chromium.app_id, "chromium");
        assert_ne!(chromium.app_id, "google-chrome");
        assert!(index.resolve("no-such-app-xyz").is_none());
    }

    #[test]
    fn unknown_apps_do_not_resolve_in_empty_index() {
        let index = DesktopAppIndex::default();
        assert!(index.is_empty());
        assert!(index.resolve("google-chrome").is_none());
        assert!(index.canonical_key("anything").is_none());
    }
}
