//! Private to the native desktop window. The HTTP and ctl transports never receive archive paths.
use crate::{required_str, system, Host};
use openless_core::history::{history_material_file_path, history_material_mime};
use openless_core::history_retranscription::{
    encode_base64_standard, find_recording_file, retranscribe_recording_with_path,
    validate_session_uuid,
};
use openless_core::{types::HistoryReferenceKind, HistorySource, OpenLessBackend};
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

fn ensure_desktop(host: &Host) -> Result<(), String> {
    if host.headless
        || host.shutdown.is_requested()
        || !host.desktop.get().is_some_and(super::Desktop::active)
    {
        return Err("Desktop unavailable".into());
    }
    if openless_linux_host::session_lifecycle::capture_blocked() {
        return Err("Login session is suspended".into());
    }
    Ok(())
}

pub(super) fn dispatch(host: &Host, command: &str, args: &Value) -> Option<Result<Value, String>> {
    if !matches!(
        command,
        "read_history_reference_image"
            | "delete_history_reference_image"
            | "pick_quick_note_directory"
            | "export_audio_recording"
            | "retranscribe_recording"
    ) {
        return None;
    }
    Some(handle(host, command, args))
}

fn handle(host: &Host, command: &str, args: &Value) -> Result<Value, String> {
    ensure_desktop(host)?;
    if command == "pick_quick_note_directory" {
        let directory =
            crate::dispatch_control(host, command, &Value::Null).map_err(|e| e.to_string())?;
        ensure_desktop(host)?;
        return Ok(directory);
    }
    let core = host.backend.as_deref().ok_or("Backend unavailable")?;
    let id = required_str(args, "sessionId")?;
    validate_session_uuid(id).map_err(|_| "Invalid history session ID")?;
    match command {
        "read_history_reference_image" => {
            let name = required_str(args, "fileName")?;
            let image = read_image(core, id, name)?;
            ensure_desktop(host)?;
            Ok(image)
        }
        "delete_history_reference_image" => {
            let sequence = args["sequence"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("Invalid image sequence")?;
            let Some(entry) = core.history_entry(id).map_err(|e| e.to_string())? else {
                return Ok(Value::Null);
            };
            let Some(reference) = entry.references.iter().find(|r| r.sequence == sequence) else {
                return Ok(json!(entry));
            };
            if reference.kind != HistoryReferenceKind::Image {
                return Err("Not a history image".into());
            }
            let Some(name) = reference.stored_file.as_deref() else {
                return Ok(json!(entry));
            };
            let path = history_material_file_path(core.data_dir(), id, name)
                .ok_or("Invalid history image filename")?;
            check_parents(core.data_dir(), &path)?;
            let updated = core
                .delete_history_reference_image(id, sequence)
                .map_err(|e| e.to_string())?;
            Ok(json!(updated))
        }
        "export_audio_recording" => export(host, core, id),
        "retranscribe_recording" => {
            let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
            let result = runtime.block_on(retranscribe_recording_with_path(
                core,
                id.to_owned(),
                |session| {
                    find_recording_file(core.data_dir(), session)
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| "historyRetranscribeMissing".into())
                },
            ))?;
            Ok(json!(result))
        }
        _ => unreachable!(),
    }
}

// Core owns the archive names. Reject redirected directories even for deletion,
// where a missing file must still allow Core to clear the stale reference.
fn check_parents(root: &Path, path: &Path) -> Result<(), String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "Invalid archive path")?;
    let mut current = root.to_path_buf();
    for component in relative.parent().ok_or("Invalid archive path")? {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            _ => return Err("Invalid archive directory".into()),
        }
    }
    Ok(())
}

fn open_archive(root: &Path, path: &Path) -> Result<Option<File>, String> {
    check_parents(root, path)?;
    let unavailable = "Archive unavailable";
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        _ => return Err(unavailable.into()),
    }
    let mut options = OpenOptions::new();
    options
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(unavailable.into()),
    };
    let opened = file.metadata().map_err(|_| unavailable)?;
    check_parents(root, path)?;
    let current = fs::symlink_metadata(path).map_err(|_| unavailable)?;
    if !opened.is_file() || opened.dev() != current.dev() || opened.ino() != current.ino() {
        return Err(unavailable.into());
    }
    Ok(Some(file))
}

fn read_image(core: &OpenLessBackend, id: &str, name: &str) -> Result<Value, String> {
    let path = history_material_file_path(core.data_dir(), id, name)
        .ok_or("Invalid history image filename")?;
    let mime = history_material_mime(name).ok_or("Invalid history image type")?;
    let Some(entry) = core.history_entry(id).map_err(|e| e.to_string())? else {
        return Ok(Value::Null);
    };
    if !entry
        .references
        .iter()
        .any(|r| r.kind == HistoryReferenceKind::Image && r.stored_file.as_deref() == Some(name))
    {
        return Ok(Value::Null);
    }
    let Some(file) = open_archive(core.data_dir(), &path)? else {
        return Ok(Value::Null);
    };
    let limit = openless_core::dictation_references::MAX_BYTES;
    let size = file
        .metadata()
        .map_err(|_| "Cannot inspect history image")?
        .len();
    if size == 0 || size > limit {
        return Ok(Value::Null);
    }
    let mut bytes = Vec::new();
    file.take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read history image")?;
    if bytes.len() as u64 != size {
        return Ok(Value::Null);
    }
    image_url(mime, bytes)
}

