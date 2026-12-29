use gpui::SharedString;

pub const LANGUAGES: &[(&str, &str)] = &[
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("en", "English"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
];

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

pub fn resolve(language: &str) -> &'static str {
    let lang = language.to_ascii_lowercase().replace('_', "-");
    if lang.starts_with("zh") {
        if ["hant", "-tw", "-mo", "-hk"]
            .iter()
            .any(|part| lang.contains(part))
        {
            "zh-TW"
        } else {
            "zh-CN"
        }
    } else {
        let primary = lang.split('-').next().unwrap_or_default();
        LANGUAGES
            .iter()
            .find(|(id, _)| *id == primary)
            .map_or("en", |entry| entry.0)
    }
}

#[derive(Clone, Copy)]
pub struct Language {
    pub code: &'static str,
    column: usize,
}

impl Language {
    pub fn new(preference: &str) -> Self {
        let code = if preference == "system" {
            resolve(&super::system_language())
        } else {
            resolve(preference)
        };
        Self {
            code,
            column: CODES.iter().position(|id| *id == code).unwrap_or(0),
        }
    }
    pub fn find(&self, key: &str) -> Option<SharedString> {
        let index = MESSAGES.binary_search_by_key(&key, |row| row.0).ok()?;
        Some(MESSAGES[index].1[self.column].into())
    }
    pub fn t(&self, key: &str) -> SharedString {
        self.find(key).unwrap_or_else(|| {
            log::warn!("Missing UI string {key}");
            SharedString::from(key.to_owned())
        })
    }
    pub fn fmt(&self, key: &str, params: &[(&str, String)]) -> SharedString {
        let plural = params
            .iter()
            .find(|(k, _)| *k == "count")
            .and_then(|(_, count)| {
                let suffix = if count == "1" || (self.code == "fr" && count == "0") {
                    "one"
                } else {
                    "other"
                };
                self.find(&format!("{key}_{suffix}"))
            });
        let mut text = plural.unwrap_or_else(|| self.t(key)).to_string();
        for (name, value) in params {
            text = text.replace(&format!("{{{{{name}}}}}"), value);
        }
        text.into()
    }
    pub fn count(&self, key: &str, n: impl ToString) -> SharedString {
        self.fmt(key, &[("count", n.to_string())])
    }
    pub fn number(&self, n: impl ToString) -> String {
        let s = n.to_string();
        let separator = match self.code {
            "de" | "es" => '.',
            "fr" => '\u{202f}',
            _ => ',',
        };
        if s.len() <= 3 || self.code == "es" && s.len() == 4 {
            return s;
        }
        let mut output = String::with_capacity(s.len() + 3);
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i).is_multiple_of(3) {
                output.push(separator);
            }
            output.push(c);
        }
        output
    }
    pub fn decimal(&self, x: f64) -> String {
        let value = format!("{x:.1}");
        if matches!(self.code, "de" | "fr" | "es") {
            value.replace('.', ",")
        } else {
            value
        }
    }
    pub fn elapsed_time(&self, ms: u64) -> SharedString {
        if ms < 60000 {
            self.duration(ms)
        } else {
            format!("{}:{:02}", ms / 60000, (ms / 1000) % 60).into()
        }
    }
    pub fn duration(&self, ms: u64) -> SharedString {
        if ms == 0 {
            return "—".into();
        }
        let (unit, scale) = if ms >= 60_000 {
            ("common.durationMinutes", 60_000.)
        } else {
            ("common.durationSeconds", 1_000.)
        };
        self.fmt(unit, &[("value", self.decimal(ms as f64 / scale))])
            .replace(' ', "\u{00a0}")
            .into()
    }
    pub fn mode(&self, mode: openless_core::PolishMode) -> SharedString {
        use openless_core::PolishMode::*;
        self.t(match mode {
            Raw => "style.modes.raw.name",
            Light => "style.modes.light.name",
            Structured => "style.modes.structured.name",
            Formal => "style.modes.formal.name",
        })
    }
}

