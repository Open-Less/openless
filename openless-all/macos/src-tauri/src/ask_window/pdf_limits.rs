use std::io;

const PDF_WORKER_MEMORY: usize = 512 * 1024 * 1024;
const PDF_WORKER_CPU_SECONDS: u64 = 5;

pub fn install_pdf_worker_limits() -> io::Result<()> {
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
    let memory_limit = pdf_worker_address_limit()?;
    set(libc::RLIMIT_AS as _, memory_limit, memory_limit)?;
    set(
        libc::RLIMIT_CPU as _,
        PDF_WORKER_CPU_SECONDS as _,
        (PDF_WORKER_CPU_SECONDS + 1) as _,
    )
}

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
