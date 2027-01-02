use super::*;
use openless_desktop_ui_kit::{Messages, Theme};
use openless_desktop_views::{
    ADDITIONAL_MESSAGES, CalendarYear, DateFormat, Environment, Resources,
};
use openless_dictation_contract::{Gesture, Key, Shortcut, Side};
use openless_knowledge_contract::*;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Mutex, RwLock},
};

pub const DISCLOSURE: Revision = Revision(1);

fn shortcuts() -> Vec<(HotkeyAction, Shortcut)> {
    [
        (HotkeyAction::Dictation, Key::Named("Fn".into())),
        (HotkeyAction::SkipAutoStyle, Key::Alt(Side::Left)),
    ]
    .into_iter()
    .map(|(action, key)| {
        (
            action,
            Shortcut {
                chord: vec![key],
                gesture: Gesture::Toggle,
            },
        )
    })
    .collect()
}
pub fn defaults() -> Preferences {
    let mut capture = CaptureSettings {
        shortcuts: shortcuts(),
        ..Default::default()
    };
    capture.insertion.at_cursor = true;
    Preferences {
        capture,
        desktop: DesktopSettings::default(),
        appearance: Appearance::System,
        language: LanguageTag(
            Messages::new(&os::language(), ADDITIONAL_MESSAGES)
                .locale()
                .into(),
        ),
        launch_at_login: false,
        voice_activation: false,
        translation_language: None,
        onboarding: Onboarding::Welcome,
    }
}

pub fn catalog() -> Result<LibraryCatalog> {
    let styles: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../shared/assets/desktop/builtin-styles.json"
    ))
    .map_err(|_| "style catalog")?;
    let style = |id: &str| -> Result<StyleBundle> {
        let row = styles
            .iter()
            .find(|s| s["id"] == id)
            .ok_or("built-in style")?;
        let mut metadata: StyleMetadata =
            serde_json::from_value(row.clone()).map_err(|_| "style metadata")?;
        let mut examples = Vec::new();
        for item in row["examples"].as_array().ok_or("style examples")? {
            metadata
                .example_titles
                .push(item["title"].as_str().map(str::to_owned));
            examples.push(StyleExample {
                input: item["input"].as_str().ok_or("example input")?.into(),
                output: item["output"].as_str().ok_or("example output")?.into(),
            });
        }
        Ok(StyleBundle {
            document: StyleDocument {
                name: row["name"].as_str().ok_or("style name")?.into(),
                description: row["description"].as_str().unwrap_or_default().into(),
                instruction: row["prompt"].as_str().ok_or("style prompt")?.into(),
                selection_prompt: metadata.voice_edit_prompt.clone(),
                examples,
                output_language: None,
            },
            metadata,
        })
    };
    let apps: Value = serde_json::from_str(include_str!(
        "../../../../shared/assets/desktop/app-catalog.json"
    ))
    .map_err(|_| "application catalog")?;
    let mut applications = Vec::new();
    for row in apps["clients"].as_array().ok_or("application entries")? {
        for id in row["identifiers"]["macosBundleIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            applications.push(CatalogApplication {
                application: ApplicationId(id.into()),
                catalog_id: row["id"].as_str().ok_or("catalog identity")?.into(),
                category: row["category"]
                    .as_str()
                    .ok_or("application category")?
                    .into(),
            })
        }
    }
    Ok(LibraryCatalog {
        raw: style("builtin.raw")?,
        light: style("builtin.light")?,
        structured: style("builtin.structured")?,
        formal: style("builtin.formal")?,
        intent: style("openless.intent-reconstruction")?,
        applications,
    })
}

