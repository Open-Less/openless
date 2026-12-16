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
            let self_pid = std::process::id() as i32;
            if foreground_pid <= 0 || foreground_pid == self_pid {
                return None;
            }
            let foreground_app = metadata(&front);
            let running: Retained<AnyObject> = msg_send_id![&*workspace, runningApplications];
            let count: usize = msg_send![&*running, count];
            let apps = (0..count.min(128)).filter_map(|index| {
                let app: Retained<AnyObject> = msg_send_id![&*running, objectAtIndex: index];
                let pid: i32 = msg_send![&*app, processIdentifier];
                let policy: isize = msg_send![&*app, activationPolicy];
                (pid > 0 && pid != self_pid && pid != foreground_pid && policy == 0)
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

pub(super) fn foreground_pid() -> Option<u32> {
    objc2::rc::autoreleasepool(|_| {
        crate::selection::current_front_app_pid().and_then(|pid| pid.try_into().ok())
    })
}

pub(super) fn metadata_for_pid(pid: u32) -> Option<openless_core::ask_context::AppMetadata> {
    let app = app_identity(pid)?;
    openless_core::ask_context::AppMetadata::new(app.name.as_deref()?, app.bundle_id.as_deref())
}

struct AppIdentity {
    name: Option<String>,
    bundle_id: Option<String>,
}

fn app_identity(pid: u32) -> Option<AppIdentity> {
    use objc2::{
        msg_send,
        rc::autoreleasepool,
        runtime::{AnyClass, AnyObject},
    };
    use std::ffi::CStr;

    unsafe fn string(object: *mut AnyObject) -> Option<String> {
        if object.is_null() {
            return None;
        }
        let bytes: *const std::ffi::c_char = msg_send![object, UTF8String];
        (!bytes.is_null()).then(|| CStr::from_ptr(bytes).to_string_lossy().into_owned())
    }

    autoreleasepool(|_| unsafe {
        let class = AnyClass::get("NSRunningApplication")?;
        let application: *mut AnyObject =
            msg_send![class, runningApplicationWithProcessIdentifier: pid as i32];
        if application.is_null() {
            return None;
        }
        let name: *mut AnyObject = msg_send![application, localizedName];
        let bundle: *mut AnyObject = msg_send![application, bundleIdentifier];
        Some(AppIdentity {
            name: string(name),
            bundle_id: string(bundle),
        })
    })
}

use block2::RcBlock;
use objc2::{
    msg_send,
    runtime::{AnyClass, AnyObject},
};
use std::sync::atomic::{AtomicU64, Ordering};
static SPACE_EPOCH: AtomicU64 = AtomicU64::new(0);

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSWorkspaceActiveSpaceDidChangeNotification: *const AnyObject;
}

pub(super) fn observe_spaces() {
    unsafe {
        let Some(workspace_class) = AnyClass::get("NSWorkspace") else {
            return;
        };
        let workspace: *mut AnyObject = msg_send![workspace_class, sharedWorkspace];
        let center: *mut AnyObject = msg_send![workspace, notificationCenter];
        let observer = RcBlock::new(|_: *mut AnyObject| {
            SPACE_EPOCH.fetch_add(1, Ordering::AcqRel);
        });
        let _: *mut AnyObject = msg_send![
            center, addObserverForName: NSWorkspaceActiveSpaceDidChangeNotification,
            object: std::ptr::null::<AnyObject>(), queue: std::ptr::null::<AnyObject>(),
            usingBlock: &*observer
        ];
    }
}

pub(super) fn space_epoch() -> u64 {
    SPACE_EPOCH.load(Ordering::Acquire)
}
