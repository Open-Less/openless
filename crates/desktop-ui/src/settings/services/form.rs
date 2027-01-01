mod advanced;
mod connection;
mod help;

use super::{
    editor::{self, Activity, Editor, masked},
    *,
};
use gpui_component::{Disableable, input::Input};
use openless_core::provider_settings::options;

struct ToggleOption {
    field: options::Toggle,
    label: &'static str,
    hint: &'static str,
}

struct SelectOption {
    field: options::Choice,
    label: &'static str,
    prefix: &'static str,
}

impl Workspace {
    fn provider_input(
        &self,
        editor: &Editor,
        key: &'static str,
        label_key: &str,
        hint: &str,
        cx: &Context<Self>,
    ) -> Div {
        let Some(value) = editor.fields.get(key) else {
            return div();
        };
        let p = self.p;
        let hidden = masked(key);
        let input = Input::new(value)
            .h(dp(crate::ui::control_height::DEFAULT))
            .rounded(radius::md())
            .text_size(dp(13.))
            .disabled(editor.blocked())
            .when(hidden, |input| input.mask_toggle());
        let mut controls = row().gap(dp(8.)).child(crate::access::input(
            div().min_w_0().flex_1().child(input),
            value,
            self.t(label_key),
            hidden,
            editor.blocked(),
        ));
        if !editor.blocked()
            && let Some(default) = editor
                .draft
                .scope()
                .restorable_default(key, value.read(cx).value().as_ref())
        {
            controls = controls.child(
                p.tool(
                    SharedString::from(format!("default-{key}")),
                    "restore",
                    self.t("settings.providers.fillDefault"),
                )
                .on_press(self.click(cx, move |s, w, cx| {
                    s.set_channel_field(key, default.to_owned(), w, cx)
                })),
            )
        }
        if key == editor.draft.scope().model_key() {
            controls = self.model_controls(controls, editor, cx);
        }
        if key == editor.draft.scope().endpoint_key() {
            let endpoints = editor
                .draft
                .scope()
                .descriptor()
                .map(|d| d.endpoint_presets.as_slice())
                .unwrap_or_default();
            if !endpoints.is_empty() {
                let current = editor.value(key, cx);
                let options: Vec<(SharedString, bool)> = endpoints
                    .iter()
                    .map(|item| {
                        (
                            item.name.clone().into(),
                            provider_rules::matches_endpoint_preset(&current, &item.endpoint),
                        )
                    })
                    .collect::<Vec<_>>();
                let name = options
                    .iter()
                    .find(|v| v.1)
                    .map(|v| v.0.clone())
                    .unwrap_or_else(|| self.t("settings.providers.presetListLabel"));
                controls = controls.child(self.dropdown(
                    crate::ui::Dropdown::new("endpoints", name, options),
                    cx.weak_entity(),
                    move |s, i, w, cx| {
                        s.set_channel_field(key, endpoints[i].endpoint.clone(), w, cx)
                    },
                ));
            }
        }
        let mut block = col()
            .gap(dp(5.))
            .flex_shrink_0()
            .child(
                row()
                    .gap(dp(8.))
                    .flex_wrap()
                    .child(label(self.t(label_key), 13., p.text).font_weight(FontWeight::MEDIUM))
                    .when(
                        (key.ends_with(".api_key") || key == "suite.key")
                            && editor.draft.has_saved_value(key),
                        |d| d.child(label(self.t("common.saved"), 12., p.green)),
                    ),
            )
            .child(controls);
        if key.ends_with(".api_key")
            || matches!(
                key,
                "suite.key" | "volcengine.access_key" | "tencent_cloud.secret_key"
            )
        {
            block = block.child(paragraph(
                self.t("settings.providers.credentialStorageNotice"),
                12.,
                p.muted,
            ));
        }
        if !hint.is_empty() {
            block = block.child(paragraph(self.t(hint), 12., p.muted))
        }
        block
    }
    fn provider_pick(
        &self,
        editor: &Editor,
        key: &'static str,
        label: &str,
        items: Vec<(&'static str, SharedString)>,
        default: &str,
        cx: &Context<Self>,
    ) -> Div {
        let raw = editor.value(key, cx);
        let current = if raw.is_empty() {
            default
        } else {
            raw.as_str()
        };
        if (2..=5).contains(&items.len())
            && items.iter().all(|(_, text)| text.chars().count() <= 12)
            && self.size.width >= 880.
        {
            let segments = self.p.segments(key);
            let choices = segments
                .track()
                .children(items.iter().map(|&(id, ref name)| {
                    segments
                        .item(
                            SharedString::from(format!("{key}-{id}")),
                            name.clone(),
                            id == current,
                        )
                        .on_press(self.click(cx, move |s, w, cx| {
                            s.set_channel_field(key, id.into(), w, cx)
                        }))
                }));
            return self.setting(label, "", choices);
        }
        let options = items
            .iter()
            .map(|(id, name)| (name.clone(), *id == current))
            .collect::<Vec<_>>();
        let title = options
            .iter()
            .find(|v| v.1)
            .map(|v| v.0.clone())
            .unwrap_or_else(|| current.to_owned().into());
        let picker = self.dropdown(
            crate::ui::Dropdown::new(key, title, options),
            cx.weak_entity(),
            move |s, i, w, cx| s.set_channel_field(key, items[i].0.into(), w, cx),
        );
        self.setting(label, "", picker)
    }
    fn advanced_toggle(&self, editor: &Editor, opt: ToggleOption, cx: &Context<Self>) -> Div {
        let ToggleOption { field, label, hint } = opt;
        let checked = field.checked(&editor.value(field.account, cx));
        self.setting(
            label,
            hint,
            self.switch_control(
                field.key,
                self.t(label),
                checked,
                cx,
                move |s, next, w, cx| s.set_channel_option(field.set(next), w, cx),
            )
            .disabled(editor.blocked()),
        )
    }
    fn set_channel_option(&mut self, edit: options::Edit, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.settings.services.editor.as_ref() else {
            return;
        };
        let account = edit.account();
        let raw = editor.value(account, cx);
        let Ok(config) = edit.apply(&raw) else {
            let err = self.t("settings.providers.realtimeOptions.configError");
            if let Some(ed) = self.settings.services.editor.as_mut() {
                ed.notice = Some((err, true));
                ed.json_reset = Some(account);
                ed.advanced = true;
            }
            cx.notify();
            return;
        };
        if let Some(ed) = self.settings.services.editor.as_mut() {
            ed.json_reset = None;
        }
        self.set_channel_field(account, config, w, cx)
    }
    fn option_pick(&self, editor: &Editor, opt: SelectOption, cx: &Context<Self>) -> Div {
        let SelectOption {
            field,
            label,
            prefix,
        } = opt;
        let options: Vec<_> = field
            .items(&editor.value(field.account, cx))
            .into_iter()
            .map(|(item, selected)| {
                let slug = if item == "api-key" { "apiKey" } else { item };
                (
                    self.lang
                        .find(&format!("{prefix}.{slug}"))
                        .unwrap_or_else(|| SharedString::from(item)),
                    selected,
                )
            })
            .collect();
        let current = options
            .iter()
            .find(|v| v.1)
            .unwrap_or(&options[0])
            .0
            .clone();
        self.setting(
            label,
            "",
            self.dropdown(
                crate::ui::Dropdown::new(field.key, current, options),
                cx.weak_entity(),
                move |s, i, w, cx| {
                    if let Some(edit) = field.select(i) {
                        s.set_channel_option(edit, w, cx)
                    }
                },
            ),
        )
    }
    pub(super) fn provider_form(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        self.bind_channel_inputs(w, cx);
        let p = self.p;
        let Some(editor) = self.settings.services.editor.as_ref() else {
            return self.group_card("").child(
                self.setting(
                    "settings.providers.readFailed",
                    "",
                    p.button("retry-provider", self.t("common.retry"))
                        .on_press(self.click(cx, |s, _, cx| s.services_enter(cx))),
                ),
            );
        };
        let channel = editor.draft.scope().kind().is_some();
        let blocked = editor.blocked();
        let settled_save = self.t(if channel {
            "settings.channels.done"
        } else {
            "channelEditor.save"
        });
        let button = p
            .morph(
                ("save-provider", usize::from(channel)),
                p.solid("save-provider", p.ink)
                    .named(settled_save.clone())
                    .when_else(
                        !blocked,
                        |d| {
                            d.on_press(self.click(cx, move |s, _, cx| {
                                if channel {
                                    s.before_channel_change(Next::List, cx);
                                } else if s.channel_dirty() {
                                    s.flush_channel(cx)
                                }
                            }))
                        },
                        |d| d.opacity(0.5).cursor_default(),
                    ),
                settled_save,
                p.bg,
            )
            .pad_x(14.);
        col()
            .gap(dp(13.))
            .child(self.channel_fieldset(editor, cx))
            .when(
                editor.notice.is_some() || editor.problem.is_some(),
                |body| {
                    body.child(
                        col()
                            .flex_shrink_0()
                            .child(crate::motion::Disclosure {
                                id: "provider-notice".into(),
                                body: editor.notice.clone().map(|(text, bad)| {
                                    let d = div().w_full().flex_shrink_0();
                                    let reset_account = editor.json_reset;
                                    d.child(
                                        row()
                                            .w_full()
                                            .gap(dp(10.))
                                            .child(
                                                paragraph(
                                                    text,
                                                    13.,
                                                    if bad { p.red } else { p.green },
                                                )
                                                .flex_1(),
                                            )
                                            .when_some(reset_account, |r, account| {
                                                r.child(
                                                    p.button(
                                                        "reset-advanced-json",
                                                        self.t("desktop.resetAdvancedJson"),
                                                    )
                                                    .on_press(self.click(cx, move |s, w, cx| {
                                                        if let Some(ed) =
                                                            s.settings.services.editor.as_mut()
                                                        {
                                                            ed.json_reset = None;
                                                            ed.notice = None;
                                                        }
                                                        s.set_channel_field(
                                                            account,
                                                            String::new(),
                                                            w,
                                                            cx,
                                                        );
                                                    })),
                                                )
                                            }),
                                    )
                                }),
                            })
                            .child(crate::motion::Disclosure {
                                id: "provider-problem".into(),
                                body: editor.problem.clone().map(|issue| {
                                    row()
                                        .pt(dp(8.))
                                        .gap(dp(10.))
                                        .child(paragraph(issue, 13., p.red).flex_1())
                                        .child(
                                            p.button("retry-save", self.t("common.retry"))
                                                .on_press(
                                                    self.click(cx, |s, _, cx| s.flush_channel(cx)),
                                                ),
                                        )
                                        .child(
                                            p.button("discard", self.t("desktop.discard"))
                                                .on_press(self.click(cx, |s, w, cx| {
                                                    s.discard_channel(w, cx)
                                                })),
                                        )
                                }),
                            }),
                    )
                },
            )
            .child(
                row()
                    .justify_between()
                    .gap(dp(12.))
                    .map(|d| match editor.draft.scope() {
                        Scope::Channel(kind, value) => {
                            d.child(self.channel_delete_button(*kind, value, true, cx))
                        }
                        _ => d,
                    })
                    .when(!self.setup_open(), |d| {
                        d.child(div().flex_1()).child(button)
                    }),
            )
    }
}
impl Workspace {
    fn endpoint_input(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        self.provider_input(
            editor,
            editor.draft.scope().endpoint_key(),
            "settings.providers.baseUrlLabel",
            "",
            cx,
        )
    }
}
