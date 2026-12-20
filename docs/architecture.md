# OpenLess architecture

OpenLess has one shared Rust Core per profile. GPUI desktop clients, native platform hosts, and mobile hosts connect to Core through typed ports and events. The application can keep recording, insertion, settings, and history services alive while its main window is closed.

The source tree currently has separate Cargo workspaces for the shared app layer, the macOS/Windows desktop shell, and the Linux desktop shell. This is an intentional build boundary while the Linux audio backend uses a different CPAL fork. It is not a second application Core. Every production host depends on `app/crates/openless-core`, and workspace convergence must preserve that dependency direction before changing audio linkage.

[Build locally](../openless-all/README.md) · [CI and packaging](development/cicd-and-releasing.md) · [Documentation index](index.md)

## Source map

| Area | Owning source |
| --- | --- |
| Core API and events | [`openless-core/src/api.rs`](../openless-all/app/crates/openless-core/src/api.rs), [`events.rs`](../openless-all/app/crates/openless-core/src/events.rs) |
| Ports and storage | [`ports.rs`](../openless-all/app/crates/openless-core/src/ports.rs), [`store/`](../openless-all/app/crates/openless-core/src/store/) |
| Desktop shell | [`desktop/src/main.rs`](../openless-all/desktop/src/main.rs), [`desktop/ui/src/shell.rs`](../openless-all/desktop/ui/src/shell.rs) |
| Native hosts | [`macos/host/src/`](../openless-all/macos/host/src/), [`windows/host/src/`](../openless-all/windows/host/src/), [`linux/host/src/`](../openless-all/linux/host/src/) |
| Linux runtime and input | [`linux/runtime/src/`](../openless-all/linux/runtime/src/), [`linux/fcitx5-plugin/`](../openless-all/linux/fcitx5-plugin/) |
| iOS host | [`ios/CoreHost/`](../openless-all/ios/CoreHost/) and the native App/Keyboard targets |
| UI and shared resources | [`desktop/ui/src/`](../openless-all/desktop/ui/src/), [`app/shared/`](../openless-all/app/shared/) |

## Executable boundaries

Source contracts and build checks are the authority for platform isolation, filesystem installation, event routing, storage recovery, and package composition. Run the relevant checks through `./build check` or the subsystem test commands in the source tree. The frontend prebuild also verifies the agent-text inventory, native host contracts.

## Runtime shape

A native shortcut or command creates a Core session with a session ID. Audio capture, recognition, optional polish or translation, ordered delivery, insertion, and history publish typed events. The window owner confirms or cancels requests by session ID, so late results cannot modify a later session. Platform hosts own native permissions, focus evidence, text insertion, credential storage, and filesystem operations.

The storage and filesystem operator rules are documented in the [SQLite recovery runbook](development/core-sqlite-store.md). Linux fallback order and headless operation are documented in the [Linux guide](linux-cli-and-fallbacks.md). iOS retains separate platform notes for device validation and keyboard provenance.

## Mobile clients

[iOS](../openless-all/ios/) ships native App, Keyboard, and CoreHost targets. Desktop packages use GPUI and platform-specific hosts under `macos`, `windows`, and `linux`. Android and HarmonyOS source clients are removed from the product tree. Shared data types and the versioned sync protocol remain in Core so future clients can be added without changing existing data.

## Reliability boundaries

Native adapters own permissions, input hooks, audio devices, focused-target evidence, text insertion, credential storage, and filesystem access. Core owns session identity, state transitions, recognition, polishing, history, and sync protocol validation. Critical input edges are delivered reliably to the desktop host queue. Best-effort UI notifications may be dropped when their consumer is unavailable.
