use chrono::{DateTime, Utc};

#[derive(Debug, Clone)]
pub(crate) struct AppIdentity {
    pub(crate) name: Option<String>,
    pub(crate) bundle_id: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Invocation {
    pub(crate) invocation_id: uuid::Uuid,
    pub(crate) captured_at: DateTime<Utc>,
    pub(crate) foreground_pid: Option<u32>,
}

impl Invocation {
    pub(super) fn empty(captured_at: DateTime<Utc>) -> Self {
        Self {
            invocation_id: uuid::Uuid::new_v4(),
            captured_at,
            foreground_pid: None,
        }
    }
}

pub(super) struct Foreground {
    pub(super) pid: u32,
}

pub(super) struct Trigger {
    pub(super) captured_at: DateTime<Utc>,
    pub(super) foreground: Option<Foreground>,

    pub(super) screen: super::macos_window::ScreenPoint,
}

impl Trigger {
    pub(super) fn at_key_event(foreground: Option<Foreground>) -> Self {
        Self {
            captured_at: Utc::now(),
            foreground,

            screen: super::macos_window::ScreenPoint::capture(),
        }
    }

    pub(super) fn read(self) -> Invocation {
        let mut invocation = Invocation::empty(self.captured_at);
        let Some(foreground) = self
            .foreground
            .filter(|foreground| !super::native::own_process(foreground.pid))
        else {
            return invocation;
        };
        invocation.foreground_pid = Some(foreground.pid);
        invocation
    }
}

pub(super) fn foreground() -> Option<Foreground> {
    use objc2::{
        msg_send,
        rc::autoreleasepool,
        runtime::{AnyClass, AnyObject},
    };

    autoreleasepool(|_| unsafe {
        let class = AnyClass::get("NSWorkspace")?;
        let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
        let application: *mut AnyObject = msg_send![workspace, frontmostApplication];
        let pid: i32 = msg_send![application, processIdentifier];
        (pid > 0).then_some(Foreground { pid: pid as u32 })
    })
}

pub(super) fn app_identity(pid: u32) -> Option<AppIdentity> {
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
