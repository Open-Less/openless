use super::*;
use anyhow::{Result, ensure};
use openless_application::desktop_files::read_bounded;
use std::path::PathBuf;

impl Workspace {
    pub(super) fn style_delete_trigger(
        &self,
        scope: &'static str,
        pack: &StylePack,
        trigger: Stateful<Div>,
        cx: &Context<Self>,
    ) -> AnyElement {
        if pack.kind == StylePackKind::Builtin || self.packs.removing.is_some() {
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
            .find(|(_, pack)| pack.id == key && pack.kind != StylePackKind::Builtin)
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
                let plan = desktop.core.remove_style_pack(&target)?.effects;
                // The store has already committed even if applying hotkeys fails.
                Ok(if plan.hotkeys.is_some() {
                    desktop
                        .platform
                        .commit(&plan, &mut Default::default())
                        .err()
                        .map(|error| error.error.to_string())
                } else {
                    None
                })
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
                            s.toast(message, true, cx);
                        } else {
                            s.toast(s.t("common.deleted"), false, cx);
                        }
                    }
                    Err(error) => {
                        s.packs.removing = None;
                        if editing && let Some(editor) = s.packs.editor.as_mut() {
                            editor.saving = false;
                        }
                        s.toast(error.to_string(), true, cx);
                    }
                }
            },
        );
        cx.notify();
    }

    pub(super) fn export_style(&self, id: &str, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        let key = id.to_string();
        self.save_to(archive_name(id), cx, move |path| {
            core.export_style_pack_path(&key, &path)?;
            Ok(())
        });
    }
    pub(super) fn pick_style_icon(&self, key: String, cx: &mut Context<Self>) {
        self.choose_file(self.t("style.pack.fieldName"), cx, move |s, path, cx| {
            s.work(
                cx,
                async move { tokio::task::spawn_blocking(move || rasterize(path)).await? },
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
                        s.toast(detail, true, cx);
                    }
                },
            );
        });
    }
    pub(super) fn save_icon(&self, key: String, png: Option<Vec<u8>>, cx: &mut Context<Self>) {
        let is_reset = png.is_none();
        let prev_icon_path = is_reset
            .then(|| {
                self.styles
                    .iter()
                    .find(|p| p.id == key)
                    .and_then(|p| p.icon_path.clone())
            })
            .flatten();
        let core = self.desktop.core.clone();
        let undo_key = key.clone();
        self.work(
            cx,
            async move {
                let prev_bytes =
                    prev_icon_path.and_then(|p| read_bounded(p.as_ref(), 1024 * 1024).ok());
                core.set_style_pack_icon(&key, png.as_deref())?;
                Ok(prev_bytes)
            },
            move |s, r, cx| match r {
                Err(error) => s.toast(error.to_string(), true, cx),
                Ok(prev_bytes) if is_reset => {
                    if let Some(bytes) = prev_bytes {
                        let key = undo_key.clone();
                        s.toast_undo(
                            s.t("desktop.iconRestored"),
                            std::rc::Rc::new(move |s, _, cx| {
                                s.save_icon(key.clone(), Some(bytes.clone()), cx);
                            }),
                            cx,
                        );
                    } else {
                        s.toast(s.t("desktop.iconRestored"), false, cx);
                    }
                }
                Ok(_) => s.toast(s.t("style.pack.iconSaved"), false, cx),
            },
        );
    }
}

pub(super) fn archive_name(id: &str) -> String {
    let stem: String = id
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        .take(90)
        .collect();
    format!("openless-{stem}.zip")
}

fn rasterize(path: PathBuf) -> Result<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("svg")),
        "Expected SVG"
    );
    let source = String::from_utf8(read_bounded(&path, 256 * 1024)?)?;
    let document = roxmltree::Document::parse(&source)?;
    ensure!(
        document.root_element().tag_name().name() == "svg",
        "Invalid root element"
    );
    for element in document.descendants().filter(|item| item.is_element()) {
        ensure!(
            !matches!(
                element.tag_name().name(),
                "script"
                    | "image"
                    | "foreignObject"
                    | "feImage"
                    | "iframe"
                    | "object"
                    | "embed"
                    | "animate"
                    | "animateMotion"
                    | "animateTransform"
                    | "set"
            ),
            "Unsupported SVG content"
        );
        for attr in element.attributes() {
            ensure!(
                attr.name() != "href" || attr.value().trim_start().starts_with('#'),
                "External reference"
            );
        }
    }
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&source, &options)?;
    let mut pixmap = tiny_skia::Pixmap::new(128, 128).unwrap();
    let size = tree.size();
    let scale = 128. / size.width().max(size.height());
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(
        (128. - size.width() * scale) * 0.5,
        (128. - size.height() * scale) * 0.5,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let png = pixmap.encode_png()?;
    ensure!(png.len() <= 65536, "Icon too large");
    Ok(png)
}
