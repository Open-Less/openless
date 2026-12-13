//! macOS native window & font integration for the disposable capsule helper.
use super::{same, Slot};
use eframe::egui;
use objc2::{
    msg_send,
    rc::autoreleasepool,
    runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Imp, Sel},
    sel, ClassType,
};
use objc2_app_kit::{NSApplication, NSPanel, NSView, NSWindow};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::OnceLock;

pub fn desktop_viewport() -> egui::ViewportBuilder {
    let viewport = egui::ViewportBuilder::default();
    let Some(_main_thread) = MainThreadMarker::new() else {
        return viewport;
    };
    // AppKit returns logical points, excluding the menu bar and Dock. Size
    // the full-content window before Glow allocates its first drawable.
    let work_area = autoreleasepool(|_| unsafe {
        let class = AnyClass::get("NSScreen")?;
        let mut screen: *mut AnyObject = msg_send![class, mainScreen];
        if screen.is_null() {
            let screens: *mut AnyObject = msg_send![class, screens];
            if screens.is_null() {
                return None;
            }
            screen = msg_send![screens, firstObject];
        }
        if screen.is_null() {
            return None;
        }
        let frame: NSRect = msg_send![screen, visibleFrame];
        let width = frame.size.width.floor() as f32;
        let height = frame.size.height.floor() as f32;
        (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
            .then_some(egui::vec2(width, height))
    });
    match work_area {
        Some(size) => viewport.with_inner_size(size.min(egui::vec2(1400.0, 900.0))),
        None => viewport,
    }
}

type InitWindow =
    unsafe extern "C" fn(*mut AnyObject, Sel, NSRect, usize, usize, Bool) -> *mut AnyObject;

struct Initializers {
    window: InitWindow,
    panel: InitWindow,
    panel_class: &'static AnyClass,
}
static INITIALIZERS: OnceLock<Initializers> = OnceLock::new();

extern "C" {
    fn object_setClass(object: *mut AnyObject, class: *const AnyClass) -> *const AnyClass;
}

unsafe extern "C" fn cannot_focus(_: &AnyObject, _: Sel) -> Bool {
    Bool::NO
}

unsafe extern "C" fn init_window(
    window: *mut AnyObject,
    selector: Sel,
    rect: NSRect,
    style: usize,
    backing: usize,
    deferred: Bool,
) -> *mut AnyObject {
    let init = INITIALIZERS.get().expect("window initializer installed");
    let original = (&*window).class();
    // Winit 0.30's allocated subclass has no ivars. Convert before either
    // NSWindow initialization or KVO registration, preserving AppKit's
    // internal observers and the delegate's effectiveAppearance observer.
    if original.name() == "WinitWindow"
        && original.instance_size() == NSWindow::class().instance_size()
        && original.instance_size() >= init.panel_class.instance_size()
    {
        object_setClass(window, init.panel_class);
        (init.panel)(window, selector, rect, style | (1 << 7), backing, deferred)
    } else {
        (init.window)(window, selector, rect, style, backing, deferred)
    }
}

pub fn configure_early() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mtm = MainThreadMarker::new().ok_or("capsule must start on the main thread")?;
    unsafe {
        let app = NSApplication::sharedApplication(mtm);
        let _: Bool = msg_send![&*app, setActivationPolicy: 1isize];
        let mut builder = ClassBuilder::new("OpenLessNativeCapsulePanel", NSPanel::class())
            .ok_or("native panel class already registered")?;
        builder.add_method(
            sel!(canBecomeKeyWindow),
            cannot_focus as unsafe extern "C" fn(_, _) -> _,
        );
        builder.add_method(
            sel!(canBecomeMainWindow),
            cannot_focus as unsafe extern "C" fn(_, _) -> _,
        );
        let selector = sel!(initWithContentRect:styleMask:backing:defer:);
        let window = NSWindow::class()
            .instance_method(selector)
            .ok_or("NSWindow initializer missing")?;
        let panel = NSPanel::class()
            .instance_method(selector)
            .ok_or("NSPanel initializer missing")?;
        INITIALIZERS
            .set(Initializers {
                window: std::mem::transmute::<Imp, InitWindow>(window.implementation()),
                panel: std::mem::transmute::<Imp, InitWindow>(panel.implementation()),
                panel_class: builder.register(),
            })
            .map_err(|_| "native panel initializer already installed")?;
        // Only the disposable helper uses this temporary hook. It is
        // removed as soon as eframe supplies the initialized native view.
        window.set_implementation(std::mem::transmute::<InitWindow, Imp>(init_window));
    }
    Ok(())
}

pub fn configure_event_loop(builder: &mut winit::event_loop::EventLoopBuilder<eframe::UserEvent>) {
    use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
    builder
        .with_activation_policy(ActivationPolicy::Accessory)
        .with_activate_ignoring_other_apps(false)
        .with_default_menu(false);
}

