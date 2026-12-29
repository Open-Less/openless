use super::*;
use crate::ui::{ListDeleteCollapse, Popconfirm};

impl Services {
    pub(super) fn finish_collapse(&mut self) {
        if let Some((kind, id)) = self.collapsing.take() {
            self.directory
                .rows_mut(kind)
                .retain(|row| row.value.id != id);
        }
    }

    fn matches_target(&self, kind: Kind, target: &ChannelSummary, editing: bool) -> bool {
        let matches = |row: &ChannelSummary| {
            row.id == target.id
                && row.provider_type == target.provider_type
                && row.name == target.name
        };
        if editing {
            self.editor.as_ref().is_some_and(|ed| {
                !ed.blocked() && !ed.saving
                    && matches!(&ed.scope, editor::Scope::Channel(k, row) if *k == kind && matches(row))
            })
        } else {
            self.editor.is_none()
                && !self.opening
                && self
                    .directory
                    .rows(kind)
                    .iter()
                    .any(|item| matches(&item.value))
        }
    }
}

impl Workspace {
    pub(super) fn channel_delete_button(
        &self,
        kind: Kind,
        target: &ChannelSummary,
        editing: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.p;
        let state = &self.settings.services;
        let id = SharedString::from(format!("delete-channel-{}", target.id));
        let title = self.t("settings.channels.delete");
        let button = if editing {
            p.button(id, title).text_color(p.red)
        } else {
            p.tool(id, "trash", title)
        };
        if state.mutating
            || state.collapsing.is_some()
            || state.verifying.contains(&(kind, target.id.clone()))
            || !state.matches_target(kind, target, editing)
        {
            return button.opacity(0.45).cursor_default().into_any_element();
        }
        let name = self.channel_name(kind, target);
        let target = target.clone();
        let generation = state.generation;
        Popconfirm::new(
            SharedString::from(format!("channel-remove-{editing}-{}", target.id)),
            p,
            button,
            self.lang.fmt(
                "settings.channels.deleteScope",
                &[("name", name.to_string())],
            ),
            self.t("common.delete"),
            self.t("common.cancel"),
            self.click(cx, move |s, _, cx| {
                let state = &s.settings.services;
                if generation == state.generation
                    && state.matches_target(kind, &target, editing)
                    && !state.mutating
                    && state.collapsing.is_none()
                    && !state.verifying.contains(&(kind, target.id.clone()))
                {
                    s.remove_channel(kind, target.clone(), editing, cx);
                }
            }),
        )
        .into_any_element()
    }

    fn remove_channel(
        &mut self,
        kind: Kind,
        target: ChannelSummary,
        editing: bool,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.settings.services;
        let generation = state.generation;
        state.mutating = true;
        if let Some(editor) = state.editor.as_mut() {
            editor.pending = true;
        }
        let core = self.desktop.core.clone();
        let id = target.id.clone();
        self.work(
            cx,
            async move {
                // A background sync may have replaced the row while the prompt was open.
                let rows = core.list_channels(kind).await?;
                anyhow::ensure!(
                    rows.iter().any(|v| v.id == target.id
                        && v.provider_type == target.provider_type
                        && v.name == target.name),
                    "Channel changed"
                );
                Ok(core.delete_channel(kind, target.id).await?)
            },
            move |s, result, cx| {
                let state = &mut s.settings.services;
                state.mutating = false;
                let owner = generation == state.generation;
                if editing
                    && owner
                    && let Some(editor) = state.editor.as_mut()
                {
                    editor.pending = false;
                }
                if result.is_err() {
                    s.toast(s.t("channelEditor.deleteFailed"), true, cx);
                    s.refresh_channels(cx);
                    return;
                }
                if editing && owner {
                    s.continue_after_channel(Next::List, cx);
                }
                let state = &mut s.settings.services;
                let visible = owner
                    && s.page == Page::Settings
                    && s.settings.section == "services"
                    && s.settings.sub == if kind == Kind::Llm { "llm" } else { "asr" }
                    && state.editor.is_none()
                    && state.problem.is_none()
                    && state.loaded
                    && !state.opening;
                if visible
                    && state
                        .directory
                        .rows(kind)
                        .iter()
                        .any(|item| item.value.id == id)
                {
                    state.collapsing = Some((kind, id));
                } else {
                    state
                        .directory
                        .rows_mut(kind)
                        .retain(|item| item.value.id != id);
                    s.refresh_channels(cx);
                }
                s.toast(s.t("common.deleted"), false, cx);
            },
        );
        cx.notify();
    }

    pub(super) fn channel_collapse(
        &self,
        kind: Kind,
        id: &str,
        body: impl IntoElement,
        cx: &Context<Self>,
    ) -> ListDeleteCollapse {
        let target = (kind, id.to_owned());
        let weak = cx.weak_entity();
        ListDeleteCollapse::new(
            SharedString::from(format!("channel-collapse-{kind:?}-{id}")),
            self.settings.services.collapsing.as_ref() == Some(&target),
            body,
            move |_, cx| {
                let _ = weak.update(cx, |s, cx| {
                    if s.settings.services.collapsing.as_ref() == Some(&target) {
                        s.settings.services.finish_collapse();
                        s.refresh_channels(cx);
                        cx.notify();
                    }
                });
            },
        )
    }
}
