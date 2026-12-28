use std::{io, process::Stdio};
use tokio::process::{Child, Command};

pub(super) struct Process {
    child: Option<Child>,
    // Closing the last job handle terminates native SDK descendants as well.
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
}

impl Process {
    pub(super) fn spawn(
        backend: &str,
        program: Option<&std::path::Path>,
    ) -> io::Result<(Self, super::Pipes)> {
        let executable = match program {
            Some(path) => path.to_owned(),
            None => std::env::current_exe()?,
        };
        let mut command = Command::new(executable);
        command
            .arg(super::WORKER_FLAG)
            .arg(backend)
            .arg(std::process::id().to_string())
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
        let mut child = command.spawn()?;
        // No request (hence no SDK load) until the child belongs to our job.
        #[cfg(windows)]
        let job = attach_job(&child)?;
        let pipes = super::Pipes {
            input: child.stdin.take().expect("piped stdin"),
            output: child.stdout.take().expect("piped stdout"),
        };
        Ok((
            Self {
                child: Some(child),
                #[cfg(windows)]
                _job: job,
            },
            pipes,
        ))
    }

    pub(super) fn running(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        #[cfg(unix)]
        if let Some(id) = child.id() {
            // SAFETY: our unreaped child leads the dedicated process group.
            unsafe {
                libc::kill(-(id as i32), libc::SIGKILL);
            }
        }
        let _ = child.start_kill();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = child.wait().await;
            });
        }
        // Outside a runtime Tokio registers dropped children for reaping.
    }
}

#[cfg(windows)]
fn attach_job(child: &Child) -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HANDLE,
            System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
                SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            },
        },
    };
    let process = child
        .raw_handle()
        .ok_or_else(|| io::Error::other("worker already exited"))?;
    // SAFETY: the job is a fresh owned handle. The child process handle is
    // borrowed only for this call. The limits buffer lives through the call.
    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).map_err(io::Error::other)?;
        let owned = OwnedHandle::from_raw_handle(job.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
        .map_err(io::Error::other)?;
        AssignProcessToJobObject(job, HANDLE(process)).map_err(io::Error::other)?;
        Ok(owned)
    }
}
