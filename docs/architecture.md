# OpenLess architecture

The three desktop clients share a Rust interface built with GPUI. The application owns one Core instance per profile. Recording, insertion, settings and history remain available when the main window is closed to the tray.

[Build locally](../openless-all/README.md) · [CI and packaging](development/cicd-and-releasing.md) · [Documentation index](index.md)

## Module map

| Area | Sources | Responsibility |
| --- | --- | --- |
| Desktop views | [GPUI workspace](../openless-all/desktop/ui/src/shell.rs), [controls](../openless-all/desktop/ui/src/widgets.rs), [accessibility](../openless-all/desktop/ui/src/access/) | Navigation, forms, focus, live settings, translation, styles, vocabulary, activity, history and usage |
| Recording UI | [Native overlays](../openless-all/desktop/ui/src/capsule/), [shared motion](../openless-all/app/crates/openless-capsule/src/motion.rs) | Session ownership, white recording pill, waveform, caption layout, picker controls and suggestion cards |
| macOS and Windows | [Executable](../openless-all/desktop/src/main.rs), [host](../openless-all/desktop/src/desktop_host.rs), [shortcuts](../openless-all/desktop/src/shortcuts.rs) | Single-instance handoff, services, native windows, shortcuts, updates and platform startup |
| Native adapters | [macOS](../openless-all/macos/host/src/), [Windows](../openless-all/windows/host/src/), [shared delivery](../openless-all/app/crates/openless-desktop-host/src/) | Capture, local recognition, permissions, system text insertion, clipboard ownership and model services |
| Linux | [Executable](../openless-all/desktop/linux/), [runtime](../openless-all/linux/runtime/), [host](../openless-all/linux/host/), [Fcitx5](../openless-all/linux/fcitx5-plugin/) | Desktop and headless sessions, audio, tray, CLI, shortcuts, D-Bus and input methods |
| Core | [Backend](../openless-all/app/crates/openless-core/src/api.rs), [ports](../openless-all/app/crates/openless-core/src/ports.rs), [events](../openless-all/app/crates/openless-core/src/events.rs) | Session lifetimes, delivery order, preferences, vocabulary, style packs, cloud sync, model state and persistence |
| Audio | [DSP](../openless-all/app/crates/micyou-dsp/), [inference](../openless-all/app/crates/micyou-infer/) | Audio preprocessing and inference |
| Shared product resources | [Catalog compiler](../openless-all/desktop/ui/build.rs), [messages](../openless-all/app/shared/locales/), [contracts](../openless-all/app/contract/) | Localized strings, style templates, settings navigation, language metadata, guide assets and backend contracts |
| Motion and transitions | [Motion engine](../openless-all/desktop/ui/src/motion.rs), [tuning panel](../openless-all/desktop/ui/src/motion/tuning.rs) | Analytical spring physics, reduced-motion handling, layout-stable controls and live entrance tuning |
| Window and form APIs | [Tool windows](../openless-all/desktop/ui/src/tool_window.rs), [forms](../openless-all/desktop/ui/src/actions.rs), [preview](../openless-all/desktop/ui/src/capsule/selection.rs) | Window ownership, focus, accessibility, draft protection and selection polish confirmation |

Both desktop executables link GPUI and Core directly. The Rust build script compiles the eight locale catalogs into indexed static data. The macOS and Windows package jobs use [installer metadata](../openless-all/desktop/tauri.conf.json) and an isolated [packaging CLI](../openless-all/desktop/packaging/) to wrap the finished executable. Linux packages the native binary directly. The mobile web bundle is outside the desktop build graph.

## Window lifecycle

A native shortcut, tray action or single-instance command reaches Core through a typed message. A session ID identifies each recording and selection polish request. The active GPUI workspace owns only weak references to floating tool views. On macOS, the app stays in the menu bar as an accessory process when closed and switches to a regular Dock app only while the main window is open.

The [window commands](../openless-all/app/crates/openless-core/src/ports.rs) route to the [GPUI window owner](../openless-all/desktop/ui/src/capsule/control.rs). Linux control socket clients can operate active recording menus and read the current capsule state. Only the window owner acknowledges a request. Expired requests and stale recording IDs cannot modify a later session.

[Selection polish](../openless-all/desktop/ui/src/selection_voice.rs) captures the active selection and opens the [preview confirmation window](../openless-all/desktop/ui/src/capsule/selection.rs) when preview mode is enabled. Core reserves one ticket for each confirmed edit, and cancellation invalidates that ticket while keeping the storage restore guard until the outstanding native write settles. The shared [attachment worker](../openless-all/app/crates/openless-ask-host/src/files.rs) remains wired for bounded subprocess PDF parsing where invoked by the host.