impl Language {
    pub fn shortcut_parts(&self, binding: &openless_core::ShortcutBinding) -> Vec<String> {
        if binding.is_unassigned() {
            return vec![];
        }
        let mac = cfg!(target_os = "macos");
        let system = if mac {
            "⌘"
        } else if cfg!(windows) {
            "Win"
        } else {
            "Super"
        };
        let mut parts = Vec::new();
        let primary = binding.primary.trim().to_ascii_lowercase();
        let mut primary_label = None;
        let order = [
            (
                "cmd",
                system,
                &["cmd", "command", "win", "meta", "super"][..],
            ),
            (
                "ctrl",
                if mac { "⌃" } else { "Ctrl" },
                &["ctrl", "control"][..],
            ),
            (
                "alt",
                if mac { "⌥" } else { "Alt" },
                &["alt", "option", "opt"][..],
            ),
            ("shift", if mac { "⇧" } else { "Shift" }, &["shift"][..]),
        ];
        for (_, name, aliases) in order {
            for side in ["left", "right", ""] {
                let is_modifier = binding.modifiers.iter().any(|m| {
                    let (tag, suffix) = m.split_once('-').unwrap_or((m, ""));
                    suffix.eq_ignore_ascii_case(side)
                        && aliases.iter().any(|a| a.eq_ignore_ascii_case(tag))
                });
                let standalone = aliases
                    .iter()
                    .any(|alias| primary.strip_prefix(side) == Some(*alias));
                if !is_modifier && !standalone {
                    continue;
                }
                let tag = if side.is_empty() {
                    name.to_string()
                } else {
                    format!(
                        "{} {name}",
                        self.t(if side == "left" {
                            "desktop.left"
                        } else {
                            "desktop.right"
                        })
                    )
                };
                if is_modifier {
                    parts.push(tag.clone())
                }
                if standalone {
                    primary_label = Some(tag)
                }
            }
        }
        if !openless_core::is_modifier_chord_binding(binding) {
            let name = primary_label.unwrap_or_else(|| match primary.as_str() {
                "fn" => "Fn".into(),
                "mediaplaypause" => "⏯ Media".into(),
                "macdictationkey" => self.t("macDictationKey.label").to_string(),
                "arrowup" | "up" => "↑".into(),
                "arrowdown" | "down" => "↓".into(),
                "arrowleft" | "left" => "←".into(),
                "arrowright" | "right" => "→".into(),
                "space" if mac => "␣".into(),
                "enter" | "return" if mac => "↩".into(),
                "tab" if mac => "⇥".into(),
                "escape" | "esc" if mac => "⎋".into(),
                "backspace" if mac => "⌫".into(),
                "delete" | "del" if mac => "⌦".into(),
                key if key.len() == 1 => key.to_ascii_uppercase(),
                _ => binding.primary.clone(),
            });
            parts.push(name);
        }
        parts
    }

    pub fn shortcut(&self, binding: &openless_core::ShortcutBinding) -> String {
        let parts = self.shortcut_parts(binding);
        if parts.is_empty() {
            return self.t("uiRefinement.unassigned").to_string();
        }
        let mac = cfg!(target_os = "macos");
        let sided = parts.iter().any(|part| {
            part.starts_with(self.t("desktop.left").as_ref())
                || part.starts_with(self.t("desktop.right").as_ref())
        });
        parts.join(if mac && !sided {
            ""
        } else if sided {
            " + "
        } else {
            "+"
        })
    }
}

#[test]
fn elapsed_time_uses_localized_seconds_and_stable_minute_boundaries() {
    for (code, _) in LANGUAGES {
        let language = Language::new(code);
        assert_eq!(language.elapsed_time(0), language.duration(0));
        assert_eq!(language.elapsed_time(15_400), language.duration(15_400));
        assert_eq!(language.elapsed_time(60_000).as_ref(), "1:00");
        assert_eq!(language.elapsed_time(3_605_000).as_ref(), "60:05");
    }
}

#[test]
fn sync_recovery_is_available_in_every_language() {
    for (code, _) in LANGUAGES {
        let language = Language::new(code);
        for key in ["desktopGuide.restoreFromCloud", "vaultSync.recover"] {
            assert!(
                language
                    .find(key)
                    .is_some_and(|text| !text.trim().is_empty()),
                "{code}: {key}"
            );
        }
    }
    assert!(
        !MESSAGES
            .iter()
            .any(|(key, _)| key.starts_with("cloudSync."))
    );
}
