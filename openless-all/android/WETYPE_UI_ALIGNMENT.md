# Android keyboard settings and evidence-based key rendering

## Navigation contract

Both main-app Keyboard settings and Typing settings are L2 directories with exactly
five disclosure cards (24dp corner radius and section spacing). No switches,
previews, experimental controls or dictionary options are mounted inline at L2.

- Input schemes and dictionaries: default input, full Pinyin, seven Shuangpin
  schemes, Wubi 86/98, script, T9, asset presence and local contacts. Fuzzy Pinyin
  has its own child route with ten independent bits.
- Appearance and layout: production-renderer height preview, forms, fonts, number
  row, candidate size, preedit position and toolbar customization.
- Key feedback and gestures: popup, sound, haptic enable/amplitude/duration,
  swipe symbols, long press, minimum swipe delay and displacement, mutually
  exclusive letter gestures, dynamic ink, ink width/color/fade.
- Smart assistance and shortcuts: phrases, clipboard consent, calculator,
  spacing/caps, AI and translation.
- Cross-device and experiments: LAN pairing, experimental rollout and experimental
  data management. Visiting pages never enables experiments or starts recording.

Main-app children use `NativeSettingsRoute.child` and the existing glass navigation
bar. The IME/system-settings entry redirects to `NativeKeyboardSettingsActivity`,
which shares the same views, persists route identities and handles toolbar,
system and API 33+ predictive back. Existing backup/maintenance remains available
through an explicit advanced entry, including saved export selections.

All writes retain the migration fence. Delayed pickers mutate the latest config;
privacy/editor admission, AI confirmation, explicit clipboard import and verified
asset requirements are unchanged.

## Rendering contract

Basis: the supplied static extraction of WeType 4.0.2 / versionCode 60201,
`steps/1861/output.txt` (read in full for this change).

- Ordinary light/dark faces: `#FFFCFCFC` / `#FF5F5F5F`.
- Pressed ordinary and idle functional faces: `#FFB7BCC4` / `#FF414141`.
- Functional pressed face uses the ordinary face, rather than grey press-mask tokens.
- Confirm/send accent: `#FF23C891`. Ordinary Return/Enter/换行 remains functional
  grey, not unconditional green. Accent text, shadow and pressed states differ
  between light/dark as specified.
- Full keyboard background: `#FFE5E6EB → #FFD5D7DD`, dark `#FF202020`.
  Candidate background uses its own extracted gradient endpoints.
- Key radius: rounded `16 × min(width / 1080, height / 628)` pixels. Shadow is a
  **3 physical-pixel bottom band**; border is **1 physical pixel**, not elevation.
- Four-row relative heights: 156:158:158:156. Insets/gaps and main/secondary text
  scale in design coordinates, not density-dependent fixed dp guesses.
- Candidate labels stay single-line without bold background pills; pressed
  backgrounds use the ordinary face. User size preferences remain live.
- Popup has state-specific neutral colors, anchor-relative width/neck, scaled
  character-class sizes and 20px elevation. It is clamped to keyboard edges.
- Experimental action rows start collapsed under More. Their controls/callbacks
  remain mounted and keep existing admission/confirmation gates.

The extraction explicitly does **not** close all toolbar positions, popup edge
morphing, candidate spans, handwriting or voice geometry. This implementation
therefore does not claim universal pixel-identical WeType reproduction. It does
not redistribute the proprietary `WE-Regular.ttf`; existing local/system font
selection is retained. Number-row, split and other OpenLess-specific layouts
remain product adaptations rather than extracted WeType measurements.

## Validation entry points

- `:app:testDebugUnitTest` with `IME_LIVE_JNI_LIBRARY` pointing to a freshly built
  host `libopenless_lib.so`, so native-backed JVM tests actually execute.
- `cargo test --locked --offline --manifest-path openless-all/android/rust/Cargo.toml`.
- `ImeWeTypeVisualTest`: exact palette and scaling assertions plus native raster
  face/pressed/ordinary-return/confirm-key pixel checks.
- `NativeImeSettingsViewTest`: five-entry directories, subpage separation, fuzzy
  nesting, preferences/types, migration fence, live config and explicit pairing.
- `NativeKeyboardSettingsActivityTest`: nested state restoration and one-level back.
- `ImeUxParityReplayTest`: existing touch/privacy callback replay plus swipe-delay wiring.

Packaging uses the existing verified ARM64 native stage (native Rust/Rime source
is unchanged), fresh Kotlin/resources and the local-debug acceptance validator.
Host readiness remains `readyForDistribution=false`: this is a debug UI acceptance
APK, not production distribution approval. Never replace `CARGO_TARGET_DIR` to
run these checks, and never push the local branch as part of installation.

## Acceptance result

- Full JVM/Robolectric/real-JNI run: **782 passed, 0 failed/errors, 0 skipped**.
- Android Rust host: **164 unit + 3 integration tests passed**.
- IME wiring contracts: **15 passed**.
- Native raster tests pass in both themes. Two existing asynchronous JNI fixtures
  were synchronized to the actual commit/undo completion and candidate publication;
  production revision/admission barriers were not relaxed.
- ARM64 debug assembly, signing, 16KB ZIP alignment, native-stage byte identity,
  compressed-library and bundled Wubi/Rime-precompiled checks passed.
- `adb -s 192.168.1.24:5555 install -r` returned **Success**. Installed package:
  `com.openless.app`, versionCode 244, `2.0.4-Beta.1-local-debug-acceptance`.
- APK: `/data-win/openless-cache/agent/scratch/OpenLess-android-wetype-ui-arm64-debug.apk`
  (92,590,185 bytes).
- SHA-256: `3431af8808b4d27ae650ce8663fce54a9ba685e4040a434dc3426bfe2f17cc73`.
- Logs/reports: `/data-win/openless-cache/agent/scratch/wetype-ui-validation/`.
- Post-install launch produced a running app process and no AndroidRuntime crash
  in the inspected log window. The handset was locked; unlocked physical-device
  screenshot/interactive visual acceptance is **not claimed**. No lock security
  was bypassed and incidental lockscreen captures were removed.
