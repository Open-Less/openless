# OpenLess architecture

The three desktop clients share a Rust interface built with GPUI. The application owns one Core instance per profile. Recording, insertion, settings and history remain available when the main window is closed to the tray.

[Build locally](development/building.md) · [CI and packaging](development/cicd-and-releasing.md) · [Documentation index](index.md)

## Module map

| Area | Sources | Responsibility |
| --- | --- | --- |
| Desktop views | [GPUI workspace](../crates/desktop-ui/src/shell.rs), [controls](../crates/desktop-ui/src/widgets.rs), [accessibility](../crates/desktop-ui/src/access/) | Navigation, forms, focus, live settings, translation, styles, vocabulary, activity, history and usage |
| Domain | [Channel catalog and selection](../crates/domain/src/channel.rs), [recording](../crates/domain/src/recording/), [polish](../crates/domain/src/polish/), [correction](../crates/domain/src/correction/), [selection edits](../crates/domain/src/selection.rs), [retention](../crates/domain/src/history.rs) | Provider and model identity, replay boundaries, text and history rules, preview revisions and retention budgets |
| Application | [Delivery order](../crates/application/src/dictation/delivery.rs), [polish](../crates/application/src/polish.rs), [local documents](../crates/application/src/desktop_files.rs), [playback](../crates/application/src/playback.rs), [filesystem port](../crates/application/src/filesystem.rs) | Order concurrent recordings, control model retries and streaming, validate imports and coordinate file publication |
| Storage adapter | [Native filesystem](../crates/adapters-storage/src/filesystem.rs), [archive lifecycle](../crates/core/src/recording_retention/archive.rs) | Each host installs the filesystem adapter. Core resolves recordings and removes files after the history transaction commits |
| iPhone | [Native shell](../apps/ios/App/UI/Shell/RootShellView.swift), [recovery index](../apps/ios/App/Application/StagedAudioRecovery.swift), [keyboard coordinator](../apps/ios/Keyboard/Application/KeyboardVoiceCoordinator.swift) | Tab and action placement, voice command ownership, interruption recovery and input target validation |
| Recording UI | [Native overlays](../crates/desktop-ui/src/capsule/), [shared motion](../crates/capsule-core/src/motion.rs) | Session ownership, white recording pill, waveform, caption layout, picker controls and suggestion cards |
| macOS and Windows | [Executable](../apps/desktop/src/main.rs), [host](../apps/desktop/src/desktop_host.rs), [shortcuts](../apps/desktop/src/shortcuts.rs) | Single-instance handoff, services, native windows, shortcuts, updates and platform startup |
| Desktop assembly | [Composition root](../apps/desktop/src/main.rs), [recognition](../apps/desktop/src/asr/), [focused document](../apps/desktop/src/host_document/), [insertion](../apps/desktop/src/insertion/) | Each feature owns the adapters that need private app state. The root selects its platform implementation. |
| Native adapters | [macOS](../platforms/macos/src/), [Windows](../platforms/windows/src/), [shared delivery](../crates/adapters-desktop/src/) | Host permissions, event taps, accessibility, text services and shared delivery rules |
| Phone input | [Shared listener](../crates/adapters-desktop/src/remote_server/transport.rs), [browser pairing](../crates/adapters-desktop/src/remote_server/browser.rs), [Core sessions](../crates/core/src/remote_input_service.rs) | The listener serves the phone UI and bounds TLS and WebSocket connections. Core owns pairing attempts, audio order and session cancellation. |
| Linux | [Executable](../apps/desktop/linux/), [runtime](../platforms/linux/runtime/), [host](../platforms/linux/host/), [Fcitx5](../platforms/linux/fcitx5-plugin/) | Desktop and headless sessions, audio, tray, CLI, shortcuts, D-Bus and input methods |
| Shared Core | [Backend](../crates/core/src/api.rs), [dictation](../crates/core/src/api/dictation/), [selection](../crates/core/src/selection/), [history](../crates/core/src/history/input.rs), [events](../crates/core/src/events.rs) | Coordinate sessions, host actions, user preferences, model state, history and recovery |
| Composition | [Backend setup](../crates/core/src/api/composition.rs), [host ports](../crates/core/src/ports.rs), [provider adapters](../crates/core/src/cloud_providers/) | Each host supplies the dependencies for its profile. The backend binds the clock, stores, restore gate, workers and event publishers once |
| Sync and marketplace | [V2 client](../crates/sync-client/), [envelope](../crates/sync-protocol/), [sync service](../services/cloud-sync/), [marketplace](../services/marketplace/) | Encrypted checkpoints, deltas, account recovery, style distribution and stable author identity |
| Audio | [Playback](../crates/desktop-audio/src/playback.rs), [DSP](../crates/micyou-dsp/), [inference](../crates/micyou-infer/) | Audio preprocessing and inference |
| Shared product resources | [Catalog compiler](../crates/desktop-ui/build.rs), [messages](../shared/locales/), [contracts](../shared/contract/), [assets](../shared/assets/), [licenses](../shared/licenses/) | Localized strings, style templates, language metadata, test fixtures, remote-input UI and third-party notices |
| Shared crates & vendors | [crates/](../crates/), [vendor/](../vendor/) | `remote-tls`, `sherpa-engine`, `xattr-compat`; customized `gpui`, `cpal`, `rime-stroke`, `foundry-local-sdk`, `sherpa-onnx-sys` |
| Motion and transitions | [Motion engine](../crates/desktop-ui/src/motion.rs), [tuning panel](../crates/desktop-ui/src/motion/tuning.rs) | Analytical spring physics, reduced-motion handling, layout-stable controls and live entrance tuning |
| Window and form APIs | [Window and overlay manager](../crates/desktop-ui/src/window_manager/mod.rs), [forms](../crates/desktop-ui/src/actions.rs), [preview](../crates/desktop-ui/src/capsule/selection.rs) | Window ownership, focus, accessibility, draft protection and selection polish confirmation |

