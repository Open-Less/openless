# Settings hierarchy / language implementation review

## Scope and source evidence

Work started on `harmony-ime-alignment` at `88d1b7250`.

The settings-related HTML was read directly, including:

- `docs/design/mobile-ui-wireframe.html:10154–10227`: UI dictionaries and destination metadata.
- `:10854–10940`: L1 inset groups and entry ordering.
- `:10942–11224`: voice, keyboard and typing controls.
- `:11277–11346`: appearance segment, accent name/swatches, canvas and language row.
- `:11550–11846`: native-looking form sheets, account password/server/restore forms and destructive action sheet.
- `:5842–6041`: account, help, release notes, privacy and license bodies.
- `:2911–2924`, `:3663–3730`, `:4155–4289`: swatch, action-sheet and bottom-sheet visual/motion definitions.
- `:16656–16696`, `:16945–17004`: anchored capture menu, canvas and interface-language event handling.

The HTML still has two separate keyboard/typing entries and cycles language immediately. The explicit task requirements override those two older prototype behaviors: one keyboard entry, five route-owned tasks, and an explicit language sheet. This document does **not** claim that all 17,560 lines of the HTML were read line by line.

## Local SDK / documentation consulted

SDK root: `/home/aeoform/.local/share/harmony/current/sdk`.

- `default/openharmony/ets/api/@ohos.arkui.UIContext.d.ts:4925–4966`: explicit `animateTo`, available since API 10; lifecycle restrictions.
- `default/openharmony/ets/component/common.d.ts:12548–12767`: `SheetOptions`, bottom-sheet height, drag bar, mask, close control, preferred type and dismissal.
- Local `devecocli docs search/read`: `faqs-arkui-692` (explicit animations), `faqs-arkui-1312` (popup external/back dismissal), `faqs-arkui-984` (popup color and blur).

No minimum-version increase, Web UI or AttributeModifier animation was introduced. The installed SDK and target device report API 26, not API 23. Linux `devecocli check compat versions` reports `compat only supports macOS and Windows`; this is a limitation, not a passed compatibility check.

## Implementation

- L1 has one keyboard entry. The old typing destination is replaced by five hidden-from-L1 task destinations, rendered in the required order on keyboard L2:
  1. 输入方案与词库
  2. 外观与布局
  3. 按键反馈与手势
  4. 智能辅助与快捷
  5. 跨端与实验能力
- L3 renders only its selected IME group. Translation / Core vocabulary controls live in the assistance task. Existing preferences, flush acknowledgment, password/editor ownership barriers and contacts picker remain intact.
- Task navigation uses the actual caller trail. Home's old typing shortcut now opens assistance; there is no dangling route.
- Appearance uses a start/end-aligned accent label/value and evenly distributed swatches. Five soft opaque sky stops track the chosen accent. Dark resource variants remain flat black; plain canvas remains neutral.
- Interface language opens a native bottom sheet with 简体中文 / English / 日本語 and a selected mark. Closing/back/outside does not save. Selection publishes only after preference flush and restores after cold load.
- English/Japanese product dictionaries cover primary navigation, settings categories, appearance and principal keyboard control labels/options. This is **not a claim of exhaustive translation of every existing status, hint, error or unrelated product page**. Unmapped text retains its source string. User-authored phrase contents explicitly bypass product-copy translation.
- IME option sheets show the current selection. Phrase/contact-source deletion now requires the custom destructive action-sheet task. Action buttons and swatches use component-owned `PressFeedback` / explicit `UIContext.animateTo`; reduced motion is respected. Existing anchored capture popup, settings surfaces and account sheets are retained rather than replaced with system menu/dialog defaults.
- `PanelLayout.ets`, `KeyHoldGesture.ets`, `SymbolGesture.ets`, build scripts and the resource-ID signing gate are unchanged. `CARGO_TARGET_DIR` was not overridden by the operator commands.

## Verification

- Native Harmony regression command: `node --test openless-all/app/scripts/harmony-*.test.mjs`: **193 passed / 0 failed**. Log: `/tmp/harmony-regression-final.log`.
- Full native-view lint: `devecocli check lint entry/src/main/ets --format json`: **0 errors / 130 warnings**, with no disabled rules. Reports are under `/tmp/harmony-lint-final-2.*`.
- IPC audit and exact prototype icon extraction check pass.
- First build: real Rust/Rime + ArkTS/Hvigor compilation succeeds, all 34 Hvigor tasks execute; signing resource gate verifies **53 semantic color references**; HAP signature verification and device replacement install succeed.
- A source/staging byte comparison caught two last-minute source changes not included in that first package. The second full script build succeeds (Hvigor 28.328s), again verifies all 53 semantic references and signs successfully. All 90 checked ArkTS/color source files match final staging byte-for-byte. Final HAP signature verification and `hdc -t 192.168.1.3:38563 install -r` both succeed.
- Final signed HAP: `/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`, version `2.0.4` / code `244`, SHA-256 `686c4f1e0a7eb15f99a079f8e4fb341d5308d63825e896f1c0e58e5b27fd400e`. Build and install logs: `/tmp/harmony-build-final.log`, `/tmp/harmony-hap-verify-final.log`, `/tmp/harmony-install-final.log`.
- Device launch of both packages is blocked by lock-screen error **10106102** (final attempt: `/tmp/harmony-start-final.log`). An old PID was not counted as evidence for the newly installed package. Until the device is unlocked, startup, process-level crash inspection, screenshot comparison, sheet gestures and API-23 hardware acceptance must remain explicitly unverified.

Final build/install and regression counts are recorded in the delivery response. Remaining acceptance gaps: exhaustive HTML line-by-line review, complete deep-page/status Japanese coverage, API-23-device/desktop compat validation, and unlocked-device visual/interaction acceptance. This change must not be described as complete acceptance of all those items.
