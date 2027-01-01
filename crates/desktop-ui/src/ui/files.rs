use crate::{
    shell::Workspace,
    ui::{CompletionNotice, ToastTone},
};
use anyhow::Result;
use gpui::{Context, PathPromptOptions, SharedString, Window};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, Copy)]
pub(crate) enum OpenPath {
    File,
    Directory,
}

impl OpenPath {
    fn options(self, prompt: SharedString) -> PathPromptOptions {
        PathPromptOptions {
            files: matches!(self, Self::File),
            directories: matches!(self, Self::Directory),
            multiple: false,
            prompt: Some(prompt),
        }
    }
}

fn selected_path(paths: Option<Vec<PathBuf>>) -> Result<Option<PathBuf>> {
    let Some(paths) = paths else {
        return Ok(None);
    };
    let [path]: [PathBuf; 1] = paths
        .try_into()
        .map_err(|_| anyhow::anyhow!("Expected one path from the file picker"))?;
    Ok(Some(path))
}

impl Workspace {
    pub(crate) fn pick_path(
        &self,
        kind: OpenPath,
        prompt: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let owner = (self.changed, self.modal_id(), self.has_dialog());
        let request = cx.prompt_for_paths(kind.options(prompt));
        cx.spawn_in(window, async move |view, cx| {
            let result = request
                .await
                .map_err(anyhow::Error::from)
                .and_then(|reply| reply)
                .and_then(selected_path);
            let _ = view.update_in(cx, |s, w, cx| {
                let current = owner == (s.changed, s.modal_id(), s.has_dialog());
                match result {
                    Ok(Some(path)) if current => apply(s, path, w, cx),
                    Ok(_) => {}
                    Err(error) if current => s.problem(error.to_string(), cx),
                    Err(error) => s.toast_status(error.to_string(), ToastTone::Error, cx),
                }
            });
        })
        .detach();
    }

    pub(crate) fn export_file(
        &self,
        filename: String,
        destination: Option<PathBuf>,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Path) -> Result<()> + Send + 'static,
    ) {
        if let Some(path) = destination {
            return self.write_export(path, filename, cx, write);
        }
        let request =
            cx.prompt_for_new_path(self.desktop.core.export_start_directory(), Some(&filename));
        cx.spawn(async move |view, cx| {
            let result = request
                .await
                .map_err(anyhow::Error::from)
                .and_then(|reply| reply);
            let _ = view.update(cx, |s, cx| match result {
                Ok(Some(path)) => s.write_export(path, filename, cx, write),
                Ok(None) => {}
                Err(error) => s.toast_status(error.to_string(), ToastTone::Error, cx),
            });
        })
        .detach();
    }

    fn write_export(
        &self,
        path: PathBuf,
        filename: String,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Path) -> Result<()> + Send + 'static,
    ) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or(filename);
        let progress = self.start_progress_toast(
            self.lang
                .fmt("desktop.exporting", &[("name", name.clone())]),
            cx,
        );
        self.work(
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    write(&path)?;
                    Ok(path)
                })
                .await?
            },
            move |s, result, cx| {
                let notice = match result {
                    Ok(path) => {
                        let message = s.lang.fmt("desktop.exported", &[("name", name)]);
                        CompletionNotice::done(message, path.display().to_string()).action(
                            s.t("desktop.revealInFiles"),
                            Rc::new(move |s, _, cx| {
                                if let Err(error) = s.desktop.platform.reveal_file(&path) {
                                    s.toast_status(error.to_string(), ToastTone::Error, cx);
                                }
                            }),
                        )
                    }
                    Err(error) => {
                        CompletionNotice::failed(s.t("common.operationFailed"), error.to_string())
                    }
                };
                s.finish_progress_toast(progress, notice, cx);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_dialog_requests_one_file_or_one_folder() {
        for (kind, files, directories) in [
            (OpenPath::File, true, false),
            (OpenPath::Directory, false, true),
        ] {
            let opts = kind.options("Select".into());
            assert_eq!(opts.files, files);
            assert_eq!(opts.directories, directories);
            assert!(!opts.multiple);
            assert_eq!(opts.prompt, Some(SharedString::from("Select")));
        }
    }

    #[test]
    fn a_cancelled_picker_is_distinct_from_an_unusable_reply() {
        assert!(selected_path(None).unwrap().is_none());
        let path = PathBuf::from("文件夹/notes 1.csv");
        assert_eq!(
            selected_path(Some(vec![path.clone()])).unwrap(),
            Some(path.clone())
        );
        assert!(selected_path(Some(vec![])).is_err());
        assert!(selected_path(Some(vec![path.clone(), path])).is_err());
    }
}