Rust crates share the unified root [`Cargo.toml`](../Cargo.toml) and `Cargo.lock`; default workspace builds require no private credentials, and `services/cloud-sync` and `services/marketplace` remain excluded with their own build boundaries. Application entry points live under `apps/` (`apps/desktop/`, `apps/ios/`), platform primitives and shared host helpers under `platforms/` (`macos/`, `windows/`, `linux/`, `ios-host/`, `shared/`, `mobile-ime/`, plus isolated `android/` and `harmony/`), core/UI/shared crates under `crates/`, and desktop packaging under `packaging/desktop/`.

Both desktop executables link GPUI and Core directly. The Rust build script compiles the eight locale catalogs into indexed static data. The macOS and Windows package jobs retain [installer metadata](../apps/desktop/tauri.conf.json), the isolated [packaging CLI](../packaging/desktop/) (`@tauri-apps/cli`), and `-tauri` release tags as existing packaging contracts. Linux packages the native binary directly.

## Dependency direction and channel ownership

The application crate depends on the domain crate. Domain rules can run without an audio device, filesystem, network or application runtime. The [composition root](../crates/core/src/api/composition.rs) shares one repository bundle between the host and its Core instance. The host supplies the concrete implementations for storage, capture, model access and insertion. `./build check arch --structural-only` checks dependency direction and source boundaries.

[Channel selection](../crates/domain/src/channel.rs) chooses the first enabled channel in saved order. A managed list with every entry disabled has no active route. A profile without a managed list can still use a saved legacy pointer or its preference. Adapters read credentials by **channel ID**. The [resolver](../crates/core/src/provider_resolution.rs) and [provider rules](../crates/core/src/provider_rules.rs) use the **provider type** to select a protocol and evaluate readiness. Device availability applies only to on-device speech recognition. An explicit Realtime header mode can replace the primary key only on a Realtime channel. Missing options use the default authentication mode. If the [options parser](../crates/core/src/omni/realtime_options.rs) rejects a restored value, the channel stays unready even when it has a saved key. Reading the status preserves the original value.

