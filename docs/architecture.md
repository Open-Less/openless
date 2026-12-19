# OpenLess architecture

OpenLess has one Rust Core per profile. GPUI desktop clients, native platform hosts, and mobile hosts connect to Core through typed ports and events. The application can keep recording, insertion, settings, and history services alive while its main window is closed.

[Build locally](../openless-all/README.md) · [CI and packaging](development/cicd-and-releasing.md) · [Documentation index](index.md)

## Source map

| Area | Owning source |
| --- | --- |
| Core API and events | [`openless-core/src/api.rs`](../openless-all/app/crates/openless-core/src/api.rs), [`events.rs`](../openless-all/app/crates/openless-core/src/events.rs) |
| Ports and storage | [`ports.rs`](../openless-all/app/crates/openless-core/src/ports.rs), [`store/`](../openless-all/app/crates/openless-core/src/store/) |
| Desktop shell | [`desktop/src/main.rs`](../openless-all/desktop/src/main.rs), [`desktop/ui/src/shell.rs`](../openless-all/desktop/ui/src/shell.rs) |
| Native hosts | [`macos/host/src/`](../openless-all/macos/host/src/), [`windows/host/src/`](../openless-all/windows/host/src/), [`linux/host/src/`](../openless-all/linux/host/src/) |
| Linux runtime and input | [`linux/runtime/src/`](../openless-all/linux/runtime/src/), [`linux/fcitx5-plugin/`](../openless-all/linux/fcitx5-plugin/) |
| Mobile hosts | [`android/rust/`](../openless-all/android/rust/), [`harmony/rust/`](../openless-all/harmony/rust/), [`ios/CoreHost/`](../openless-all/ios/CoreHost/) |
| UI and shared resources | [`desktop/ui/src/`](../openless-all/desktop/ui/src/), [`app/shared/`](../openless-all/app/shared/) |

## Executable boundaries

Source contracts and build checks are the authority for platform isolation, filesystem installation, event routing, storage recovery, and package composition. Run the relevant checks through `./build check` or the subsystem test commands in the source tree. The frontend prebuild also verifies the agent-text inventory, Android IPC boundaries, and Harmony startup contracts.

## Runtime shape

A native shortcut or command creates a Core session with a session ID. Audio capture, recognition, optional polish or translation, ordered delivery, insertion, and history publish typed events. The window owner confirms or cancels requests by session ID, so late results cannot modify a later session. Platform hosts own native permissions, focus evidence, text insertion, credential storage, and filesystem operations.

The storage and filesystem operator rules are documented in the [SQLite recovery runbook](development/core-sqlite-store.md). Linux fallback order and headless operation are documented in the [Linux guide](linux-cli-and-fallbacks.md). Android and iOS retain separate platform notes for device validation, keyboard provenance, and non-code constraints.

## Mobile clients

[Android](../openless-all/android/README.md) and [HarmonyOS](../openless-all/harmony/) use native bridges around Core and share mobile input-method resources. [iOS](../openless-all/ios/) ships native App, Keyboard, and CoreHost targets. Desktop packages use GPUI and platform-specific hosts under `macos`, `windows`, and `linux`.
