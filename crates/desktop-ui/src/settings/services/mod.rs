mod account;
mod editor;
mod form;
mod list;
mod removal;

use crate::{
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{
    AuthRequirement, ChannelKind as Kind, ChannelSummary, OpenLessBackend,
    ProviderDescriptor as Descriptor, ProviderKind as Provider, ProviderRequest, SecretValue,
    credential_accounts::credential_key,
    provider_rules,
    shared_types::{PipelineMode, effective_pipeline_mode},
};
use std::{collections::HashSet, sync::LazyLock};

static LLM: LazyLock<Vec<Descriptor>> =
    LazyLock::new(|| provider_rules::provider_descriptors(Provider::Llm));
static ASR: LazyLock<Vec<Descriptor>> =
    LazyLock::new(|| provider_rules::provider_descriptors(Provider::Asr));
static OMNI: LazyLock<Vec<Descriptor>> =
    LazyLock::new(|| provider_rules::provider_descriptors(Provider::Omni));

fn provider(kind: Kind) -> Provider {
    match kind {
        Kind::Asr => Provider::Asr,
        Kind::Llm => Provider::Llm,
    }
}
fn descriptors(kind: Provider) -> &'static [Descriptor] {
    match kind {
        Provider::Asr => &ASR,
        Provider::Llm => &LLM,
        Provider::Omni => &OMNI,
    }
}
fn descriptor(kind: Provider, id: &str) -> Option<&'static Descriptor> {
    descriptors(kind)
        .iter()
        .find(|item| item.provider_type.as_str() == id)
}
fn retired(id: &str) -> bool {
    cfg!(target_os = "macos")
        && matches!(
            id,
            "local-qwen3" | "local-qwen3-mlx" | "local-qwen3-c" | "local-whisper" | "apple-whisper"
        )
}
fn selectable(id: &str) -> bool {
    if id.starts_with("experimental-") || retired(id) {
        return false;
    }
    match id {
        "local-qwen3-mlx"
        | "local-qwen3-c"
        | "local-qwen3"
        | "local-whisper"
        | "bailian-qwen3-realtime"
        | "bailian-fun-asr-flash" => false,
        "apple-speech" => cfg!(target_os = "macos"),
        "foundry-local-whisper" => cfg!(windows),
        "sherpa-onnx-local" => !cfg!(target_os = "macos"),
        _ => true,
    }
}
#[derive(Default)]
struct Directory {
    asr: Vec<list::Channel>,
    llm: Vec<list::Channel>,
}
impl Directory {
    fn active_id(&self, kind: Kind) -> Option<&str> {
        openless_core::credentials::first_enabled_channel(
            self.rows(kind).iter().map(|row| &row.value),
        )
        .map(|channel| channel.id.as_str())
    }

    fn rows_mut(&mut self, kind: Kind) -> &mut Vec<list::Channel> {
        if kind == Kind::Llm {
            &mut self.llm
        } else {
            &mut self.asr
        }
    }

