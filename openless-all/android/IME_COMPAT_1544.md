# Native main UI / PR #1544 compatibility integration

## Integrated ancestry

- Worktree/branch: `android-native-main-ui` (starting at `cee814500`).
- Fetched `origin/beta`: `a57d64756` (including SQLite/WAL storage migration).
- Fetched `fork/feat/ime-tx-foundation`: `1e610e161`.
- Separate merge commits preserve both histories. Main navigation, settings sheets, account flows, recording ownership and overlay authority remain native.
- Dictionary note/phrase edits now use the SQLite transaction and preserve identity, note semantics and collision rejection. Android preference patches retain profile-aware validation plus installed-model/language checks.
- PR writer-owner, readback/receipt, one-shot grant, quarantine and private-field safeguards remain intact. A full JNI run exposed a separate AI request-ordering race: a late candidate publication could overtake the asynchronous provider claim, which correctly failed closed with `replay`. `generateAi` now retires the old candidate epoch before reserving the claim; it does not alter focus, write authority or native replay checks. A gated-decoder regression reproduced the failure before the fix.

## Main App controls

The existing Keyboard / Typing routes retain the wireframe's preview, height and haptic controls. `NativeImeSettingsView` extends the same inset groups, native switches and settings pickers rather than embedding a WebView or replacing the rewritten navigation.

| Surface | Production configuration / behavior |
| --- | --- |
| Keyboard feedback | `ime_key_popup`, `ime_key_sound`, `ime_secondary_preview`, `ime_number_row`, `ime_candidate_size`, `ime_preedit_candidates` |
| Gestures | Exclusive `ime_letter_gesture_mode`; `ime_swipe_symbols`, `ime_hold_delay`, `ime_swipe_distance` (distance, not an invented swipe timer) |
| Presentation | Normal, left/right single-hand, floating, split; local fonts. Persisted preferences load only when an eligible transactional owner is attached; private/unverifiable editors keep normal presentation. |
| Handwriting | Pro `handwriting`; `ime_ink_width`, `ime_ink_color`, `ime_ink_fade` |
| Toolbar | Visibility and ordering via the existing `ImeToolbarConfig` keys |
| Rollout | `ime_actor_enabled` defaults off; speech draft, learning and calibration remain independent opt-ins subordinate to runtime eligibility |
| Chinese scheme | Full Pinyin; Flypy, Natural, Microsoft, Sogou, ABC, Pinyin Jiajia and Ziguang double Pinyin; Wubi 86/98. Writes only pro configuration, never overwrites legacy Rime scheme. |
| Asset status | Actual APK membership of Wubi dictionaries and optional ~382 MB Wanxiang LTS grammar. Presence is not deployment readiness; no unverified download or fake installation success. `--wanxiang` remains the verified packaging opt-in. |
| Fuzzy Pinyin | All ten pro mask bits and penalty, separate from legacy Rime fuzzy settings |
| Typing | Simplified/traditional, T9, double-space punctuation, Shift lock, Chinese/English and digit spacing, Emoji, date/time templates |
| Calculator | Truthful built-in transactional formula-candidate guidance; no nonfunctional switch |
| Clipboard | Separate local history and auto-recommendation switches; no automatic system clipboard read; explains 20-entry/one-hour limits |
| Phrases | Production bounded catalog/editor: search, categories, pinning, edit/delete, date/time templates; optional body-prefix recall |
| Contacts | Explicit navigation to permission/import/delete management; local only, not ASR upload |
| AI/translation | Independent opt-ins, source-send disclosure, per-request confirmation and preview-only insertion/replacement |
| LAN microphone | Explicit navigation to the native pairing/scanner page; no recording from settings rendering |
| Cleanup | Confirmed request to clear experimental learning/rejections/calibration/symbol frequency without deleting legacy dictionaries |

All new main-App preference mutations join `OpenLessMigrationState.settings`. Delayed pickers merge individual pro fields into the latest JSON rather than overwriting concurrent phrase/settings changes. Rejected phrase commits roll back the editor's optimistic model and never show a success notice. Owned sheets dismiss when the page detaches.

The standalone `app/.../OpenLessNative.kt` now declares the five PR JNI methods; staging intentionally excludes the legacy bridge containing WebView declarations. Rust exports and JVM native integration tests verify the real bridge, not just UI compilation.

## Verification and packaging

- Android Rust host: 164 unit tests + 3 capture-reservation integration tests passed.
- Core IME-related tests: 266 passed (3 existing ignored tests; `ime_` filter).
- Rime source-integrity tests: 4 passed; stage-cache tests: 2 passed.
- The pre-PR Rime CMake build cache referenced the old shared source layout. It was retained as `build-rime.pre-1544-source-layout`; the new build uses PR #1544's verified per-platform working sources. No source-integrity check was disabled.
- Final full JVM/Robolectric run: **777 passed, 0 failures, 0 errors, 0 skipped**, across 97 classes. `IME_LIVE_JNI_LIBRARY` points to this worktree's host build; all 52 live-session and 6 speech-draft tests actually ran. The AI candidate/admission race was reproduced deterministically before the fix and the complete live-session class passed afterward.
- Main-App regression coverage includes 10 settings/JNI/search tests plus phrase persistence rollback coverage. The full test run is unfiltered (`:app:testDebugUnitTest`).
- Build uses the operator-provided `CARGO_TARGET_DIR` unchanged. Heavy Gradle/staging/log artifacts are under `/data-win/openless-cache/agent/scratch/ime-compat-1544/` and the uniquely created `android-debug-acceptance.*` workspace.
- APK is a standard debug-signed, ARM64-only local acceptance build. Real Rust/Rime/Sherpa payloads are required; host metadata remains `repository-bootstrap`, `readyForDistribution=false`. This is not a release/distribution readiness claim.
- Installation must use `adb -s 192.168.1.24:5555 install -r`; never uninstall or reset app data to bypass signature/version errors.
- No remote push is part of this task.

## Final artifact and device result

- APK: `/data-win/openless-cache/agent/scratch/OpenLess-android-ime-compat-arm64-debug.apk`
- Size: `92,582,361` bytes.
- SHA-256: `7e8224824d84a49faec9e8e3584cf8505a67ee281b3180bab8cd4e1e387a78be`.
- Payload/signature/ZIP alignment verification passed. Both Wubi dictionaries and the pro `zh.tsv` / `en.tsv` lexicons are bundled; optional Wanxiang grammar is not bundled.
- All five new JNI symbols were confirmed in the packaged stage's ARM64 host library.
- `adb -s 192.168.1.24:5555 install -r ...`: **Success**. Installed versionCode `244`, versionName `2.0.4-Beta.1-local-debug-acceptance`; no uninstall or app-data reset.
- Cold-start `am start -W -n com.openless.app/.MainActivity`: **Status: ok**. This is not a claim of end-to-end on-device cloud ASR, contact import, or LAN peer interoperability testing.
- Final build workspace: `/data-win/openless-cache/agent/scratch/android-debug-acceptance.4sJy6gHo/`.

AOCI Whole-Index loading was explicitly waived by the operator. The current tool gateway exposes no `aoci_maintain` tool; no cognition/index semantics were fabricated or rewritten.
