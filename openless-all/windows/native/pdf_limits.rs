use std::io;

const PDF_WORKER_MEMORY: usize = 512 * 1024 * 1024;
const PDF_WORKER_CPU_SECONDS: u64 = 5;

pub fn install_pdf_worker_limits() -> io::Result<()> {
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