fn image_url(mime: &str, bytes: Vec<u8>) -> Result<Value, String> {
    use openless_core::ask_attachment::{
        decode_image, AttachmentContent, AttachmentPreview, AttachmentRegistry, FileKind, ImageMime,
    };
    let kind = match mime {
        "image/png" => FileKind::Png,
        "image/jpeg" => FileKind::Jpeg,
        _ => return Ok(Value::Null),
    };
    // Core applies pixel and allocation limits and compacts large inputs before IPC.
    let Ok(image) = decode_image(kind, bytes) else {
        return Ok(Value::Null);
    };
    if image.mime() == ImageMime::Png {
        return Ok(Value::String(format!(
            "data:image/png;base64,{}",
            encode_base64_standard(image.bytes())
        )));
    }
    // The desktop icon decoder accepts PNG. Use Core's PNG preview in an isolated,
    // memory-only scope without registering anything with the user's Ask session.
    let registry = AttachmentRegistry::default();
    let scope = registry.open_conversation("history-preview");
    let pending = scope
        .begin_file("image.jpg".into(), FileKind::Jpeg)
        .map_err(|e| e.to_string())?;
    let metadata = pending
        .finish(Ok(AttachmentContent::Image(image)))
        .ok_or("Image preview unavailable")?;
    match scope
        .preview(&metadata.attachment_id)
        .map_err(|e| e.to_string())?
    {
        Some(AttachmentPreview::Image { data_base64, .. }) => Ok(Value::String(format!(
            "data:image/png;base64,{data_base64}"
        ))),
        _ => Ok(Value::Null),
    }
}

fn export(host: &Host, core: &OpenLessBackend, id: &str) -> Result<Value, String> {
    let recording = || {
        let entry = core
            .history_entry(id)
            .map_err(|e| e.to_string())?
            .ok_or("Recording unavailable")?;
        if entry.has_audio_recording != Some(true)
            || core
                .snapshot()
                .dictation
                .session_id
                .is_some_and(|active| active.to_string() == id)
        {
            return Err("Recording unavailable".to_owned());
        }
        Ok(entry.source)
    };
    let source = recording()?;
    let filename = format!("openless-recording-{id}.wav");
    let configured = core.get_preferences().quick_note_export_directory;
    let automatic = source == HistorySource::QuickNote && !configured.trim().is_empty();
    let destination = if automatic {
        let directory = Path::new(configured.trim());
        if !directory.is_absolute() {
            return Err("Export directory must be absolute".into());
        }
        directory.join(&filename)
    } else {
        let Some(path) = system::pick(system::Picker::Save {
            file_name: &filename,
            filter: "WAV audio (*.wav)",
        })?
        else {
            return Ok(Value::Null);
        };
        path
    };
    ensure_desktop(host)?;
    if recording()? != source {
        return Err("Recording changed".into());
    }
    let path = find_recording_file(core.data_dir(), id)
        .map_err(|e| e.to_string())?
        .ok_or("Recording unavailable")?;
    let mut file = open_archive(core.data_dir(), &path)?.ok_or("Recording unavailable")?;
    let length = openless_core::audio::canonical_archive_pcm_len(&mut file)
        .map_err(|_| "Invalid recording")?;
    if length == 0 {
        return Err("Empty recording".into());
    }
    let failed = "Recording export failed";
    if automatic {
        fs::create_dir_all(destination.parent().ok_or(failed)?).map_err(|_| failed)?;
    }
    let destination = openless_linux_host::validate_save_path(&destination).map_err(|_| failed)?;
    if destination == path.canonicalize().map_err(|_| failed)? {
        return Err("Cannot replace the original recording".into());
    }
    let parent = destination.parent().ok_or(failed)?;
    let mut output = tempfile::NamedTempFile::new_in(parent).map_err(|_| failed)?;
    let archive_size = file.metadata().map_err(|_| failed)?.len();
    file.rewind().map_err(|_| failed)?;
    let copied =
        io::copy(&mut file.take(archive_size + 1), output.as_file_mut()).map_err(|_| failed)?;
    if copied != archive_size
        || openless_core::audio::canonical_archive_pcm_len(output.as_file_mut()).ok()
            != Some(length)
    {
        return Err(failed.into());
    }
    output.as_file().sync_all().map_err(|_| failed)?;
    ensure_desktop(host)?;
    if recording()? != source
        || (automatic && core.get_preferences().quick_note_export_directory != configured)
    {
        return Err("Recording or export directory changed".into());
    }
    output.persist(&destination).map_err(|_| failed)?;
    Ok(json!(destination))
}
