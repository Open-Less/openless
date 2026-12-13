//! Native read-only device facts. No shell, automation script or input events.

pub(super) fn architecture() -> &'static str {
    {
        let mut arm64: i32 = 0;
        let mut size = std::mem::size_of_val(&arm64);
        if unsafe {
            libc::sysctlbyname(
                c"hw.optional.arm64".as_ptr(),
                (&mut arm64 as *mut i32).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        } == 0
            && arm64 == 1
        {
            return "aarch64";
        }
    }
    std::env::consts::ARCH
}

pub(super) fn system_version() -> Option<String> {
    let mut value = [0u8; 128];
    let mut size = value.len();
    let status = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            value.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && size > 1 && size <= value.len())
        .then(|| String::from_utf8_lossy(&value[..size - 1]).into_owned())
}

mod native {
    use objc2::{
        msg_send, msg_send_id,
        rc::{autoreleasepool, Retained},
        runtime::{AnyClass, AnyObject},
    };
    use openless_core::ask_context::DesktopAppScope;
    use openless_core::ask_context::{AppMetadata, DesktopApps};
    use std::ffi::CStr;

    pub(crate) fn capture() -> Option<(Option<AppMetadata>, Option<DesktopApps>)> {
        autoreleasepool(|_| unsafe {
            let workspace_class = AnyClass::get("NSWorkspace")?;
            let workspace: Retained<AnyObject> = msg_send_id![workspace_class, sharedWorkspace];
            let front: Option<Retained<AnyObject>> =
                msg_send_id![&*workspace, frontmostApplication];
            let front = front?;
            let foreground_pid: i32 = msg_send![&*front, processIdentifier];
            if foreground_pid <= 0 || super::super::native::own_process(foreground_pid as u32) {
                return None;
            }
            let foreground_app = metadata(&front);
            let running: Retained<AnyObject> = msg_send_id![&*workspace, runningApplications];
            let count: usize = msg_send![&*running, count];
            let apps = (0..count.min(128)).filter_map(|index| {
                let app: Retained<AnyObject> = msg_send_id![&*running, objectAtIndex: index];
                let pid: i32 = msg_send![&*app, processIdentifier];
                let policy: isize = msg_send![&*app, activationPolicy];
                (pid > 0 && pid != foreground_pid && policy == 0
                    && !super::super::native::own_process(pid as u32))
                    .then(|| metadata(&app))
                    .flatten()
            });
            let desktop_apps = DesktopApps::new(DesktopAppScope::OpenUserApps, apps);
            let current: Option<Retained<AnyObject>> =
                msg_send_id![&*workspace, frontmostApplication];
            let current_pid: i32 = msg_send![&*current?, processIdentifier];
            (foreground_pid == current_pid).then_some((foreground_app, Some(desktop_apps)))
        })
    }

    unsafe fn metadata(app: &AnyObject) -> Option<AppMetadata> {
        let name: Option<Retained<AnyObject>> = msg_send_id![app, localizedName];
        let app_id: Option<Retained<AnyObject>> = msg_send_id![app, bundleIdentifier];
        let name = name.as_deref().and_then(read_string);
        let app_id = app_id.as_deref().and_then(read_string);
        AppMetadata::new(name.as_deref().unwrap_or_default(), app_id.as_deref())
    }

    fn read_string(string: &AnyObject) -> Option<String> {
        let utf8: *const std::ffi::c_char = unsafe { msg_send![string, UTF8String] };
        (!utf8.is_null()).then(|| {
            unsafe { CStr::from_ptr(utf8) }
                .to_string_lossy()
                .into_owned()
        })
    }
}
pub(super) use native::capture;
