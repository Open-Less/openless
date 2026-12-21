use super::*;
use anyhow::{Result, ensure};
use std::{io::Read, path::PathBuf};

impl Workspace {
    pub(super) fn remove_style(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(pack) = self.styles.iter().find(|pack| pack.id == key) else {
            return;
        };
        let builtin = pack.kind == StylePackKind::Builtin;
        let text = self.lang.fmt(
            if builtin {
                "style.pack.resetBuiltinScope"
            } else {
                "style.pack.deleteLocalScope"
            },
            &[("name", self.style_label(pack).to_string())],
        );
        let title = self.t(if builtin {
            "style.pack.resetBuiltin"
        } else {
            "style.pack.deleteImported"
        });
        let id = key.to_owned();
        self.destructive(
            title.clone(),
            text,
            title,
            w,
            cx,
            move |s, _, cx| {
                let desktop = s.desktop.clone();
                let id = id.clone();
                s.save_dialog(
                    cx,
                    async move {
                        if builtin {
                            desktop.core.reset_builtin_style_pack(&id)?;
                        } else {
                            let outcome = desktop.core.remove_style_pack(&id)?;
                            let plan = outcome.effects;
                            if plan.hotkeys.is_some() {
                                desktop
                                    .platform
                                    .commit(&plan, &mut Default::default())
                                    .map_err(|e| e.error)?;
                            }
                        }
                        Ok(())
                    },
                    move |s, _, cx| {
                        if !builtin {
                            s.finish_style_editor(cx);
                        }
                        s.toast(
                            s.t(if builtin {
                                "common.saved"
                            } else {
                                "common.deleted"
                            }),
                            false,
                            cx,
                        )
                    },
                );
            },
        );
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
                let prev_bytes = prev_icon_path.and_then(|p| std::fs::read(p).ok());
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
    let mut source = String::new();
    std::fs::File::open(path)?
        .take(256 * 1024 + 1)
        .read_to_string(&mut source)?;
    ensure!(source.len() <= 256 * 1024, "Icon too large");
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
