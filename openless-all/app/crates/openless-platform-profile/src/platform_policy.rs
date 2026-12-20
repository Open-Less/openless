//! Legacy native identity and settings policy, owned by Host assembly.
use openless_core::{
    app_catalog::CatalogClient,
    app_style_routing::InputApp,
    input_scene::{ApplicationCategory, ApplicationRule, BrowserFamily, OutputPolicy},
    platform_policy::PlatformPolicy,
    settings::WindowsKeyboardRuntimeTarget,
    shared_types::{MacosNewlineMode, UserPreferences, WindowsInsertionMode},
};

const TERMINAL_BUNDLE_PREFIXES: &[&str] = &[
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "dev.warp.warp",
    "com.github.wez.wezterm",
    "io.alacritty",
    "org.alacritty",
    "net.kovidgoyal.kitty",
    "co.zeit.hyper",
    "org.tabby",
    "com.tabby",
    "com.mitchellh.ghostty",
];

pub struct HostPlatformPolicy;
impl PlatformPolicy for HostPlatformPolicy {
    fn application_rules(&self) -> &'static [ApplicationRule] {
        APPLICATION_RULES
    }
    fn recognize(&self, app: &InputApp) -> Option<&'static ApplicationRule> {
        recognize(app)
    }
    fn catalog_matches(&self, client: &CatalogClient, app: &InputApp) -> bool {
        let ids = &client.identifiers;
        if let Some(program) = app.id.strip_prefix("linux:") {
            return ids.linux_program_names.iter().any(|id| id == program)
                || ids
                    .linux_desktop_ids
                    .iter()
                    .any(|id| id == program.strip_suffix(".desktop").unwrap_or(program));
        }
        if let Some(bundle) = app.macos_bundle_id() {
            return ids
                .macos_bundle_ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(bundle))
                || (ids.macos_bundle_prefixes.iter().any(|prefix| {
                    bundle
                        .to_ascii_lowercase()
                        .starts_with(&prefix.to_ascii_lowercase())
                }) && ids
                    .installed_web_app_names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&app.name)));
        }
        app.id.starts_with("windows:")
            && ids
                .windows_executable_stems
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&app.name))
    }
    fn insertion_newline(
        &self,
        configured: MacosNewlineMode,
        front_app: Option<&str>,
    ) -> MacosNewlineMode {
        resolve_macos_newline_mode(configured, front_app)
    }
    fn keyboard_target(&self, preferences: &UserPreferences) -> WindowsKeyboardRuntimeTarget {
        keyboard_target(preferences)
    }
}

fn keyboard_target(preferences: &UserPreferences) -> WindowsKeyboardRuntimeTarget {
    WindowsKeyboardRuntimeTarget {
        openless_language_profile_enabled: !matches!(
            preferences.windows_insertion_mode,
            WindowsInsertionMode::SendInput | WindowsInsertionMode::Paste
        ) || preferences.windows_show_openless_in_keyboard_list,
    }
}

fn resolve_macos_newline_mode(
    configured: MacosNewlineMode,
    front_app: Option<&str>,
) -> MacosNewlineMode {
    if configured != MacosNewlineMode::Auto {
        return configured;
    }
    let front = front_app.map(|label| openless_core::shared_types::split_front_app_label(label, true));
    let identity = front
        .as_ref()
        .and_then(|front| front.bundle_id.as_deref().or(front.name.as_deref()));
    if identity.is_some_and(|value| {
        let value = value.to_ascii_lowercase();
        TERMINAL_BUNDLE_PREFIXES
            .iter()
            .any(|prefix| value.starts_with(prefix))
    }) {
        MacosNewlineMode::LineFeed
    } else {
        MacosNewlineMode::ShiftReturn
    }
}
macro_rules! rule {
    ($id:literal, $name:literal, $category:ident, $purpose:literal,
     $policy:ident, $browser:expr, [$($bundle:literal),*], [$($exe:literal),*],
     [$($alias:literal),*], [$($word:literal),*]) => {
        ApplicationRule {
            id: $id, name: $name, category: ApplicationCategory::$category,
            purpose: $purpose, output_policy: OutputPolicy::$policy,
            browser: $browser, macos_bundle_ids: &[$($bundle),*],
            windows_executable_stems: &[$($exe),*], aliases: &[$($alias),*],
            matching_words: &[$($word),*],
        }
    };
}