pub fn days(now: WallTimestamp) -> Vec<history::TimeRange> {
    os::days(now, 366)
        .windows(2)
        .map(|p| history::TimeRange {
            start_inclusive: WallTimestamp(p[0]),
            end_exclusive: WallTimestamp(p[1]),
        })
        .collect()
}
pub fn applications() -> Vec<(ApplicationId, String)> {
    let mut apps = os::applications()
        .into_iter()
        .map(|(id, name)| (ApplicationId(id), name))
        .collect::<Vec<_>>();
    apps.sort_by(|a, b| a.1.cmp(&b.1));
    apps
}
pub fn environment(profile: &Profile) -> Environment {
    let now = os::DeviceClock.wall_time();
    let resources = Arc::new(Catalog::new(profile, &os::language()));
    let languages: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../shared/contract/language-catalog.json"
    ))
    .expect("verified language catalog");
    let languages = languages
        .into_iter()
        .filter_map(|row| {
            let code = row["code"].as_str()?;
            Some((
                LanguageTag(code.into()),
                resources
                    .messages
                    .language(code)
                    .or_else(|| row["nativeName"].as_str())?
                    .into(),
            ))
        })
        .collect();
    Environment {
        resources,
        now,
        uptime: os::DeviceClock.monotonic(),
        days: days(now),
        languages,
        applications: applications(),
        platform: openless_desktop_views::Platform::MacOS,
        system_theme: if os::dark() {
            Theme::Dark
        } else {
            Theme::Light
        },
        reduce_motion: os::reduce_motion(),
        width: 1060.,
        height: 740.,
        version: VERSION.into(),
    }
}

pub struct Catalog {
    messages: Messages,
    locations: Arc<RwLock<BTreeMap<u64, PathBuf>>>,
    icons: Mutex<HashMap<String, Option<Arc<[u8]>>>>,
}
impl Catalog {
    pub fn new(profile: &Profile, locale: &str) -> Self {
        Self {
            messages: Messages::new(locale, ADDITIONAL_MESSAGES),
            locations: profile.locations.clone(),
            icons: Mutex::default(),
        }
    }
}
impl Resources for Catalog {
    fn noise_filter_available(&self, algorithm: dictation::NoiseAlgorithm) -> bool {
        os::Capture::supports_noise_filter(algorithm)
    }
    fn scoped_app_access(&self) -> bool {
        os::Accessibility::scoped_app_access()
    }
    fn default_shortcut(&self, action: HotkeyAction) -> Option<Shortcut> {
        shortcuts()
            .into_iter()
            .find_map(|(a, s)| (a == action).then_some(s))
    }
    fn interface_languages(&self) -> Option<Vec<(LanguageTag, String)>> {
        Some(
            [
                ("en", "English"),
                ("zh-CN", "简体中文"),
                ("zh-TW", "繁體中文"),
                ("ja", "日本語"),
                ("ko", "한국어"),
                ("de", "Deutsch"),
                ("es", "Español"),
                ("fr", "Français"),
            ]
            .into_iter()
            .map(|(id, name)| (LanguageTag(id.into()), name.into()))
            .collect(),
        )
    }
    fn location_label(&self, id: LocationId) -> Option<String> {
        Some(
            self.locations
                .read()
                .ok()?
                .get(&id.0)?
                .display()
                .to_string(),
        )
    }
    fn application_icon(&self, id: &str) -> Option<Arc<[u8]>> {
        let id = id.strip_prefix("macos:").unwrap_or(id);
        self.icons
            .lock()
            .ok()?
            .entry(id.into())
            .or_insert_with(|| os::application_icon(id).map(Arc::from))
            .clone()
    }
    fn calendar_year(&self, now: WallTimestamp) -> Option<CalendarYear> {
        let (start, first_weekday, day_count) = os::year(now);
        let locale = self.messages.locale();
        Some(CalendarYear {
            title: os::timestamp(now, locale, "y"),
            first_day: WallTimestamp(start),
            first_weekday,
            day_count,
            months: std::array::from_fn(|i| {
                os::timestamp(
                    WallTimestamp(start + (15 + 30 * i as i64) * 86_400_000),
                    locale,
                    "MMM",
                )
            }),
        })
    }
    fn month_day(&self, when: WallTimestamp) -> String {
        os::timestamp(when, self.messages.locale(), "MMMd")
    }
    fn decimal(&self, v: f64) -> String {
        os::decimal(v, self.messages.locale())
    }
    fn category_name(&self, id: &str) -> Option<String> {
        self.messages.category(id).map(str::to_owned)
    }
    fn message(&self, key: &str, args: &[(&str, String)]) -> String {
        self.messages.message(key, args)
    }
    fn timestamp(&self, value: WallTimestamp, format: DateFormat) -> String {
        use DateFormat::*;
        os::timestamp(
            value,
            self.messages.locale(),
            match format {
                Month => "MMM",
                Weekday => "EEE",
                DayOfMonth => "d",
                Day => "yMMMd",
                Time => "jm",
                DateTime => "yMMMdjm",
            },
        )
    }
}