    fn rows(&self, kind: Kind) -> &[list::Channel] {
        if kind == Kind::Llm {
            &self.llm
        } else {
            &self.asr
        }
    }
}
#[derive(Default)]
pub(crate) struct Services {
    directory: Directory,
    loaded: bool,
    loading: bool,
    again: bool,
    problem: Option<String>,
    verifying: HashSet<(Kind, String)>,
    mutating: bool,
    collapsing: Option<(Kind, String)>,
    failover: bool,
    editor: Option<editor::Editor>,
    opening: bool,
    opening_channel: Option<bool>,
    generation: u64,
    suite: bool,
}
#[derive(Clone, Debug)]
pub(crate) enum Next {
    List,
    Page(Page),
    Section(&'static str, &'static str),
    Pipeline(PipelineMode),
    Provider(String),
    Test,
    Models,
    Account(&'static str, Option<String>),
    Quit,
}

async fn read(
    core: &OpenLessBackend,
    id: Option<&str>,
    account: &str,
) -> anyhow::Result<Option<SecretValue>> {
    Ok(core
        .read_credential(credential_key(account, id.map(str::to_owned))?)
        .await?)
}
async fn write(
    core: &OpenLessBackend,
    id: Option<&str>,
    account: &str,
    value: String,
) -> anyhow::Result<()> {
    let key = credential_key(account, id.map(str::to_owned))?;
    if value.trim().is_empty() {
        core.remove_credential(key).await?;
    } else {
        core.set_credential(key, SecretValue::new(value)).await?;
    }
    Ok(())
}
impl Workspace {
    pub(crate) fn channel_editor_ready(&self) -> bool {
        self.settings.services.editor.is_some()
    }
    pub(crate) fn add_service_channel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.settings.services.editor.is_some()
            || self.settings.services.opening_channel.is_some()
        {
            return false;
        }
        match self.settings.sub {
            "llm" => self.new_channel(Kind::Llm, cx),
            "asr" => self.new_channel(Kind::Asr, cx),
            _ => return false,
        }
        true
    }
    fn provider_label(&self, kind: Provider, id: &str) -> SharedString {
        descriptor(kind, id)
            .and_then(|d| {
                self.lang
                    .find(&format!("settings.providers.presets.{}", d.label_key))
            })
            .unwrap_or_else(|| id.to_owned().into())
    }
    fn pipeline(&self) -> PipelineMode {
        effective_pipeline_mode(
            self.prefs.multimodal_pipeline_enabled,
            self.prefs.pipeline_mode,
        )
    }
    fn uses_view(&self, view: &str) -> bool {
        match view {
            "models" if cfg!(target_os = "macos") => false,
            "models" if cfg!(windows) && self.prefs.voice_activation_enabled => true,
            "connections" => true,
            "omni" => self.pipeline() == PipelineMode::Multimodal,
            "deepseek" => self.pipeline() == PipelineMode::Deepseek,
            _ => self.pipeline() == PipelineMode::Traditional,
        }
    }
    pub(crate) fn refresh_channels(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Settings || self.settings.section != "services" {
            return;
        }
        let state = &mut self.settings.services;
        if state.mutating || state.collapsing.is_some() {
            return;
        }
        if state.loading {
            state.again = true;
            return;
        }
        state.loading = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                let (llm, asr) =
                    tokio::try_join!(list::load(&core, Kind::Llm), list::load(&core, Kind::Asr))?;
                Ok(Directory { llm, asr })
            },
            |s, result, cx| {
                let state = &mut s.settings.services;
                state.loading = false;
                if state.mutating || state.collapsing.is_some() {
                    return;
                }
                state.loaded = true;
                match result {
                    Ok(directory) => {
                        state.directory = directory;
                        state.problem = None
                    }
                    Err(_) => {
                        state.problem =
                            Some(s.lang.t("emptyStates.failed.channelsDesc").to_string())
                    }
                }
                if std::mem::take(&mut state.again) {
                    s.refresh_channels(cx)
                }
            },
        )
    }
    pub(super) fn services_enter(&mut self, cx: &mut Context<Self>) {
        self.settings.services.failover = false;
        if self.setup_open() && matches!(self.settings.sub, "asr" | "llm" | "omni") {
            self.refresh_channels(cx);
            if self.settings.sub == "omni" {
                self.open_omni(cx)
            }
            return;
        }
        if self.settings.sub == "deepseek" && self.pipeline() != PipelineMode::Deepseek {
            self.settings.sub = "";
        }
        self.settings.sub = match self.pipeline() {
            PipelineMode::Deepseek => "deepseek",
            _ if self.uses_view(self.settings.sub) && !self.settings.sub.is_empty() => {
                self.settings.sub
            }
            PipelineMode::Multimodal => "omni",
            _ => "llm",
        };
        self.refresh_channels(cx);
        match self.settings.sub {
            "deepseek" => self.open_suite(cx),
            "omni" => self.open_omni(cx),
            "models" => self.fetch_models(cx),
            _ => {}
        }
    }
    pub(super) fn services_left(&mut self) {
        let state = &mut self.settings.services;
        state.finish_collapse();
        state.generation += 1;
        state.opening = false;
        state.opening_channel = None;
        state.editor = None;
        state.failover = false;
    }
    fn set_pipeline(&mut self, mode: PipelineMode, cx: &mut Context<Self>) {
        if self.pipeline() == mode || self.settings.services.suite {
            return;
        }
        if self.before_channel_change(Next::Pipeline(mode), cx) {
            return;
        }
        if mode == PipelineMode::Deepseek {
            let core = self.desktop.core.clone();
            self.settings.services.suite = true;
            cx.notify();
            self.work(
                cx,
                async move { account::ensure_suite(&core).await },
                move |s, result, cx| {
                    s.settings.services.suite = false;
                    match result {
                        Ok(()) => s.apply_pipeline(mode, cx),
                        Err(_) => s.toast(s.t("settings.providers.readFailed"), true, cx),
                    }
                },
            )
        } else {
            self.apply_pipeline(mode, cx)
        }
    }
    fn apply_pipeline(&mut self, mode: PipelineMode, cx: &mut Context<Self>) {
        self.edit_many(
            [
                ("/pipelineMode", serde_json::json!(mode)),
                ("/multimodalPipelineEnabled", true.into()),
            ],
            cx,
        );
        if self.page == Page::Settings && self.settings.section == "services" {
            self.route_settings("services", "", cx);
        }
    }
    pub(crate) fn channel_settings_changed(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::Settings
            && self.settings.section == "services"
            && !self.setup_open()
            && !self.uses_view(self.settings.sub)
        {
            self.route_settings("services", "", cx);
        }
    }
    pub(crate) fn channel_header(&self) -> Option<(SharedString, SharedString)> {
        let (draft, status) = if let Some(editor) = self.settings.services.editor.as_ref() {
            editor.scope.kind()?;
            (editor.draft, editor.save_status())
        } else {
            (self.settings.services.opening_channel?, "common.loading")
        };
        Some((
            self.t(if draft {
                "settings.channels.createTitle"
            } else {
                "settings.channels.editTitle"
            }),
            self.t(status),
        ))
    }
    pub(super) fn channel_status_line(&self, cx: &Context<Self>) -> Option<Div> {
        let editor = self.settings.services.editor.as_ref()?;
        let p = self.p;
        let text = self.t(editor.save_status());
        let Some(problem) = editor.problem.clone() else {
            return Some(paragraph(text, 13., p.muted));
        };
        Some(
            row().child(
                p.control("channel-retry-save")
                    .named(text.clone())
                    .described(problem.clone())
                    .hover_label(problem)
                    .text_color(p.red)
                    .h(dp(22.))
                    .child(icon("refresh", 13., p.red))
                    .child(text)
                    .on_press(self.click(cx, |s, _, cx| s.flush_channel(cx))),
            ),
        )
    }
    pub(super) fn services_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let selected = self.settings.sub;
        let pipeline = self.pipeline();
        if self.channel_header().is_some() {
            return if self.settings.services.editor.is_some() {
                self.provider_form(w, cx)
            } else {
                let skel_rows = crate::skeleton::fill_rows(
                    (self.size.height - 220.).clamp(300., 560.),
                    68.,
                    5,
                    8,
                );
                self.group_card("")
                    .child(crate::skeleton::settings_rows_sized(
                        "channel-open-skel",
                        p,
                        skel_rows,
                        56.,
                        12.,
                        4.,
                    ))
            };
        }
        let segments = p.segments();
        let switch = segments.track().children(
            [
                (
                    PipelineMode::Traditional,
                    "settings.providers.pipelineModeTraditional",
                ),
                (
                    PipelineMode::Multimodal,
                    "settings.providers.pipelineModeMultimodal",
                ),
                (
                    PipelineMode::Deepseek,
                    "settings.providers.pipelineModeDeepseek",
                ),
            ]
            .into_iter()
            .map(|(mode, key)| {
                segments
                    .item(key, self.t(key), mode == pipeline)
                    .on_press(self.click(cx, move |s, _, cx| s.set_pipeline(mode, cx)))
            }),
        );
        let top = self
            .group_card("")
            .child(self.setting(
                "settings.providers.pipelineModeLabel",
                "settings.providers.pipelineModeHint",
                switch,
            ))
            .child(paragraph(
                self.t("settings.providers.pipelineIsolationNotice"),
                12.,
                p.muted,
            ));
        let mut body = col().gap(dp(14.)).child(top);
        if pipeline != PipelineMode::Deepseek {
            let tabs = ["llm", "asr", "omni", "models", "connections"];
            let segments = p.segments();
            let bar = segments
                .equal_track()
                .hover_group("services-tabs")
                .w_full()
                .flex_wrap()
                .children(
                    tabs.into_iter()
                        .filter(|id| {
                            *id != "models"
                                || cfg!(target_os = "macos")
                                || self
                                    .desktop
                                    .core
                                    .platform_profile()
                                    .capabilities
                                    .supports_local_asr
                        })
                        .map(|id| {
                            let title = self.t(&format!("modal.serviceViews.{id}"));
                            let available =
                                self.uses_view(id) || (id == "models" && cfg!(target_os = "macos"));
                            let missing = match id {
                                "llm" => !self.services.llm_configured,
                                "asr" => !self.services.asr_configured,
                                _ => false,
                            } && available
                                && self.settings.services.loaded;
                            let unavailable = self.t(if missing {
                                "modal.serviceViews.statusMissing"
                            } else {
                                "modal.serviceViews.unavailable"
                            });
                            let can_miss = matches!(id, "llm" | "asr");
                            let word_width = title
                                .split_whitespace()
                                .map(|word| {
                                    p.text_width(
                                        w,
                                        word.to_owned().into(),
                                        12.,
                                        FontWeight::SEMIBOLD,
                                    )
                                })
                                .fold(0_f32, f32::max);
                            segments
                                .equal_item(id, title, selected == id)
                                .min_w(dp(word_width + if can_miss { 22. } else { 12. }))
                                .min_h(dp(34.))
                                .when(can_miss, |d| {
                                    d.child(
                                        div()
                                            .size(dp(6.))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .bg(p.red)
                                            .opacity(if missing { 1. } else { 0. }),
                                    )
                                })
                                .when(!available || missing, |d| {
                                    d.hover_label_in(
                                        "services-tabs",
                                        Placement::Bottom,
                                        unavailable,
                                    )
                                })
                                .when_else(
                                    available,
                                    |d| {
                                        d.on_press(self.click(cx, move |s, _, cx| {
                                            if id == "models" && cfg!(target_os = "macos") {
                                                s.route_settings("advanced", "localModels", cx)
                                            } else if id != s.settings.sub {
                                                s.route_settings("services", id, cx)
                                            }
                                        }))
                                    },
                                    |d| d.opacity(0.42).cursor_default(),
                                )
                        }),
                );
            body = body.child(bar);
        }
        if self.settings.services.opening || self.settings.services.suite {
            let skel_rows = if pipeline == PipelineMode::Deepseek || self.settings.services.suite {
                5
            } else {
                crate::skeleton::fill_rows((self.size.height - 280.).clamp(240., 460.), 60., 4, 8)
            };
            return body.child(
                self.group_card("")
                    .child(crate::skeleton::settings_rows_sized(
                        "services-open-skel",
                        p,
                        skel_rows,
                        48.,
                        12.,
                        4.,
                    )),
            );
        }
        let content = match selected {
            "connections" => self
                .group_card("settings.network.title")
                .child(self.switch_row(
                    "/useSystemProxy",
                    "settings.network.useSystemProxyLabel",
                    "settings.network.useSystemProxyDesc",
                    self.prefs.use_system_proxy,
                    cx,
                )),
            "omni" | "deepseek" => self.provider_form(w, cx),
            "llm" => self.channel_list(Kind::Llm, cx),
            "asr" => self.channel_list(Kind::Asr, cx),
            "models" => self.model_content(cx),
            _ => col(),
        };
        body.child(content)
    }
}