/// Exact OS identity rules for recognized applications.
pub const APPLICATION_RULES: &[ApplicationRule] = &[
    rule!(
        "cursor",
        "Cursor",
        CodingAgent,
        "编辑代码并向编程 Agent 描述开发任务",
        CodingAgentInstruction,
        None,
        ["com.todesktop.230313mzl4w4u92"],
        ["cursor"],
        ["Cursor Editor"],
        ["代码", "Agent", "编程"]
    ),
    rule!(
        "orca",
        "Orca",
        CodingAgent,
        "向编程 Agent 描述、协作和验收开发任务",
        CodingAgentInstruction,
        None,
        ["com.stablyai.orca"],
        ["orca"],
        ["Orca IDE"],
        ["代码", "Agent", "工作区"]
    ),
    rule!(
        "vscode",
        "Visual Studio Code",
        CodeEditor,
        "编辑代码和技术文本",
        SelectedStyle,
        None,
        ["com.microsoft.VSCode"],
        ["code"],
        ["VS Code", "VSCode"],
        ["代码", "编辑器"]
    ),
    rule!(
        "safari",
        "Safari",
        Browser,
        "在浏览器网页或浏览器控件内输入",
        SelectedStyle,
        Some(BrowserFamily::Safari),
        ["com.apple.Safari"],
        [],
        [],
        ["网页", "浏览器"]
    ),
    rule!(
        "chrome",
        "Google Chrome",
        Browser,
        "在浏览器网页或浏览器控件内输入",
        SelectedStyle,
        Some(BrowserFamily::Chromium),
        [
            "com.google.Chrome",
            "com.google.Chrome.canary",
            "org.chromium.Chromium"
        ],
        ["chrome", "chromium"],
        ["Chrome", "Chromium"],
        ["网页", "浏览器"]
    ),
    rule!(
        "edge",
        "Microsoft Edge",
        Browser,
        "在浏览器网页或浏览器控件内输入",
        SelectedStyle,
        Some(BrowserFamily::Chromium),
        ["com.microsoft.edgemac"],
        ["msedge"],
        ["Edge"],
        ["网页", "浏览器"]
    ),
    rule!(
        "ego-lite",
        "ego lite",
        Browser,
        "在浏览器网页或浏览器控件内输入",
        SelectedStyle,
        Some(BrowserFamily::Ego),
        ["com.citrolabs.ego.lite"],
        [],
        ["ego", "ego-lite"],
        ["网页", "浏览器"]
    ),
    rule!(
        "dia",
        "Dia",
        Browser,
        "在浏览器网页或浏览器控件内输入",
        SelectedStyle,
        Some(BrowserFamily::Dia),
        ["company.thebrowser.dia"],
        [],
        ["Dia Browser"],
        ["网页", "浏览器"]
    ),
    rule!(
        "chatgpt",
        "ChatGPT",
        Chat,
        "对话；仅在公开控件结构证实后提供内嵌网页场景",
        SelectedStyle,
        Some(BrowserFamily::ChatGptEmbedded),
        ["com.openai.chat"],
        [],
        ["Chat GPT"],
        ["对话"]
    ),
    rule!(
        "wechat",
        "WeChat",
        Chat,
        "聊天和消息输入",
        SelectedStyle,
        None,
        ["com.tencent.xinWeChat"],
        ["wechat", "weixin"],
        ["微信", "Weixin"],
        ["消息"]
    ),
    rule!(
        "mail",
        "Mail",
        Email,
        "撰写邮件",
        SelectedStyle,
        None,
        ["com.apple.mail"],
        [],
        ["Apple Mail", "邮件"],
        ["邮件"]
    ),
    rule!(
        "notes",
        "Notes",
        Writing,
        "记录笔记和撰写文本",
        SelectedStyle,
        None,
        ["com.apple.Notes"],
        [],
        ["Apple Notes", "备忘录"],
        ["笔记"]
    ),
];

/// Match an application by exact bundle or executable identity.
pub fn recognize(app: &InputApp) -> Option<&'static ApplicationRule> {
    if let Some(bundle) = app.macos_bundle_id() {
        return APPLICATION_RULES.iter().find(|rule| {
            rule.macos_bundle_ids
                .iter()
                .any(|known| known.eq_ignore_ascii_case(bundle))
        });
    }
    let _path_key = app.id.strip_prefix("windows:")?;
    let stem = &app.name;
    APPLICATION_RULES.iter().find(|rule| {
        rule.windows_executable_stems
            .iter()
            .any(|known| known.eq_ignore_ascii_case(stem))
    })
}

#[allow(dead_code)]
pub fn install() {
    let _ = openless_core::platform_policy::install(std::sync::Arc::new(HostPlatformPolicy));
}