## Window lifecycle

A native shortcut, tray action or single-instance command reaches Core through a typed message. A session ID identifies each recording and selection polish request. The active GPUI workspace owns only weak references to floating tool views. On macOS, the app stays in the menu bar as an accessory process when closed and switches to a regular Dock app only while the main window is open.

The [window commands](../crates/core/src/ports.rs) route to the [GPUI window owner](../crates/desktop-ui/src/capsule/control.rs). Linux control socket clients can operate active recording menus and read the current capsule state. Only the window owner acknowledges a request. Expired requests and stale recording IDs cannot modify a later session.

[Selection polish](../crates/desktop-ui/src/selection_voice.rs) captures the active selection and opens the [preview confirmation window](../crates/desktop-ui/src/capsule/selection.rs) when preview mode is enabled. Core reserves one ticket for each confirmed edit, and cancellation invalidates that ticket while keeping the storage restore guard until the outstanding native write settles. The shared [attachment worker](../crates/ask-host/src/files.rs) remains wired for bounded subprocess PDF parsing where invoked by the host.

For a native selection write, [direct delivery](../crates/adapters-desktop/src/selection/direct_delivery.rs) distinguishes a failed preflight from a submitted edit with an unknown outcome. The Windows [document adapter](../apps/desktop/src/host_document/windows.rs) checks the original range before submission and the target identity and text afterwards. A clipboard fallback cannot prove that a write succeeded.

The [audio adapter](../apps/desktop/src/core_adapters/capture.rs) shares staging and archive handling between Windows and macOS. Its [recorder](../apps/desktop/src/recorder.rs) processes microphone frames on a bounded queue. Stop requests wake the stream owner and drain accepted samples. The [capsule picker](../crates/capsule-core/src/style_menu.rs) binds keyboard input to the visible recording, releases keys in pairs and rejects delayed choices after a focus or style change.

The [recording cue](../crates/desktop-audio/src/cue.rs) shares one sample cache per desktop process. The service synthesizes PCM on a worker, outside the output callback. The [local inference controls](../crates/desktop-ui/src/settings/models/library.rs) and Linux CLI use the same [verified library installer](../crates/sherpa-engine/). Opening the settings page checks the pinned libraries offline. Downloading or enabling a model can prepare the engine. Removing the support library leaves model weights in place.

## Recording and delivery

```mermaid
flowchart LR
    A[Hotkey or native command] --> B[Core session]
    B --> C[Audio capture and DSP]
    C --> D[Speech recognition]
    D --> E[Wait for prior delivery and refresh context]
    E --> F[Optional polish or translation]
    F --> G[Native insertion or clipboard recovery]
    G --> H[Persist history and release delivery order]
    B --> I[Typed events]
    D --> I
    F --> I
    H --> I
    I --> J[GPUI or native host]
    J -->|Confirm or cancel by session ID| B
```

Core freezes the target, language, mode, provider binding and style at capture. [Submission](../crates/core/src/api/dictation/submission.rs) reserves a place in the delivery queue before releasing the microphone. Recognition of successive recordings can overlap. [Delivery](../crates/core/src/api/dictation/delivery.rs) refreshes the eligible history before polishing each segment and holds its place through insertion and the history write. The iOS keyboard can receive its result while that write finishes. A later recording can capture audio immediately and waits for the preceding write before using its context.

Cancellation belongs to one session. A late response cannot dismiss the next recording. An edit to a preview uses its captured target and revision. Dictation, text selection and voice edits share [completion accounting](../crates/core/src/history/input.rs) for vocabulary hits, history, activity and change notifications. See [the delivery decision](refactor/ADR/0012-input-lifecycle.md).

