use super::{set_verified, Install, Registration, WindowsImeStatus};
use std::io;
use std::path::Path;
use windows::core::GUID;
use windows::Win32::Foundation::BOOL;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfiles, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, GUID_TFCAT_TIP_KEYBOARD, GUID_TFCAT_TIP_SPEECH,
};
use winreg::enums::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
};
use winreg::RegKey;

const SERVICE: GUID = GUID::from_u128(0x6b9f3f4f_5ee7_42d6_9c61_9f80b03a5d7d);
const PROFILE: GUID = GUID::from_u128(0x9b5f5e04_23f6_47da_9a26_d221f6c3f02e);
const SPEECH: u16 = 0xffff;
const RETIRED_KEYBOARD: u16 = 0x0804;

fn open(hive: &RegKey, path: &str, view: u32) -> io::Result<Option<RegKey>> {
    match hive.open_subkey_with_flags(path, KEY_READ | view) {
        Ok(key) => Ok(Some(key)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn inspect() -> io::Result<Registration> {
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let class = format!(r"Software\Classes\CLSID\{{{SERVICE:?}}}");
    let server = format!(r"{class}\InprocServer32");
    let native = open(&machine, &server, KEY_WOW64_64KEY)?;
    let wow = open(&machine, &server, KEY_WOW64_32KEY)?;
    let dll = |key: &Option<RegKey>| key.as_ref()?.get_value::<String, _>("").ok();
    let native_dll = dll(&native);
    let libraries_present = [&native_dll, &dll(&wow)].iter().all(|path| {
        path.as_deref().is_some_and(|value| {
            let file = Path::new(value);
            file.is_absolute() && file.is_file()
        })
    });
    let tip = format!(r"Software\Microsoft\CTF\TIP\{{{SERVICE:?}}}");
    let exists = |path: String| open(&machine, &path, KEY_WOW64_64KEY).map(|k| k.is_some());
    let language = |lang: u16| {
        exists(format!(
            r"{tip}\LanguageProfile\0x{lang:08x}\{{{PROFILE:?}}}"
        ))
    };
    let category = |id: GUID| {
        exists(format!(
            r"{tip}\Category\Category\{{{id:?}}}\{{{SERVICE:?}}}"
        ))
    };

    // Per-user language preferences are harmless. A duplicate COM class
    // can shadow the machine DLL for a normal (non-elevated) process.
    Ok(Registration {
        native_dll,
        libraries_present,
        any_entry: native.is_some() || wow.is_some() || exists(tip.clone())?,
        speech: language(SPEECH)? && category(GUID_TFCAT_TIP_SPEECH)?,
        capabilities: category(GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT)?
            && category(GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT)?,
        legacy_keyboard: language(RETIRED_KEYBOARD)? || category(GUID_TFCAT_TIP_KEYBOARD)?,
        user_override: open(&user, &class, KEY_WOW64_64KEY)?.is_some()
            || open(&user, &class, KEY_WOW64_32KEY)?.is_some(),
    })
}

// TSF profile calls are rare and can originate on an MTA worker. Never
// reuse an incompatible apartment or transfer an interface between threads.
fn profile(desired: Option<bool>) -> Result<bool, String> {
    std::thread::Builder::new()
        .name("openless-speech-profile".into())
        .spawn(move || {
            struct Apartment;
            impl Drop for Apartment {
                fn drop(&mut self) {
                    // SAFETY: the guard is created on this thread only after
                    // successful initialization, including S_FALSE.
                    unsafe { CoUninitialize() }
                }
            }
            // SAFETY: this fresh worker owns the STA until profiles drops.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
                .ok()
                .map_err(|e| e.to_string())?;
            let _apartment = Apartment;
            // SAFETY: the interface remains on this initializing thread.
            let profiles: ITfInputProcessorProfiles = unsafe {
                CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
            }
            .map_err(|e| e.to_string())?;
            let read = || {
                // SAFETY: the service and profile identifiers are immutable.
                unsafe { profiles.IsEnabledLanguageProfile(&SERVICE, SPEECH, &PROFILE) }
                    .map(|v| v.as_bool())
                    .map_err(|e| e.to_string())
            };
            let Some(value) = desired else {
                return read();
            };
            set_verified(value, read, |enable| {
                // SAFETY: this only updates the current user's speech profile.
                // We never activate a keyboard or set the default language.
                unsafe {
                    profiles.EnableLanguageProfile(&SERVICE, SPEECH, &PROFILE, BOOL::from(enable))
                }
                .map_err(|e| e.to_string())
            })?;
            Ok(value)
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "The speech service worker stopped".to_string())?
}

pub fn status(requested: bool) -> WindowsImeStatus {
    match inspect() {
        Ok(registration) => registration.status(requested, || profile(None)),
        Err(_) => WindowsImeStatus {
            state: Install::RegistrationBroken,
            using_tsf_backend: false,
            message: "The speech service registration could not be verified".into(),
            dll_path: None,
        },
    }
}

pub fn apply(target: &openless_core::settings::WindowsKeyboardRuntimeTarget) -> Result<(), String> {
    if inspect().map_err(|e| e.to_string())?.state() == Install::Installed {
        profile(Some(target.openless_language_profile_enabled))?;
    }
    Ok(())
}
