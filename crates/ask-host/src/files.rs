use std::{
    ffi::OsStr,
    fs::OpenOptions,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use openless_core::ask_attachment::{
    decode_image, pdf, AttachmentContent, AttachmentError, AttachmentMetadata, AttachmentScope,
    FileKind, PendingAttachment,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::watch,
};

const PDF_WORKER_FLAG: &str = "--openless-ask-pdf-worker";
const PDF_WORKER_MEMORY: usize = 512 * 1024 * 1024;
const PDF_WORKER_CPU_SECONDS: u64 = 5;
const PDF_WORKER_TIMEOUT: Duration = Duration::from_secs(8);

pub async fn load_selected(
    scope: &AttachmentScope,
    path: PathBuf,
) -> Result<AttachmentMetadata, AttachmentError> {
    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or(AttachmentError::UnsupportedFile)?;
    if name.chars().any(char::is_control) {
        return Err(AttachmentError::UnsupportedFile);
    }
    let kind = crate::attachments::kind(name)?;
    let pending = scope.begin_file(name.to_owned(), kind)?;
    let result = process_file(&pending, kind, path).await;
    let metadata = pending.finish(result).ok_or(AttachmentError::Cancelled)?;
    if let Some(error) = &metadata.error {
        scope.remove(&metadata.attachment_id);
        return Err(error.code);
    }
    Ok(metadata)
}

enum ReadAttachmentFile {
    Pdf(Vec<u8>),
    Image(openless_core::ask_attachment::VerifiedImage),
}

async fn process_file(
    pending: &PendingAttachment,
    kind: FileKind,
    path: PathBuf,
) -> Result<AttachmentContent, AttachmentError> {
    let permit = Arc::new(pending.processing_slot().await?);
    let blocking_permit = permit.clone();
    let cancellation = pending.cancellation();
    let file = tokio::task::spawn_blocking(move || {
        let _permit = blocking_permit;
        let bytes = read_selected_file(&path, kind, &cancellation)?;
        check_cancelled(&cancellation)?;
        match kind {
            FileKind::Pdf => Ok(ReadAttachmentFile::Pdf(bytes)),
            FileKind::Png | FileKind::Jpeg => {
                decode_image(kind, bytes).map(ReadAttachmentFile::Image)
            }
        }
    })
    .await
    .map_err(|_| AttachmentError::FileUnreadable)??;
    check_cancelled(&pending.cancellation())?;
    match file {
        ReadAttachmentFile::Image(image) => Ok(AttachmentContent::Image(image)),
        ReadAttachmentFile::Pdf(bytes) => parse_pdf(bytes, pending.cancellation())
            .await
            .map(AttachmentContent::Pdf),
    }
}

fn read_selected_file(
    path: &Path,
    kind: FileKind,
    cancellation: &watch::Receiver<()>,
) -> Result<Vec<u8>, AttachmentError> {
    check_cancelled(cancellation)?;
    let mut options = OpenOptions::new();
    options.read(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options
        .open(path)
        .map_err(|_| AttachmentError::FileUnreadable)?;
    let metadata = file
        .metadata()
        .map_err(|_| AttachmentError::FileUnreadable)?;
    if !metadata.is_file() {
        return Err(AttachmentError::FileUnreadable);
    }
    let max_bytes = kind.max_bytes();
    let too_large = match kind {
        FileKind::Pdf => AttachmentError::PdfTooLarge,
        FileKind::Png | FileKind::Jpeg => AttachmentError::ImageTooLarge,
    };
    if metadata.len() > max_bytes as u64 {
        return Err(too_large);
    }
    let mut file = file.take((max_bytes + 1) as u64);
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    let mut chunk = [0u8; 64 * 1024];
    loop {
        check_cancelled(cancellation)?;
        match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) if count <= max_bytes - bytes.len() => {
                bytes.extend_from_slice(&chunk[..count])
            }
            Ok(_) => return Err(too_large),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(AttachmentError::FileUnreadable),
        }
    }
    Ok(bytes)
}

fn check_cancelled(cancellation: &watch::Receiver<()>) -> Result<(), AttachmentError> {
    cancellation
        .has_changed()
        .map(|_| ())
        .map_err(|_| AttachmentError::Cancelled)
}

async fn parse_pdf(
    bytes: Vec<u8>,
    mut cancellation: watch::Receiver<()>,
) -> Result<pdf::PdfText, AttachmentError> {
    check_cancelled(&cancellation)?;
    let executable = std::env::current_exe().map_err(|_| AttachmentError::PdfUnavailable)?;
    let mut command = Command::new(executable);
    command
        .arg(PDF_WORKER_FLAG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    #[cfg(target_os = "macos")]
    command.env("MallocNanoZone", "0");
    #[cfg(windows)]
    command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);

    let mut child = command
        .spawn()
        .map_err(|_| AttachmentError::PdfUnavailable)?;
    let mut input = child.stdin.take().ok_or(AttachmentError::PdfUnavailable)?;
    let output = child.stdout.take().ok_or(AttachmentError::PdfUnavailable)?;

    let exchange = async {
        let write = async move {
            match input.write_all(&bytes).await {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
                Err(_) => Err(AttachmentError::PdfUnavailable),
            }
        };
        let read = async move {
            let mut buffer = Vec::new();
            output
                .take((pdf::MAX_WORKER_REPLY_BYTES + 1) as u64)
                .read_to_end(&mut buffer)
                .await
                .map_err(|_| AttachmentError::PdfUnavailable)?;
            if buffer.len() > pdf::MAX_WORKER_REPLY_BYTES {
                return Err(AttachmentError::PdfTooLarge);
            }
            Ok(buffer)
        };
        let ((), reply) = tokio::try_join!(write, read)?;
        let status = child
            .wait()
            .await
            .map_err(|_| AttachmentError::PdfUnavailable)?;
        if !status.success() {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                match status.signal() {
                    Some(libc::SIGXCPU | libc::SIGKILL) => {
                        return Err(AttachmentError::PdfTimedOut)
                    }
                    Some(_) => return Err(AttachmentError::PdfInvalid),
                    None => {}
                }
            }
            return Err(AttachmentError::PdfUnavailable);
        }
        pdf::read_worker_reply(&reply)
    };
    let result = tokio::select! {
        biased;
        _ = cancellation.changed() => Err(AttachmentError::Cancelled),
        result = tokio::time::timeout(PDF_WORKER_TIMEOUT, exchange) => {
            result.unwrap_or(Err(AttachmentError::PdfTimedOut))
        }
    };
    if result.is_err() && matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill().await;
    }
    result
}

