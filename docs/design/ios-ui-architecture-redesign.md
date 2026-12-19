# iOS Architecture & Visual Prototypes Index

> Historical PRDs (`ios-backend-prd.md`, `ios-frontend-prd.md`, `mobile-design-summary.md`) were removed after implementation diverged from early drafts. **Live Swift/Rust source code and automated tests are the single source of truth** for defaults, routing priority, timeouts, and UI layout.

## Interactive Visual Prototypes (Reference Only)

- [Dataflow & layered architecture diagram](ios-architecture-dataflow.html)
- [Exploded layer view](ios-ui-exploded-view.html)
- [Mobile UI wireframe](mobile-ui-wireframe.html)

## Live Code Entry Points

| Layer | Authoritative Source | Enforced By |
| --- | --- | --- |
| Shared contracts & capture defaults | [`Contract.swift`](../../openless-all/ios/Packages/OpenLessShared/Sources/OpenLessShared/Contract.swift), [`AudioCapturePort.swift`](../../openless-all/ios/Packages/OpenLessShared/Sources/OpenLessShared/AudioCapturePort.swift) | [`OpenLessSharedTests`](../../openless-all/ios/Packages/OpenLessShared/Tests/OpenLessSharedTests/) |
| Keyboard capture routing | [`KeyboardVoiceCoordinator.swift`](../../openless-all/ios/Keyboard/Application/KeyboardVoiceCoordinator.swift) | [`EndToEndVoiceAndSenseVoiceTests.swift`](../../openless-all/ios/AppTests/EndToEndVoiceAndSenseVoiceTests.swift) |
| Host audio hardware & PiP | [`OnDemandAudioController.swift`](../../openless-all/ios/App/Voice/OnDemandAudioController.swift), [`PiPKeepAliveController.swift`](../../openless-all/ios/App/Voice/PiPKeepAliveController.swift) | [`validate-project.py`](../../openless-all/ios/scripts/validate-project.py), [`validate-product.py`](../../openless-all/ios/scripts/validate-product.py) |
| App shell, dialogs & design tokens | [`RootShellView.swift`](../../openless-all/ios/App/UI/Shell/RootShellView.swift), [`DialogAPI.swift`](../../openless-all/ios/App/UI/Dialog/DialogAPI.swift), [`AppDesign.swift`](../../openless-all/ios/App/UI/Design/AppDesign.swift) | [`DialogAPITests.swift`](../../openless-all/ios/AppTests/DialogAPITests.swift), [`OpenLessUITests.swift`](../../openless-all/ios/UITests/OpenLessUITests.swift) |
| Rust Core host & E2EE whitelist | [`CoreHost/src/lib.rs`](../../openless-all/ios/CoreHost/src/lib.rs), [`providers.rs`](../../openless-all/ios/CoreHost/src/providers.rs), [`voice.rs`](../../openless-all/ios/CoreHost/src/voice.rs) | `cargo test --locked` in `openless-all/ios/CoreHost/` |
| Keyboard engine & attribution | [`KEYBOARD.md`](../../openless-all/ios/KEYBOARD.md), [`MATERIALS.md`](../../openless-all/ios/MATERIALS.md) | [`validate-project.py`](../../openless-all/ios/scripts/validate-project.py) |