The [transcript accumulator](../crates/core/src/types.rs) interprets offsets as Unicode scalar counts. The [caption rail](../crates/desktop-ui/src/capsule/rail.rs) shapes a bounded tail on grapheme boundaries. Complete text remains available to delivery and history. A lagging desktop subscriber replays recent events and reconciles against current snapshots when the replay buffer is exhausted.

On macOS, floating panels use display-relative coordinates and the visible work area. Windows applies physical monitor coordinates and DPI after GPUI registers the window. Linux uses X11 or Wayland with the [documented GPUI platform changes](../vendor/gpui/OPENLESS.md). Input regions follow the visible controls. Recording overlays keep focus in the destination application.

## Data compatibility

- [Core storage](development/core-sqlite-store.md) owns the SQLite schema, upgrades, history and related records. Detail, retry and archive queries read by session ID. SQLite views can omit unreadable rows. Sync and legacy JSON reads require a complete lossless snapshot. [Filesystem adapters](development/core-filesystem-port.md) provide host-specific operations.
- Official builds keep the Beta profile and credential namespace. A development identity has its own data directory and credential scope. See the [isolated launch instructions](development/building.md#run-locally).
- The [desktop document API](../crates/application/src/desktop_files.rs) reads and publishes `typography.json`, `desktop-onboarding.json` and `interface-boot.json` in the active profile. GPUI and the Linux command surface share validation and preserve unknown typography and onboarding fields. A successful Linux typography write sends the saved settings to GPUI. It does not requery history or cloud state.
- [Style packs](../crates/core/src/style_pack_store.rs) retain their identifiers, separate prompts, icons, examples and origin metadata. The editor checks the saved revision before replacing a pack.
- [Remote input](guides/remote-input.md) uses revocable browser sessions. The unified [Standard WebDAV sync client](../crates/sync-client/) uses a [standalone post-quantum hybrid protocol library](../crates/sync-protocol/). [Core](../crates/core/src/sync/) owns scopes, local transactional ledger, conflict resolution, and restore. The [service](../services/cloud-sync/) provides standard RFC 4918 WebDAV storage plus a decoupled `/auth/sync/` GitHub OAuth broker. See [ADR 0014](refactor/ADR/0014-webdav-pq-e2ee-sync.md) for the Epsilon+ architecture and legacy V1/V2 decommission.

## Mobile clients

[Android](../platforms/android/README.md) (`com.openless.app`) and [HarmonyOS](../platforms/harmony/README.md) (`openless.hm.com`) are isolated from the default four-platform build pending native integration; see [Future Platforms](development/future-platforms.md). Android preserves its standalone native Gradle app under [platforms/android/app](../platforms/android/app/), Kotlin IME/services under [platforms/android/kotlin](../platforms/android/kotlin/) and Rust JNI host under [platforms/android/rust](../platforms/android/rust/) (`readyForDistribution=false`). HarmonyOS preserves ArkUI `OpenLessInputMethod`, its ArkWeb main host (requiring an explicit verified `OPENLESS_HARMONY_WEB_DIST`, no status-page fallback), and its Rust N-API bridge under [platforms/harmony/rust](../platforms/harmony/rust/). Both share [mobile Rime](../platforms/mobile-ime/README.md) built via [`scripts/mobile/build-mobile-rime.py`](../scripts/mobile/build-mobile-rime.py). [iOS](../apps/ios/) ships a native SwiftUI/UIKit app ([App](../apps/ios/App/), [Keyboard](../apps/ios/Keyboard/), and CoreHost in [`platforms/ios-host/`](../platforms/ios-host/)) documented via the [iPhone Duo design specification](design/ios-iphone-duo-design.md), [keyboard notes](../apps/ios/KEYBOARD.md) and [external materials](../apps/ios/MATERIALS.md).
