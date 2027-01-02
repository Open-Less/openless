#!/usr/bin/env python3
"""Run the native recorder tests without the desktop UI or ASR submodules.

The stubs below match the only core interfaces used by recorder.rs and audio.rs:
`BackendError`/`BackendErrorCode`, `AudioConsumer`, and the `fs_ops` port dispatch
that Core routes every filesystem effect through. This checks the production
recorder module; it does not replace a desktop cargo check.
Pass --check to compile the same tests for a cross target without linking or running them.
"""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

app = Path(__file__).resolve().parents[1]
recorder = app.parent / "desktop/src/recorder.rs"
mac_host = app.parent / "macos/host/src"
win_host = app.parent / "windows/host/src"
cargo_args = sys.argv[1:]
check_only = "--check" in cargo_args
if check_only:
    cargo_args.remove("--check")
with tempfile.TemporaryDirectory(prefix="openless-recorder-tests-") as directory:
    root = Path(directory)
    (root / "src").mkdir()
    (root / "Cargo.toml").write_text("""[package]
name = "openless-recorder-tests"
version = "0.1.0"
edition = "2021"
[dependencies]
parking_lot = "0.12"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "1"
log = "0.4"
uuid = { version = "1", features = ["v4"] }
""" + "cpal = { version = \"=0.15.3\", path = " + json.dumps((app / "vendor/cpal").as_posix()) + " }\n"
        + "micyou-dsp = { path = " + json.dumps((app / "crates/micyou-dsp").as_posix()) + " }\n")
    with (root / "Cargo.toml").open("a") as manifest:
        manifest.write("""
[features]
issue-1266-diagnostics = []
[target.'cfg(target_os = "macos")'.dependencies]
coreaudio-sys = "0.2"
[target.'cfg(windows)'.dependencies]
windows-sys = { version = "0.61.2", features = ["Win32_Foundation", "Win32_Graphics_Gdi", "Win32_System_LibraryLoader", "Win32_System_RemoteDesktop", "Win32_UI_WindowsAndMessaging"] }
[build-dependencies]
cc = "1"
""")
    (root / "build.rs").write_text("""
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let host = std::path::Path::new(""" + json.dumps(mac_host.as_posix()) + """);
        cc::Build::new()
            .file(host.join("macos_mic_mode.m"))
            .file(host.join("smart_mic_session.m"))
            .file(host.join("playback_reference_macos.m"))
            .flag("-fobjc-arc")
            .flag("-mmacosx-version-min=14.0")
            .compile("openless_recorder");
        for framework in ["AVFoundation", "Foundation", "CoreAudio", "AppKit", "CoreGraphics"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
""")
    (root / "src/lib.rs").write_text(
        "extern crate self as openless_core;\n"
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum BackendErrorCode { InvalidArgument, Persistence }\n"
        "#[derive(Debug, Clone)] pub struct BackendError { pub code: BackendErrorCode, pub message: String }\n"
        "impl BackendError { pub fn new(code: BackendErrorCode, message: impl Into<String>) -> Self { Self { code, message: message.into() } } }\n"
        + "#[path = " + json.dumps(str(app / "crates/openless-core/src/audio_dsp.rs"), ensure_ascii=False) + "]\npub mod audio_dsp;\n"
        "pub use audio_dsp::{AecMode, AudioDspConfig, AudioDspStage, NoiseReduction};\n"
        # Core only talks to the filesystem through this port; mirror the std-backed
        # adapter that Core installs for its own standalone tests.
        "pub mod fs_ops {\n"
        "    pub use std::fs::File;\n"
        "    pub use std::fs::OpenOptions;\n"
        "    pub fn remove_file(path: impl AsRef<std::path::Path>) -> std::io::Result<()> {\n"
        "        std::fs::remove_file(path)\n"
        "    }\n"
        "}\n"
        + "#[path = " + json.dumps(str(app / "crates/openless-core/src/audio.rs"), ensure_ascii=False) + "]\npub mod audio;\n"
        "pub mod domains { #[derive(Clone, Debug, PartialEq)] pub struct MicrophoneDevice { pub id: String, pub name: String, pub is_default: bool } }\n"
        "pub use domains::MicrophoneDevice;\n"
        "pub use audio::*;\n"
        "pub trait AudioConsumer: Send + Sync { fn consume_pcm_chunk(&self, pcm: &[u8]); }\n"
        + '#[cfg(target_os = "macos")]\n#[path = ' + json.dumps((mac_host / "macos_mic_mode.rs").as_posix()) + "]\nmod macos_mic_mode;\n"
        + '#[cfg_attr(target_os = "macos", path = ' + json.dumps((mac_host / "issue1266_debug.rs").as_posix()) + ")]\n"
        + '#[cfg_attr(not(target_os = "macos"), path = ' + json.dumps((win_host / "issue1266_debug.rs").as_posix()) + ")]\nmod issue1266_debug;\n"
        + "#[path = " + json.dumps(str(recorder), ensure_ascii=False) + "]\npub mod recorder;\n"
    )
    subprocess.run(
        ["cargo", "check" if check_only else "test", "--manifest-path", str(root / "Cargo.toml"),
         *(["--tests"] if check_only else []), *cargo_args],
        check=True,
    )