impl Workspace {
    pub(crate) fn model_manager_open(&self) -> bool {
        matches!(self.settings.sub, "models" | "localModels")
    }
    pub(crate) fn guide_service_content(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.settings.services.opening {
            let skel_rows =
                crate::skeleton::fill_rows((self.size.height - 320.).clamp(200., 360.), 60., 4, 6);
            return self
                .group_card("")
                .child(crate::skeleton::settings_rows_sized(
                    "guide-services-open-skel",
                    self.p,
                    skel_rows,
                    48.,
                    12.,
                    4.,
                ));
        }
        if self.model_manager_open() {
            return self.model_content(cx);
        }
        let editing = self.settings.services.editor.is_some();
        let content = match (editing, self.settings.sub) {
            (false, "llm") => self.channel_list(Kind::Llm, cx),
            (false, "asr") => self.channel_list(Kind::Asr, cx),
            _ => self.provider_form(w, cx),
        };
        // Settings already supplies its own overlay viewport. The setup sheet
        // hosts this same form directly between its fixed header and footer.
        col().size_full().child(
            crate::ui::OverlayScroll::new(
                ("guide-channel-scroll", usize::from(editing)),
                self.p,
                col().child(content.flex_shrink_0()),
            )
            .flex_1(),
        )
    }
}
