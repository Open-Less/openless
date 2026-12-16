pub(super) fn architecture() -> &'static str {
    std::env::consts::ARCH
}

pub(super) fn system_version() -> Option<String> {
    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(version: *mut Version) -> i32;
    }
    let mut version = Version {
        size: std::mem::size_of::<Version>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    (unsafe { RtlGetVersion(&mut version) } == 0)
        .then(|| format!("{}.{}.{}", version.major, version.minor, version.build))
}

use openless_core::ask_context::DesktopAppScope;
use openless_core::ask_context::{AppMetadata, DesktopApps};
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::{CloseHandle, BOOL, HWND, LPARAM},
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowThreadProcessId, IsIconic,
            IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
        },
    },
};

pub(super) fn capture(expected_pid: u32) -> Option<(Option<AppMetadata>, Option<DesktopApps>)> {
    unsafe {
        let window = GetForegroundWindow();
        let foreground_pid = window_pid(window)?;
        let self_pid = std::process::id();
        if foreground_pid != expected_pid || foreground_pid == self_pid {
            return None;
        }
        let foreground_app = metadata(foreground_pid);
        let mut scan = WindowScan {
            foreground_pid,
            self_pid,
            checked: 0,
            owners: Vec::new(),
        };
        let enumeration = EnumWindows(
            Some(collect_window),
            LPARAM(&mut scan as *mut WindowScan as isize),
        );
        let desktop_apps = (enumeration.is_ok() || scan.checked >= 128).then(|| {
            DesktopApps::new(
                DesktopAppScope::VisibleOrMinimizedWindowOwners,
                scan.owners.into_iter().filter_map(|pid| metadata(pid)),
            )
        });
        (GetForegroundWindow() == window && window_pid(window) == Some(foreground_pid))
            .then_some((foreground_app, desktop_apps))
    }
}

struct WindowScan {
    foreground_pid: u32,
    self_pid: u32,
    checked: usize,
    owners: Vec<u32>,
}

unsafe extern "system" fn collect_window(window: HWND, state: LPARAM) -> BOOL {
    let scan = &mut *(state.0 as *mut WindowScan);
    if scan.checked >= 128 {
        return BOOL(0);
    }
    scan.checked += 1;
    if !IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() {
        return BOOL(1);
    }
    if GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
        return BOOL(1);
    }
    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4).is_err()
        || cloaked != 0
    {
        return BOOL(1);
    }
    if let Some(pid) = window_pid(window) {
        if pid != scan.self_pid && pid != scan.foreground_pid && !scan.owners.contains(&pid) {
            scan.owners.push(pid);
        }
    }
    BOOL(1)
}

unsafe fn window_pid(window: HWND) -> Option<u32> {
    if window.0.is_null() {
        return None;
    }
    let mut pid = 0;
    (GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid != 0).then_some(pid)
}

unsafe fn metadata(pid: u32) -> Option<AppMetadata> {
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let result = QueryFullProcessImageNameW(
        process,
        PROCESS_NAME_WIN32,
        PWSTR(buffer.as_mut_ptr()),
        &mut length,
    );
    let _ = CloseHandle(process);
    result.ok()?;
    let path = String::from_utf16_lossy(buffer.get(..length as usize)?);
    AppMetadata::new(path.rsplit(['/', '\\']).next()?, None)
}

pub(super) fn foreground_pid() -> Option<u32> {
    unsafe { window_pid(GetForegroundWindow()) }
}

pub(super) fn metadata_for_pid(pid: u32) -> Option<AppMetadata> {
    unsafe { metadata(pid) }
}
