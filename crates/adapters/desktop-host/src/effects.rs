use super::*;
#[cfg(target_os = "macos")]
use openless_desktop_views::Lesson;
use openless_desktop_views::{Effect, Export, HostEvent, Link, Picker};
use openless_dictation_contract::Clipboard;
use openless_domain_knowledge::{ICON_IMPORT_LIMIT, STYLE_IMPORT_LIMIT, VOCABULARY_IMPORT_LIMIT};
use std::{
    fs::File,
    io::{Read, Write},
};

impl Host {
    pub fn note_directory(&self) -> HostEvent {
        HostEvent::NoteDirectory(
            self.directories
                .note_directory()
                .and_then(|id| Some((id, self.directories.location(id)?.display().to_string()))),
        )
    }
    pub async fn perform(&self, effect: Effect) -> Option<HostEvent> {
        match self.dispatch(effect).await {
            Ok(event) => event,
            Err(_) => Some(HostEvent::Failed),
        }
    }
    async fn dispatch(&self, effect: Effect) -> Result<Option<HostEvent>> {
        use Effect::*;
        Ok(match effect {
            Copy(text) => Some(HostEvent::CopyResult(os::Editor.copy(text).await.is_ok())),
            CopyOriginals { request, text } => Some(HostEvent::CopiedOriginals {
                request,
                success: os::Editor.copy(text).await.is_ok(),
            }),
            OpenUrl(url) => {
                os::open_url(&url).map_err(|_| "open URL")?;
                None
            }
            OpenLink(link) => {
                os::open_url(destination(link)).map_err(|_| "open service")?;
                None
            }
            Pick(purpose) => self.pick(purpose).await?,
            Save(export, bytes) => {
                let (name, directory) = match export {
                    Export::Style => ("OpenLess.zip", None),
                    Export::Recording => ("OpenLess.wav", None),
                    Export::NoteRecording { directory } => ("Quick Note.wav", directory),
                };
                if let Some(id) = directory {
                    let folder = self
                        .directories
                        .location(id)
                        .ok_or("recording export directory")?;
                    let mut file = tempfile::Builder::new()
                        .prefix("Quick Note ")
                        .suffix(".wav")
                        .tempfile_in(folder)
                        .map_err(|_| "new note")?;
                    file.write_all(&bytes).map_err(|_| "write note")?;
                    file.keep().map_err(|_| "save note")?;
                } else {
                    save(name, &bytes)?
                }
                None
            }
            Reveal(id) => {
                os::reveal(&self.directories.location(id).ok_or("directory")?)
                    .map_err(|_| "reveal directory")?;
                None
            }
            #[cfg(target_os = "macos")]
            CaptureShortcut => {
                os::capture_shortcut(true);
                None
            }
            #[cfg(target_os = "macos")]
            CancelCapture => {
                os::capture_shortcut(false);
                None
            }
            #[cfg(target_os = "macos")]
            PlayTutorial {
                lesson,
                position_ms,
            } => {
                let key = match lesson {
                    Lesson::Shortcut => "shortcut",
                    Lesson::Advanced => "advanced",
                    Lesson::Materials => "materials",
                };
                if !os::tutorial(Some(key), position_ms) {
                    return Err("tutorial narration");
                }
                None
            }
            #[cfg(target_os = "macos")]
            StopTutorial => {
                os::tutorial(None, 0);
                None
            }
            #[cfg(target_os = "macos")]
            Notify { title, message } => {
                if !self.isolated && !os::notify(&title, &message) {
                    return Err("notification");
                }
                None
            }
            SetLocale(tag) => Some(HostEvent::Resources(Arc::new(resources::Catalog::new(
                &self.directories,
                &tag.0,
            )))),
            ExportDiagnostics => {
                save("OpenLess-diagnostics.json", &self.diagnostics.report())?;
                None
            }
            #[cfg(target_os = "macos")]
            AudioCue => {
                if !self.isolated {
                    os::cue()
                }
                None
            }
            SetNoteDirectory(id) => {
                self.directories
                    .set_note_directory(id)
                    .map_err(|_| "note preference")?;
                Some(self.note_directory())
            }
            #[cfg(target_os = "macos")]
            ClearApplicationHistory => Some(HostEvent::Applications(resources::applications())),
            #[cfg(not(target_os = "macos"))]
            CaptureShortcut
            | CancelCapture
            | PlayTutorial { .. }
            | StopTutorial
            | Notify { .. }
            | AudioCue
            | ClearApplicationHistory => return Err("native feature unavailable"),
            HideMain | ShowMain | Quit => unreachable!("window effect handled by runtime"),
        })
    }
    async fn pick(&self, purpose: Picker) -> Result<Option<HostEvent>> {
        let folder = matches!(
            purpose,
            Picker::ModelDirectory | Picker::Workspace | Picker::NoteDirectory
        );
        let Some(path) = os::pick(folder)? else {
            return Ok(None);
        };
        let label = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        let location = match purpose {
            Picker::Workspace => self.actions.grant(&path).map_err(|_| "workspace")?,
            Picker::Attachment(_) => self.attachments.grant(&path).map_err(|_| "attachment")?,
            Picker::NoteDirectory | Picker::ModelDirectory => {
                let id = self
                    .directories
                    .grant(path.clone())
                    .map_err(|_| "directory")?;
                if purpose == Picker::ModelDirectory {
                    (self.grant_model)(id, path)?
                }
                id
            }
            Picker::StyleIcon { style, revision } => {
                let png = tokio::task::spawn_blocking(move || {
                    let bytes = read(&path, ICON_IMPORT_LIMIT)?;
                    if path
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("svg"))
                    {
                        openless_desktop_ui_kit::style_icon_png(&bytes)
                            .ok_or("unsupported vector icon")
                    } else {
                        openless_domain_knowledge::import_icon(
                            &bytes,
                            path.extension()
                                .and_then(|s| s.to_str())
                                .unwrap_or_default(),
                        )
                        .ok_or("invalid icon")
                    }
                })
                .await
                .map_err(|_| "icon conversion")??;
                return Ok(Some(HostEvent::StyleIcon {
                    style,
                    revision,
                    png,
                }));
            }
            Picker::StyleArchive => {
                return Ok(Some(HostEvent::Archive(read(&path, STYLE_IMPORT_LIMIT)?)));
            }
            Picker::Vocabulary => {
                return Ok(Some(HostEvent::Vocabulary(
                    String::from_utf8(read(&path, VOCABULARY_IMPORT_LIMIT)?)
                        .map_err(|_| "vocabulary encoding")?,
                )));
            }
        };
        Ok(Some(HostEvent::Picked {
            purpose,
            location,
            label,
        }))
    }
}
fn save(name: &str, bytes: &[u8]) -> Result<()> {
    let Some(path) = os::save_as(name)? else {
        return Ok(());
    };
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("export directory")?)
        .map_err(|_| "export file")?;
    file.write_all(bytes).map_err(|_| "export data")?;
    file.persist(path).map_err(|_| "export commit")?;
    Ok(())
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = File::open(path).map_err(|_| "file access")?;
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= limit)
    {
        return Err("import size");
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "read file")?;
    if bytes.len() as u64 > limit {
        return Err("import size");
    }
    Ok(bytes)
}
fn destination(link: Link) -> &'static str {
    match link {
        Link::Documentation => "https://openless.app/docs",
        Link::Source => "https://github.com/Open-Less/openless",
        Link::Feedback => "https://github.com/Open-Less/openless/issues",
        Link::Releases => "https://github.com/Open-Less/openless/releases",
        Link::Website => "https://openless.app",
        Link::Credits => "https://github.com/Open-Less/openless/graphs/contributors",
        Link::Service(s) | Link::KeyConsole(s) => match s.as_str() {
            "volcengine" => "https://console.volcengine.com/speech/service/10003",
            "ark" => "https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey",
            "deepseek" => "https://platform.deepseek.com/api_keys",
            "openai" | "openai-realtime" | "whisper" => "https://platform.openai.com/api-keys",
            "bailian"
            | "bailian-qwen3-realtime"
            | "bailian-fun-asr-flash"
            | "dashscope"
            | "dashscope-omni"
            | "dashscope-realtime"
            | "dashscope-realtime-legacy"
            | "qwen" => "https://bailian.console.aliyun.com/",
            "gemini" => "https://aistudio.google.com/apikey",
            "anthropic" => "https://console.anthropic.com/settings/keys",
            "siliconflow" => "https://cloud.siliconflow.cn/account/ak",
            "openrouter" => "https://openrouter.ai/settings/keys",
            "groq" => "https://console.groq.com/keys",
            _ => "https://openless.app/docs",
        },
    }
}