pub fn run_pdf_worker_if_requested() -> Option<i32> {
    if std::env::args_os().nth(1).as_deref() != Some(OsStr::new(PDF_WORKER_FLAG)) {
        return None;
    }
    let limits = install_pdf_worker_limits().map_err(|_| AttachmentError::PdfUnavailable);
    let mut stdout = io::stdout().lock();
    let result = pdf::write_worker_reply(limits, io::stdin().lock(), &mut stdout)
        .and_then(|()| std::io::Write::flush(&mut stdout));
    Some(if result.is_ok() { 0 } else { 1 })
}

#[cfg(unix)]
fn install_pdf_worker_limits() -> io::Result<()> {
    fn set(resource: libc::c_int, soft: libc::rlim_t, hard: libc::rlim_t) -> io::Result<()> {
        let mut inherited = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if unsafe { libc::getrlimit(resource as _, &mut inherited) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let limit = libc::rlimit {
            rlim_cur: soft.min(inherited.rlim_cur),
            rlim_max: hard.min(inherited.rlim_max),
        };
        if unsafe { libc::setrlimit(resource as _, &limit) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    set(libc::RLIMIT_CORE as _, 0, 0)?;
    #[cfg(target_os = "macos")]
    let memory_limit = pdf_worker_address_limit()?;
    #[cfg(not(target_os = "macos"))]
    let memory_limit = PDF_WORKER_MEMORY as libc::rlim_t;
    set(libc::RLIMIT_AS as _, memory_limit, memory_limit)?;
    set(
        libc::RLIMIT_CPU as _,
        PDF_WORKER_CPU_SECONDS as _,
        (PDF_WORKER_CPU_SECONDS + 1) as _,
    )
}

#[cfg(target_os = "macos")]
fn pdf_worker_address_limit() -> io::Result<libc::rlim_t> {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    let count = unsafe {
        libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if count != size {
        return Err(io::Error::last_os_error());
    }
    let baseline = unsafe { info.assume_init() }.pti_virtual_size;
    baseline
        .checked_add(PDF_WORKER_MEMORY as u64)
        .ok_or_else(|| io::Error::other("PDF worker address space limit overflow"))
}

#[cfg(windows)]
fn install_pdf_worker_limits() -> io::Result<()> {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::CloseHandle,
            System::{
                JobObjects::{
                    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
                    JOB_OBJECT_LIMIT_PROCESS_TIME,
                },
                Threading::GetCurrentProcess,
            },
        },
    };

    let result = unsafe {
        CreateJobObjectW(None, PCWSTR::null()).and_then(|job| {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY
                | JOB_OBJECT_LIMIT_PROCESS_TIME
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            limits.ProcessMemoryLimit = PDF_WORKER_MEMORY;
            limits.BasicLimitInformation.ActiveProcessLimit = 1;
            limits.BasicLimitInformation.PerProcessUserTimeLimit =
                PDF_WORKER_CPU_SECONDS as i64 * 10_000_000;
            let result = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
            .and_then(|()| AssignProcessToJobObject(job, GetCurrentProcess()));
            let _ = CloseHandle(job);
            result
        })
    };
    result.map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_worker_resource_bounds_match_contract() {
        assert_eq!(PDF_WORKER_FLAG, "--openless-ask-pdf-worker");
        assert_eq!(PDF_WORKER_MEMORY, 512 * 1024 * 1024);
        assert_eq!(PDF_WORKER_CPU_SECONDS, 5);
        assert_eq!(PDF_WORKER_TIMEOUT, Duration::from_secs(8));
    }

    #[tokio::test]
    async fn load_selected_rejects_control_characters_and_unsupported_extensions() {
        let registry = openless_core::ask_attachment::AttachmentRegistry::default();
        let scope = registry.open_conversation("invalid-selection");
        let bad_name = load_selected(&scope, PathBuf::from("bad\nname.pdf")).await;
        assert_eq!(bad_name.unwrap_err(), AttachmentError::UnsupportedFile);
        let bad_ext = load_selected(&scope, PathBuf::from("archive.zip")).await;
        assert_eq!(bad_ext.unwrap_err(), AttachmentError::UnsupportedFile);
        assert!(scope.list().unwrap().is_empty());
    }
}