fn restore_initializer() {
    if let Some(init) = INITIALIZERS.get() {
        unsafe {
            NSWindow::class()
                .instance_method(sel!(initWithContentRect:styleMask:backing:defer:))
                .unwrap()
                .set_implementation(std::mem::transmute::<InitWindow, Imp>(init.window));
        }
    }
}

pub fn configure_native(
    cc: &eframe::CreationContext<'_>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    restore_initializer();
    if let RawWindowHandle::AppKit(handle) = cc.window_handle()?.as_raw() {
        unsafe {
            let view: *mut AnyObject = handle.ns_view.as_ptr().cast();
            let window: *mut AnyObject = msg_send![view, window];
            let panel: Bool = msg_send![window, isKindOfClass: NSPanel::class()];
            if !panel.as_bool() {
                return Err("winit window could not be initialized as a compatible NSPanel".into());
            }
            let _: () = msg_send![window, setLevel: 25isize];
            let _: () = msg_send![window, setCollectionBehavior: (1usize << 0) | (1usize << 8)];
            let _: () = msg_send![window, setHidesOnDeactivate: false];
        }
    }
    Ok(())
}

/// The system "reduce motion" setting, as WebView's `prefers-reduced-motion`.
pub fn reduce_motion() -> bool {
    let Some(class) = AnyClass::get("NSWorkspace") else {
        return false;
    };
    unsafe {
        let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
        if workspace.is_null() {
            return false;
        }
        let reduce: Bool = msg_send![workspace, accessibilityDisplayShouldReduceMotion];
        reduce.as_bool()
    }
}

/// Re-evaluate native screen coordinates even when the window currently ignores the mouse.
pub fn update_input_regions(
    window: &winit::window::Window,
    regions: &[egui::Rect],
    pixels_per_point: f32,
) {
    unsafe {
        if let Ok(handle) = window.window_handle() {
            if let RawWindowHandle::AppKit(handle) = handle.as_raw() {
                let view = &*handle.ns_view.as_ptr().cast::<NSView>();
                if let Some(native) = view.window() {
                    let point: NSPoint =
                        msg_send![&*native as &NSWindow, mouseLocationOutsideOfEventStream];
                    let factor = window.scale_factor() as f32 / pixels_per_point;
                    let height = window.inner_size().height as f32 / pixels_per_point;
                    let point =
                        egui::pos2(point.x as f32 * factor, height - point.y as f32 * factor);
                    let _ =
                        window.set_cursor_hittest(regions.iter().any(|rect| rect.contains(point)));
                }
            }
        }
    }
}

/// `--ol-font-sans` (system-ui, -apple-system, 'PingFang SC', 'Microsoft
/// YaHei') followed by the system fallbacks for Hangul and symbols.
pub fn font_slots() -> Vec<Slot> {
    // PingFang SC ships as an on-demand font asset; the UI copy
    // (PingFangUI.ttc) uses an outline format egui cannot draw.
    let pingfang = std::fs::read_dir("/System/Library/AssetsV2")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|kind| {
            kind.file_name()
                .to_string_lossy()
                .starts_with("com_apple_MobileAsset_Font")
        })
        .flat_map(|kind| {
            std::fs::read_dir(kind.path())
                .into_iter()
                .flatten()
                .flatten()
        })
        .map(|asset| asset.path().join("AssetData/PingFang.ttc"))
        .find(|path| path.is_file());
    let mut slots = vec![same("/System/Library/Fonts/SFNS.ttf", [0; 3])];
    slots.extend(pingfang.map(|path| same(path, [3, 7, 11])));
    slots.push(same(
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        [0, 0, 2],
    ));
    slots.push(same(
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        [0, 2, 4],
    ));
    slots.push(same("/System/Library/Fonts/Apple Symbols.ttf", [0; 3]));
    slots
}

pub fn fallback_fonts(character: char) -> Vec<std::path::PathBuf> {
    let names: &[&str] = match character as u32 {
        0x0590..=0x05ff => &["SFHebrew.ttf", "ArialHB.ttc", "Supplemental/Arial.ttf"],
        0x0600..=0x06ff | 0x0750..=0x077f | 0x08a0..=0x08ff => {
            &["SFArabic.ttf", "GeezaPro.ttc", "NotoNastaliq.ttc"]
        }
        0x0900..=0x097f => &["Kohinoor.ttc", "Supplemental/Devanagari Sangam MN.ttc"],
        0x0980..=0x09ff => &["KohinoorBangla.ttc", "Supplemental/Bangla Sangam MN.ttc"],
        0x0b80..=0x0bff => &["Supplemental/Tamil Sangam MN.ttc", "Supplemental/Tamil MN.ttc"],
        0x0c00..=0x0c7f => &["KohinoorTelugu.ttc", "Supplemental/Telugu Sangam MN.ttc"],
        0x0e00..=0x0e7f => &["ThonburiUI.ttc", "Supplemental/Thonburi.ttc"],
        _ => return Vec::new(),
    };
    let directory = std::path::Path::new("/System/Library/Fonts");
    names.iter().map(|name| directory.join(name)).collect()
}
