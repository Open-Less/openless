use super::*;
use openless_desktop_ui_kit::{Messages, Theme};
#[cfg(target_os = "macos")]
use openless_desktop_views::CalendarYear;
use openless_desktop_views::{ADDITIONAL_MESSAGES, DateFormat, Environment, Resources};
use openless_dictation_contract::Shortcut;
use openless_domain_lifecycle::Platform;
use openless_knowledge_contract::*;
use serde_json::Value;
#[cfg(target_os = "macos")]
use std::{collections::HashMap, sync::Mutex};

pub fn defaults() -> Preferences {
    os::PLATFORM.default_preferences(LanguageTag(
        Messages::new(&os::language(), ADDITIONAL_MESSAGES)
            .locale()
            .into(),
    ))
}

pub fn catalog(platform: Platform) -> Result<LibraryCatalog> {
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
        let field = match platform {
            Platform::MacOs => "macosBundleIds",
            Platform::Windows => "windowsExecutableStems",
            Platform::Linux => "linuxExecutableStems",
        };
        let ids = row["identifiers"][field]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        let linux_id = (platform == Platform::Linux
            && row["platforms"]
                .as_array()
                .is_some_and(|list| list.iter().any(|target| target == "linux")))
        .then(|| row["id"].as_str())
        .flatten();
        for id in ids.chain(linux_id) {
            applications.push(CatalogApplication {
                application: ApplicationId(if platform == Platform::Windows {
                    format!("{id}.exe")
                } else {
                    id.into()
                }),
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
#[cfg(target_os = "macos")]
pub fn applications() -> Vec<(ApplicationId, String)> {
    let mut apps = os::applications()
        .into_iter()
        .map(|(id, name)| (ApplicationId(id), name))
        .collect::<Vec<_>>();
    apps.sort_by(|a, b| a.1.cmp(&b.1));
    apps
}
pub fn environment(directories: &Arc<ApprovedDirectories>) -> Environment {
    let now = os::DeviceClock.wall_time();
    let resources = Arc::new(Catalog::new(directories, &os::language()));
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
        #[cfg(target_os = "macos")]
        applications: applications(),
        #[cfg(not(target_os = "macos"))]
        applications: Vec::new(),
        platform: os::VIEW_PLATFORM,
        #[cfg(target_os = "macos")]
        system_theme: if os::dark() {
            Theme::Dark
        } else {
            Theme::Light
        },
        #[cfg(not(target_os = "macos"))]
        system_theme: Theme::Light,
        reduce_motion: reduce_motion(),
        width: 1060.,
        height: 740.,
        version: VERSION.into(),
    }
}

pub fn reduce_motion() -> bool {
    #[cfg(target_os = "macos")]
    {
        os::reduce_motion()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub struct Catalog {
    messages: Messages,
    directories: Arc<ApprovedDirectories>,
    #[cfg(target_os = "macos")]
    icons: Mutex<HashMap<String, Option<Arc<[u8]>>>>,
}
impl Catalog {
    pub fn new(directories: &Arc<ApprovedDirectories>, locale: &str) -> Self {
        Self {
            messages: Messages::new(locale, ADDITIONAL_MESSAGES),
            directories: directories.clone(),
            #[cfg(target_os = "macos")]
            icons: Mutex::default(),
        }
    }
}
impl Resources for Catalog {
    fn noise_filter_available(&self, algorithm: dictation::NoiseAlgorithm) -> bool {
        Capture::supports_noise_filter(algorithm)
    }
    #[cfg(target_os = "macos")]
    fn scoped_app_access(&self) -> bool {
        os::Accessibility::scoped_app_access()
    }
    fn default_shortcut(&self, action: HotkeyAction) -> Option<Shortcut> {
        os::PLATFORM
            .default_shortcuts()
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
        Some(self.directories.location(id)?.display().to_string())
    }
    #[cfg(target_os = "macos")]
    fn application_icon(&self, id: &str) -> Option<Arc<[u8]>> {
        let id = id.strip_prefix("macos:").unwrap_or(id);
        self.icons
            .lock()
            .ok()?
            .entry(id.into())
            .or_insert_with(|| os::application_icon(id).map(Arc::from))
            .clone()
    }
    #[cfg(target_os = "macos")]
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
    #[cfg(target_os = "macos")]
    fn month_day(&self, when: WallTimestamp) -> String {
        os::timestamp(when, self.messages.locale(), "MMMd")
    }
    #[cfg(target_os = "macos")]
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
