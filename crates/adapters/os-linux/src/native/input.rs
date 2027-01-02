use openless_dictation_contract::{HostError, Key, Side};
use openless_os_common::Input;
use std::sync::{Mutex, OnceLock};
use std::{sync::mpsc, thread, time::Duration};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xinput::{ConnectionExt as _, Device, EventMask, XIEventMask},
        xproto::{ConnectionExt as _, GrabMode, ModMask},
    },
};

static STOP: Mutex<Option<(mpsc::Sender<()>, thread::JoinHandle<()>)>> = Mutex::new(None);
pub fn input() -> &'static Input {
    static INPUT: OnceLock<Input> = OnceLock::new();
    INPUT.get_or_init(|| Input::new(start, stop))
}
fn stop() {
    if let Some((sender, handle)) = STOP.lock().unwrap().take() {
        let _ = sender.send(());
        let _ = handle.join();
    }
}
fn key(sym: u32) -> Option<Key> {
    Some(match sym {
        0xffe1 => Key::Shift(Side::Left),
        0xffe2 => Key::Shift(Side::Right),
        0xffe3 => Key::Control(Side::Left),
        0xffe4 => Key::Control(Side::Right),
        0xffe9 => Key::Alt(Side::Left),
        0xffea | 0xfe03 => Key::Alt(Side::Right),
        0xffeb => Key::Meta(Side::Left),
        0xffec => Key::Meta(Side::Right),
        0xff1b => Key::Escape,
        0xff0d => Key::Named("Enter".into()),
        0xff09 => Key::Named("Tab".into()),
        32 => Key::Named("Space".into()),
        0xffbe..=0xffc9 => Key::Named(format!("F{}", sym - 0xffbd)),
        33..=126 => Key::Named((sym as u8 as char).to_ascii_uppercase().to_string()),
        _ => return None,
    })
}
fn start() -> Result<(), HostError> {
    use HostError::Unavailable;
    if super::wayland() {
        return Err(HostError::Unsupported);
    }
    let (bus, screen) = x11rb::connect(None).map_err(|_| Unavailable)?;
    let setup = bus.setup();
    let root = setup.roots[screen].root;
    let first = setup.min_keycode;
    let map = bus
        .get_keyboard_mapping(first, setup.max_keycode - first + 1)
        .map_err(|_| Unavailable)?
        .reply()
        .map_err(|_| Unavailable)?;
    let width = map.keysyms_per_keycode as usize;
    let escape = map
        .keysyms
        .chunks(width)
        .position(|syms| syms[0] == 0xff1b)
        .map(|i| i as u8 + first)
        .ok_or(Unavailable)?;
    let enter = map
        .keysyms
        .chunks(width)
        .position(|syms| syms[0] == 0xff0d)
        .map(|i| i as u8 + first);
    bus.xinput_xi_query_version(2, 0)
        .map_err(|_| Unavailable)?
        .reply()
        .map_err(|_| Unavailable)?;
    let mask = EventMask {
        deviceid: Device::ALL_MASTER.into(),
        mask: vec![XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE],
    };
    bus.xinput_xi_select_events(root, &[mask])
        .map_err(|_| Unavailable)?
        .check()
        .map_err(|_| HostError::PermissionDenied)?;
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let mut grabbed = false;
        let mut return_grabbed = false;
        loop {
            let active = input().is_recording();
            if active && !grabbed {
                grabbed = bus
                    .grab_key(
                        false,
                        root,
                        ModMask::ANY,
                        escape,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                    )
                    .is_ok_and(|c| c.check().is_ok());
                if !grabbed {
                    input().disconnected(HostError::ShortcutConflict);
                    break;
                }
            } else if !active && grabbed {
                let _ = bus.ungrab_key(escape, root, ModMask::ANY);
                let _ = bus.flush();
                grabbed = false;
            }
            // Match unmodified Return only. Modified key pairs belong to the foreground app.
            if let Some(enter) = enter
                && return_grabbed != input().consumes_enter()
            {
                let plain = ModMask::from(0u16);
                if return_grabbed {
                    let _ = bus.ungrab_key(enter, root, plain);
                    let _ = bus.flush();
                    return_grabbed = false;
                } else {
                    return_grabbed = bus
                        .grab_key(false, root, plain, enter, GrabMode::ASYNC, GrabMode::ASYNC)
                        .is_ok_and(|c| c.check().is_ok());
                    if !return_grabbed {
                        input().disconnected(HostError::ShortcutConflict);
                        break;
                    }
                }
            }
            match bus.poll_for_event() {
                Ok(Some(event)) => {
                    let (detail, pressed) = match event {
                        Event::XinputRawKeyPress(event) => (event.detail, true),
                        Event::XinputRawKeyRelease(event) => (event.detail, false),
                        _ => continue,
                    };
                    let Some(code) = detail.checked_sub(first.into()) else {
                        continue;
                    };
                    if let Some(k) = map
                        .keysyms
                        .get(code as usize * width)
                        .and_then(|sym| key(*sym))
                    {
                        input().dispatch(k, pressed);
                    }
                }
                Ok(None) => {
                    if !matches!(
                        rx.recv_timeout(Duration::from_millis(8)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        break;
                    }
                }
                Err(_) => {
                    input().disconnected(Unavailable);
                    break;
                }
            }
        }
    });
    *STOP.lock().unwrap() = Some((tx, handle));
    Ok(())
}
