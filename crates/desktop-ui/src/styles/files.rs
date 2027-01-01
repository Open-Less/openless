use super::*;
use crate::ui::ToastTone;
use anyhow::Result;
use openless_core::style_packs::editing::{archive_name, import_style_icon};

impl Workspace {
    pub(super) fn style_delete_trigger(
        &self,
        scope: &'static str,
        pack: &StylePack,
        trigger: Stateful<Div>,
        cx: &Context<Self>,
    ) -> AnyElement {
        if !pack.is_editable() || self.packs.removing.is_some() {
            return trigger.opacity(0.4).cursor_default().into_any_element();
        }
        let id = pack.id.clone();
        Popconfirm::new(
            SharedString::from(format!("delete-{scope}-{id}")),
            self.p,
            trigger,
            self.lang.fmt(
                "style.pack.deleteLocalScope",
                &[("name", self.style_label(pack).to_string())],
            ),
            self.t("style.pack.deleteImported"),
            self.t("common.cancel"),
            self.click(cx, move |s, _, cx| s.remove_custom_style(&id, cx)),
        )
        .into_any_element()
    }

    fn remove_custom_style(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.packs.removing.is_some() {
            return;
        }
        let Some((index, pack)) = self
            .styles
            .iter()
            .enumerate()
            .find(|(_, pack)| pack.id == key && pack.is_editable())
        else {
            return;
        };
        self.packs.removing = Some((index, pack.clone()));
        let editor_epoch = self.packs.editor_epoch;
        if self.style_editor_pack_id() == Some(key)
            && let Some(editor) = self.packs.editor.as_mut()
        {
            editor.saving = true;
        }
        let desktop = self.desktop.clone();
        let target = key.to_owned();
        let id = target.clone();
        self.work(
            cx,
            async move {
                Ok(desktop
                    .core
                    .remove_style_pack_with_runtime(&target, desktop.platform.as_ref())?)
            },
            move |s, result, cx| {
                let editing =
                    s.packs.editor_epoch == editor_epoch && s.style_editor_pack_id() == Some(&id);
                match result {
                    Ok(commit_error) => {
                        if editing {
                            s.finish_style_editor(cx);
                        }
                        s.styles.retain(|pack| pack.id != id);
                        if s.page != crate::shell::Page::Styles {
                            s.packs.removing = None;
                        }
                        if let Some(message) = commit_error {
                            s.toast_status(message.to_string(), ToastTone::Error, cx);
                        } else {
                            s.toast_status(s.t("common.deleted"), ToastTone::Done, cx);
                        }
                    }
                    Err(error) => {
                        s.packs.removing = None;
                        if editing && let Some(editor) = s.packs.editor.as_mut() {
                            editor.saving = false;
                        }
                        s.toast_status(error.to_string(), ToastTone::Error, cx);
                    }
                }
            },
        );
        cx.notify();
    }

    pub(super) fn export_style(&self, id: &str, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        let key = id.to_string();
        self.export_file(archive_name(id), None, cx, move |path| {
            core.export_style_pack_path(&key, path)?;
            Ok(())
        });
    }
    pub(super) fn pick_style_icon(&self, key: String, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_path(
            crate::ui::OpenPath::File,
            self.t("style.pack.fieldName"),
            w,
            cx,
            move |s, path, _, cx| {
                s.work(
                    cx,
                    async move {
                        tokio::task::spawn_blocking(move || import_style_icon(&path, rasterize))
                            .await?
                    },
                    move |s, result, cx| match result {
                        Ok(png) => s.save_icon(key, Some(png), cx),
                        Err(err) => {
                            let reason = err.to_string();
                            let base = s.t("style.pack.iconInvalid");
                            let detail = if reason.trim().is_empty() {
                                base
                            } else {
                                format!("{base} ({reason})").into()
                            };
                            s.toast_status(detail, ToastTone::Error, cx);
                        }
                    },
                );
            },
        );
    }
    pub(super) fn save_icon(&self, key: String, png: Option<Vec<u8>>, cx: &mut Context<Self>) {
        let is_reset = png.is_none();
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.change_style_pack_icon(&key, png.as_deref())?) },
            move |s, r, cx| match r {
                Err(error) => s.toast_status(error.to_string(), ToastTone::Error, cx),
                Ok(Some(undo)) => {
                    let undo = Arc::new(undo);
                    s.toast_undo(
                        s.t("desktop.iconRestored"),
                        std::rc::Rc::new(move |s, _, cx| {
                            s.undo_style_icon(undo.clone(), cx);
                        }),
                        cx,
                    );
                }
                Ok(None) if is_reset => {
                    s.toast_status(s.t("desktop.iconRestored"), ToastTone::Done, cx)
                }
                Ok(None) => s.toast_status(s.t("style.pack.iconSaved"), ToastTone::Done, cx),
            },
        );
    }

    fn undo_style_icon(
        &self,
        token: Arc<openless_core::style_pack_store::StyleIconUndo>,
        cx: &mut Context<Self>,
    ) {
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.undo_style_pack_icon(&token)?) },
            |s, outcome, cx| match outcome {
                Ok(()) => s.toast_status(s.t("style.pack.iconSaved"), ToastTone::Done, cx),
                Err(error)
                    if error
                        .downcast_ref::<openless_core::BackendError>()
                        .is_some_and(openless_core::BackendError::is_style_pack_conflict) =>
                {
                    s.toast_status(s.t("desktop.styleChanged"), ToastTone::Error, cx)
                }
                Err(error) => s.toast_status(error.to_string(), ToastTone::Error, cx),
            },
        );
    }
}

fn rasterize(source: &str) -> Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(source, &options)?;
    let mut pixmap = tiny_skia::Pixmap::new(128, 128).unwrap();
    let size = tree.size();
    let scale = 128. / size.width().max(size.height());
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(
        (128. - size.width() * scale) * 0.5,
        (128. - size.height() * scale) * 0.5,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let png = pixmap.encode_png()?;
    Ok(png)
}
