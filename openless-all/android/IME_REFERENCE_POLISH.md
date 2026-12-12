# Android IME reference polish

## Evidence and changes

All 13 supplied `/data/Screenshot_20261208_*_com.chrome.beta.jpg` images were opened individually with the image reader (174335, 174443, 174450, 174508, 174523, 174531, 174551, 174600, 174609, 174620, 174628, 174633, 174641).

- Removed the permanent OpenLess brand/segmented-mode header and the separate switch/emoji/more row. A single compact toolbar now uses a green tool-grid icon, microphone/voice capsule, AI and translation circles, and explicit collapse control. The settings preview uses the same header.
- The existing Voice/Stroke/Edit/Keys modes remain available from Tools → Keyboard selection, including header swipe navigation. Settings, system input-method picker and user-configured toolbar ordering/hidden items remain available. Tools replace the key area with a rounded four-column tile panel; rows share available height rather than clipping under a status/candidate strip.
- Key rows have reference-style outer gutters and staggered home row. The letter bottom row is now `123`, punctuation, wide microphone/space, language, editor action. White/grey/green faces, soft vertical background, restrained shadows, rounded corners and glyph sizes follow the references. Secondary labels default off on fresh settings; an existing explicit preference, long-press and swipe-symbol actions are preserved.
- Candidates use an unboxed strip with wider padding, green primary choice, horizontal scrolling and the existing expandable/filterable grid. The idle empty instruction row is removed; actual candidates, composition, quick-paste suggestions and meaningful status/error messages remain visible. Candidate callback freezing and forget behavior are unchanged.
- Numbers use the reference punctuation arrangement and a quick-symbol toolbar. Symbols have a green back key and an unboxed category navigation row: common, Chinese, English, brackets, currency, math, Pinyin and Japanese. Category taps only navigate; literal taps continue through the existing insertion path.
- Emoji uses an eight-column unboxed grid, green back control and bottom category navigation. All existing kaomoji groups remain; recent selections are still bounded and recorded only after insertion succeeds. Insertion retains the actor/draft/privacy gate (no fallback that bypasses it).
- A slim bottom bar provides collapse and the system input-method picker. Existing normal/one-handed/split/floating forms, font options, keyboard height/raise, cursor gestures, deletion, voice request ownership/cancellation, experimental handwriting/AI/translation controls and send-confirmation behavior remain connected to their original implementations.

The screenshots' proprietary branding, unrelated commercial services and unsupported product features are not represented by fake working controls. AI/translation entries route to their existing gated implementations or settings; this change does not enable cloud processing or experimental features.

## Validation

- Full Android `:app:testDebugUnitTest`: 819 tests, 0 failures/errors, 58 skipped (761 executed successfully).
- `:app:compileDebugAndroidTestKotlin` and `:app:assembleDebug`: passed.
- Added `ImeReferenceSurfaceTest`: compact header/removal of permanent rows, narrow-width toolbar bounds, hidden idle candidate strip, tools and accessibility, bottom navigation, key geometry, symbol categories/literal routing, guarded emoji/recent history, and native bitmap renders of all three keyboard layers. Updated existing palette, kaomoji and layout expectations.
- Additional `:app:lintDebug` check: **not clean**, 13 errors in existing unrelated code/resources (RemoteMicrophoneActivity permission handling, activity back navigation/fragment dependency, TV manifest declarations, older-API calls in OpenLessImeService, ImeTextCard constant, missing translations). No lint suppression or unrelated behavioral changes were introduced to conceal these.
- Debug APK uses the standard debug certificate matching the already-installed app. An initial APK using the other local debug key was rejected; matching key was identified by certificate SHA-256 and used instead. No uninstall or app-data reset.
- Native libraries and offline Rime assets are staged from the original installed APK; every packaged `.so` is byte-identical to that original. This is a Kotlin/UI-only iteration. Native host metadata remains `readyForDistribution=false`; local-debug acceptance is explicit, not a production-ready build.
- `adb -s 192.168.1.24:5555 install -r …`: succeeded. Chrome/device screenshots were inspected for letters, tools, emoji, numbers and symbols. The device initially showed the same `rime/en_dicts` initialization error visible in the supplied first screenshot; that status is not hidden or fabricated away. This is not an end-to-end ASR/cloud/Chinese-decoder qualification.
- AOCI was not run, and `CARGO_TARGET_DIR` was not reassigned.

Delivered APK: `/data/OpenLess-ime-reference-polish-debug-20261208.apk` (SHA-256 `67a804fd5e2048220f2c310aef1c494c7574c64e36e7825a5ff1c8896a9c4399`). Final matching-signature `install -r`: `Success`.

Local validation artifacts (not repository assets): `/data-win/openless-cache/agent/scratch/ime-reference-polish/`, containing Gradle logs/results, native renders, device screenshots, original-installed payload provenance and the debug APK under `gradle/app/outputs/apk/debug/app-debug.apk`.