The [audio adapter](../openless-all/desktop/src/core_adapters/capture.rs) shares staging and archive handling between Windows and macOS. Its [recorder](../openless-all/desktop/src/recorder.rs) processes microphone frames on a bounded queue. Stop requests wake the stream owner and drain accepted samples. The [capsule picker](../openless-all/app/crates/openless-capsule/src/style_menu.rs) binds keyboard input to the visible recording, releases keys in pairs and rejects delayed choices after a focus or style change.

The [recording cue](../openless-all/app/hosts/audio_cue.rs) shares one sample cache per desktop process. The service synthesizes PCM on a worker, outside the output callback. The [local inference controls](../openless-all/desktop/ui/src/settings/models/library.rs) and Linux CLI use the same [verified library installer](../openless-all/app/shared/local-asr/sherpa_engine/). Opening the settings page checks the pinned libraries offline. Downloading or enabling a model can prepare the engine. Removing the support library leaves model weights in place.

## Recording and delivery

```mermaid
flowchart LR
    A[Hotkey or native command] --> B[Core session]
    B --> C[Audio capture and DSP]
    C --> D[Speech recognition]
    D --> E[Optional polish or translation]
    E --> F[Ordered delivery]
    F --> G[Native insertion or clipboard recovery]
    F --> H[History and usage]
    B --> I[Typed events]
    D --> I
    E --> I
    I --> J[GPUI main window and overlays]
    J -->|Confirm or cancel by session ID| B
```

Core snapshots the target, language, mode, voice settings and style for each recording. A submitted recording can finish processing while the next one captures audio. The delivery queue preserves submission order. The UI keeps the active recording separate from background jobs so a late reply cannot dismiss its successor.

The [transcript accumulator](../openless-all/app/crates/openless-core/src/types.rs) interprets offsets as Unicode scalar counts. The [caption rail](../openless-all/desktop/ui/src/capsule/rail.rs) shapes a bounded tail on grapheme boundaries. Complete text remains available to delivery and history. A lagging desktop subscriber replays recent events and reconciles against current snapshots when the replay buffer is exhausted.

On macOS, floating panels use display-relative coordinates and the visible work area. Windows applies physical monitor coordinates and DPI after GPUI registers the window. Linux uses X11 or Wayland with the [documented GPUI platform changes](../openless-all/desktop/vendor/gpui/OPENLESS.md). Input regions follow the visible controls. Recording overlays keep focus in the destination application.

## Data compatibility

- [Core storage](development/core-sqlite-store.md) owns the SQLite schema, upgrades, history and related records. [Filesystem adapters](development/core-filesystem-port.md) provide host-specific operations.
- Official builds keep the Beta profile and credential namespace. A development identity has its own data directory and credential scope. See the [isolated launch instructions](../openless-all/README.md#run-locally).
- The desktop first loads existing UI preferences and device files. The [legacy reader](../openless-all/desktop/ui/src/legacy.rs) imports supported presentation and guide values from the matching macOS or Windows WebView profile. Linux keeps its device typography and onboarding files in the existing data directory.
- [Style packs](../openless-all/app/crates/openless-core/src/style_pack_store.rs) retain their identifiers, separate prompts, icons, examples and origin metadata. The editor checks the saved revision before replacing a pack.
- [Remote input](guides/remote-input.md) and encrypted cloud synchronization use existing Core services. Credentials stay behind the platform's credential adapter.

## Mobile clients

[Android](../openless-all/android/README.md) uses the [Android Tauri shell](../openless-all/app/src-tauri/), [shared web sources](../openless-all/app/src/) and standalone native host work under [android/app](../openless-all/android/app/) and [android/rust](../openless-all/android/rust/). [HarmonyOS](../openless-all/harmony/) uses ArkTS, ArkWeb and a Rust bridge. Both share [mobile input-method code](../openless-all/app/mobile-ime/). [iOS](../openless-all/ios/) ships a native SwiftUI/UIKit app ([App](../openless-all/ios/App/), [Keyboard](../openless-all/ios/Keyboard/), [CoreHost](../openless-all/ios/CoreHost/)) documented via the [iOS architecture index](design/ios-ui-architecture-redesign.md), [keyboard notes](../openless-all/ios/KEYBOARD.md) and [external materials](../openless-all/ios/MATERIALS.md).
