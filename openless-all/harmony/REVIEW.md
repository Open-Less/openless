# HarmonyOS mobile alignment — independent review handoff

## Current follow-up: market expanded search and mobile detail stack

- Re-read the final `nav2-bottom-search-wrap`: the missing action is the separate 48vp close-search circle with an 18vp xmark, distinct from the conditional in-field clear icon. New native `MarketSearchBar` keeps those actions separate; close clears the query through the existing debounce and clears keyboard focus without leaving the market. Search/xmark SVGs are generated directly from the HTML icon registry in light/dark resources, with generator `--check` coverage.
- Market cards now open a full mobile detail page, not the old desktop-style sheet. One retained list/detail/content host preserves search and list state. Shared system/header back pops content→detail→list before leaving the market route. Summary survives asynchronous list replacement via the selected real item snapshot/detail response.
- Detail follows the mobile hierarchy: inline back/title, sparkles/name/description summary card, author/download/like metadata, grouped prompt/examples entries and one full-width primary action. Labels transition only from confirmed Core snapshots: 下载并安装→使用此风格→当前使用. Disabled local packs are re-enabled through Core before activation; refusal never fabricates current state. Duplicate current-use/install actions are inert.
- Prompt content is from real `marketplace_detail`. The current remote Core DTO does not contain examples; uninstalled examples therefore show an honest installation hint with copying disabled, while installed examples come from the real local StylePack and copy their displayed input/output text. No prototype sample sentences or fake remote examples were added.
- Validation: **121/121 Harmony tests**, official lint **0 errors / 105 warnings**, staging native build successful; icon-generation check, IPC audit and diff checks pass. Tests cover separate clear/close, mobile hierarchy, real install/activate/failure labels, prompt/example copying and one-level back. No protected IME files or AttributeModifier animation calls changed. SDK matching remains staging-only.


## Current follow-up: Styles cleanup and native market rewrite

- Removed the redundant normal Styles footer links (create, market, text-model setup). The prototype's empty-state browse/import actions remain. Installed-card sparkles and toolbar pencil/plus now use exact HTML `ic()` outline SVG geometry, generated alongside home icons with native light/dark resources and canonical accent/ink colours. `extract-home-icons.mjs --check` verifies all seven assets against the actual prototype registry.
- Market now renders compact 92vp rows: title, one-line description, author/download metadata and a 74×32 获取/已安装/使用中 pill, without a placeholder leading icon or permanent login/sort footnote. A native 48vp bottom search bar retains 300ms debounce, with generation checks for older replies. Pull refresh/retry and a native sort/category/account menu preserve real functionality; categories derive from returned tags, not invented server options.
- The actual Core list contract supports query/sort/limit, **not cursor or offset**. Load-more increases the bounded prefix limit 50→100→150 (maximum 500), deduplicates IDs, and stops when the server returns fewer items or cannot grow the prefix. Refresh resets the limit. No unsupported pagination fields or fake records are sent.
- Detail now calls the real `marketplace_detail` adapter and displays the returned prompt, with loading/error/retry and bounded native scrolling. Late detail responses and replies after leaving market are discarded. Installation remains through Core; installed/active badges derive from the refreshed local pack snapshot, while market list identity, selected ID and search text remain unchanged. Duplicate installation guards and existing GitHub device flow/like actions remain wired.
- Validation: **116/116 Harmony tests passed**, full-source official lint **0 errors / 102 warnings**, icon generation check, IPC audit and whitespace checks passed. Added market UI/controller tests for real limit parameters, caps/dedup, debounce/out-of-order reads, tag filtering, install-origin matching, local-only post-install refresh and stale detail reads. No protected IME geometry/gesture/security files changed, and no AttributeModifier animation calls introduced.


## Current follow-up: clean Dock and final mobile Styles layout

Read the final `.nav2-capsule`, `.nav2-indicator`, `.nav2-tab`, `.style-card` and `renderNav2StylesBody` definitions. The intended Dock selection is a neutral 14% fill, not an elevated/shadowed selection surface. The outer glass platter retains its existing material, but the selection thumb now has zero shadow, tab/FAB system pressed overlays are disabled, and native pressed-state scale leaves opacity unchanged. Scale proportions match the prototype: tabs 0.93×0.90, FAB 0.92×0.90. No `instance.animation()` is called.

Installed styles now have a dedicated root (separate from the searchable market): scroll-linked inline title plus 34fp large title, 44vp edit/import actions, 12vp list spacing and stable-ID horizontal `InstalledStyleCard` rows. Rows use a 36vp sparkles tile, 17fp name / 13fp single-line description, constant 74vp action slot and 32vp visual pill. The confirmed active pack alone displays the filled 使用中 pill; disabled packs remain visible and enter details for re-enabling. Edit mode replaces the action slot with a remove circle or 内置 label without resizing cards; deletion still goes through confirmation/Core.

The root retains actual create, file import and market entry points. Detail has real prompt/examples entries, a segmented content view that copies the displayed backend text (not placeholders), and return-to-detail within the single sheet host. Existing prompt editing, ZIP import/export, enable/disable and builtin restore backend functions remain wired. No browser implementation or fake data was introduced.

Validation: **110/110 Harmony tests passed**, official lint **0 errors / 100 warnings**, IPC and whitespace checks passed. New `harmony-styles-ui.test.mjs` covers root/card structure, clean Dock feedback, confirmed switching/refusal, disable/re-enable, builtin restore protection, and real prompt/example copy. Existing runtime modifier crash regression remains. No protected IME gesture/layout/security files changed. Build uses the existing staging-only SDK alignment; no repository SDK pins changed.


## Current follow-up: single sliding selection and staged vocabulary removal

- Dock and vocabulary source filters now use the same native `SlidingSelection`: exactly one persistent bottom-layer capsule with a single shadow. Transparent equal-width buttons sit above it; only the capsule's translation animates. Old/new selected button backgrounds or shadows cannot overlap. Selection/offset is clamped to actual measured track width, including resize and invalid routes; reduced motion uses zero duration. This follows the final HTML `nav2-seg-thumb` model without any Web runtime.
- Source segments are equal-width slots rather than independently sized selected chip surfaces. Text/icon/accessibility state still follows the actual selected source, while the one background moves under the controls.
- Single delete, selected delete and clear await Core confirmation, then retain the exact same row IDs through **160ms opacity fade → 340ms height collapse → zero-height prune**. Rows below move up as the real layout height contracts. Removed the previous horizontal/scale exit effect, avoided whole-list refetch, and keep mutation busy gates until animation completion. Empty confirmed sets and destroyed pages complete safely; failure/unconfirmed IDs remain for retry. Reduced motion applies confirmed state directly.
- New `harmony-sliding-selection.test.mjs` verifies one thumb/shadow per control, transparent nonanimated button layers, geometry at multiple widths/rapid selections, stable IDs through both phases, zero-height pruning and lifecycle cancellation. Existing partial-failure, confirmation, security, runtime-modifier and IME contracts remain.
- Validation: **104/104 Harmony tests passed**, official full-source lint **0 errors / 98 warnings**, IPC audit and whitespace checks passed. Staging native build completed successfully with the existing staging-only SDK alignment. No AttributeModifier animation calls or protected IME geometry/gesture changes were introduced.


## P0 follow-up: device startup crash after 97e27dbe

**Evidence, not inference:** the faultlogger directory is permission denied on this production tablet. Retrieved the actual reports through `hidumper -s 1201 -a "-p Faultlogger -f jscrash-openless.hm.com-20020429-20261204090312"` and the matching `...090310` report. Device: HUAWEI MatePad Pro, XYAO-W00 7.0.0.111(SP16C00E111R1P2), app 2.0.4 / 152. Both report:

```text
Error message: Method not implemented.
at animation (arkComponent.js:4913:1)
at applyNormalAttribute (entry/src/main/ets/components/Kit.ets:44:8)
at applyUIAttributes (arkComponent.js:91:1)
...
at anonymous (entry/src/main/ets/components/ProductNavigation.ets:159:5)
at item (entry/src/main/ets/components/ProductNavigation.ets:158:46)
```

Root cause: `CommonAttribute.animation` is declared in the SDK but is an unimplemented runtime method on the ArkComponent object passed to AttributeModifier on this device. The new `CardPressModifier` called it during normal-state application of the first Dock Button, crashing initial render. This trace does **not** implicate fullscreen, SVG decoding or row transitions.

Fix: remove animation calls from **both** normal and pressed modifier paths; call scale and opacity separately (no reliance on chain return values), with no catch-and-continue masking. All card consumers reuse the corrected class. Declaration-chain Dock/dialog/list animations remain separate. New `harmony-runtime-modifier.test.mjs` recreates a bridge whose animation method throws exactly the observed error, checks initial/pressed/cancel states, and checks muted opacity and non-chain-returning bridges.

Validation: 100/100 Harmony tests passed, official lint 0 errors / 97 warnings, whitespace check passed, staging build and debug signature/package verification passed. Fixed HAP was installed successfully on 192.168.1.3:38563. **Post-fix launch validation is blocked by the device's credential lock**: `aa start` returns 10106102 (screen locked, automatic unlock refused), and no app PID is created. The device must be manually unlocked before claiming rendered UI / process survival. Do not repeat the earlier mistake of treating a successful install as launch acceptance.


## Current follow-up: phrase-only forms, canonical icons, immersive bars and motion

- Both vocabulary forms now contain only the phrase input, counter, live validation and relevant actions. Removed the note input/display entirely; existing Core note/source data is not destroyed or rewritten.
- Replaced approximate icons with the exact `KUBAI_LINE.outline` geometry selected by the final HTML `ic()` for `micOutline`, `keyboard`, `pencil`, `keyboardPlus`. `scripts/extract-home-icons.mjs` produces native light/dark SVG resources and its `--check` gate detects any divergence. Masks, relative sizes and optical centres are retained.
- Supersedes the previous nonimmersive assumption: API 9 fullscreen layout and transparent system bars let the root background extend underneath the bottom navigation strip. Index expands the background using API 10 safe-area attributes, while content applies the actual top inset and **max**, not sum, of bottom system/navigation insets once. Dock and task/search bars do not reapply those insets. Keyboard RESIZE avoids another bottom pad above the IME; failed/stale fullscreen setup does not publish active immersive state.
- Confirmed single/bulk deletions mutate stable-ID rows inside `UIContext.animateTo`; asymmetric opacity/translation/scale transitions animate row removal and sibling reflow. Stale pre-delete reads are invalidated. Backend refusal and partial failure keep unconfirmed rows, rather than animating fake success.
- Native pressed-state modifiers provide cancel-safe card feedback. All Dock destinations use the same indicator animation; route replacement is not wrapped in a whole-page animation transaction. Native confirmation controller open/close animations and dialog transitions honour reduce-motion. Lightweight word sheets retain native platform presentation rather than adding stacked custom gesture timelines.
- Validation: **98 Harmony tests passed**, official CLI lint **0 errors** (warnings reported separately), generated icon check, IPC audit and whitespace checks pass. Compile SDK matching remains staging-only; repository API 23 minimum and SDK pins are unchanged. No protected IME geometry/gesture/security files changed.

## Previous follow-up: seven portrait visual / interaction corrections

- Fixed the duplicate bottom-safe-area path: the non-fullscreen main window already ends above the system gesture area, so native TabBar/Dock height is now 56vp with zero extra bottom padding. The measured `navBarBottomVp` remains available for explicitly positioned controls, but is not added to the Dock again.
- Home's four shortcut illustrations now use a single 24×24 SVG stroke system (1.85 stroke, round caps/joins) in equal 30vp canvases with the same semantic ink. Removed the estimate sentence beneath the statistics; no extra subtitle is rendered between statistics and shortcuts.
- Added shared `cardShadow()` with a restrained light resource tint, and applied it to Surface/Group, home cards, style summaries and history previews. Dark card/float shadow resources are transparent; existing hairline borders remain.
- Replaced the vocabulary add/edit sheet's medium-height nested scroll layout with content-fitted compact fields, 44vp title actions, 52vp phrase input, counter, inline validation and note/actions only. New-word notes use the existing Core `add_vocab.note` contract; existing notes remain visible in edit mode.
- More now contains exactly **选择词条 / 清空**. Clear snapshots all current IDs, regardless of source filter; entries created after confirmation are not swept into that destructive operation.
- Added reusable native `@CustomDialog ConfirmDialog` with custom rounded card content, title/message, safe-default Cancel and red destructive confirmation. Single delete, selected delete and clear share this controller, cancellation and system-back policy; no `showAlertDialog` remains in vocabulary. Bulk deletion retains confirmed-only mutation / partial-failure retry semantics.
- Regression: **95 Harmony tests passed**, IPC audit `--check` and `git diff --check` passed. Official full-source CLI lint: **0 errors / 97 warnings**. Staging ArkTS compilation passed against the installed `harmony/current` toolchain; repository SDK pins remain unchanged.
- No Web/React implementation, no edits to IME `PasteButton` / `SecurityMode`, `PanelLayout.ets`, `KeyHoldGesture.ets` or `SymbolGesture.ets`. Device install/signature verification is separate from user visual acceptance.

## Previous follow-up: portrait Overview / Vocabulary real-device feedback

This pass starts from `a85b9753`; all uncommitted landscape-task changes were discarded before implementation. The landscape redesign is paused. The historical notes below describe earlier passes, not the current portrait screen contract.

- Overview now follows `renderNav2HomeBody` in `docs/design/mobile-ui-wireframe.html`: three native horizontally swiped Hero cards (224vp illustration, 26vp corner, 18fp title / 13fp subtitle), one three-column statistics surface (24fp values / 12.5fp labels) and a 2×2 native shortcut grid. The incorrect recording surface and custom dashboard are no longer rendered on Overview. Hero art is an illustration, not an active recording/authorization state. Statistics come from Core activity/history; saved time is explicitly labelled as an estimate at 40 chars/minute.
- Vocabulary now follows `renderNav2VocabBody`: 44vp top-right Add and More actions, source filters, 54vp phrase-first rows inside a 22vp surface, direct edit on row tap, and a native More menu for selection/search/presets/corrections. Selection supports per-row toggles, select/deselect all, exit/system-back, and a bottom count/delete bar replacing the compact Dock. Bulk deletion requires native confirmation and only removes IDs confirmed by Core; partial failure keeps remaining selections for retry. Single-edit live duplicate/length validation and destructive confirmation remain.
- Dock bottom position now reserves only the actual `navBarBottomVp`; removed its extra top/bottom offsets. Scroll clearance is based on actual Dock height + content gap rather than a hard-coded 104vp bottom offset.
- Removed main-App voice subwindow classes, page registration, preference publication, settings toggles and shortcut. Main-window keyboard dictation and native IME controls remain. `PasteButton`, `SecurityMode`, `PanelLayout.ets`, `KeyHoldGesture.ets`, `SymbolGesture.ets` are unchanged.
- Validation: 90 Harmony tests pass, official CLI full-source lint reports 0 errors / 95 warnings, IPC audit `--check` and `git diff --check` pass. New `harmony-portrait-ui.test.mjs` covers carousel routes, real metrics / late snapshots, direct editing, multiselection, confirmation cancellation, stale selections, duplicate submission, partial deletion failure and system back.
- Packaging continues to use `harmony/current` in the cache staging copy, with only staging's compile SDK adjusted to 26.0.1 to match the installed CLT. Repository compile/minimum/target SDK pins are unchanged. Local debug signing and device installation do not constitute final visual acceptance.


## Baseline and scope

- Branch: `harmony-ime-alignment`.
- Pre-merge native App / IME checkpoint: `be92f258` (72 Harmony tests passed before committing).
- Merge: `67c819fa`, incorporating `origin/beta` at `3ae4ba20`.
- Design sources: `docs/design/mobile-design-summary.md`, `mobile-ui-interaction-audit.md`, `mobile-ui-inventory.md`, and the final `DESIGN_SPEC.navV2` / P01–P16 boards in `mobile-ui-wireframe.html`.
- The inventory contains archived navigation descriptions. Final HTML and summary take precedence: **概览 / 词典 / 风格 / 设置**, with **市场 / 翻译 / 历史** in the global menu.
- HTML is a design reference only. No Web/React runtime or assets were added to Harmony.

## Merge decisions

Eleven conflicted paths were resolved:

- `.github/workflows/ci.yml`: use beta's unified CI architecture (including its Harmony HAP job).
- `.github/workflows/release-harmony.yml` and five retired CI/release scripts/tests: accept beta's removals; do not resurrect obsolete workflows alongside `scripts/cicd/`.
- `openless-all/README{,.zh}.md`: retain incoming documentation, but point Harmony builds to the native `build-harmony-app.sh`, not the deleted Web frontend builder.
- `prepare-harmony-sdk.sh`: retain the branch's checksum-pinned, ordered API 26 SDK shards, SDK validation and API 23-compatible product contract. API 26 is the compile toolchain, not the minimum device API. Adapt the incoming packaging test to this SDK source contract; the existing executable SDK fixture tests remain in place.
- `ipc-audit.json`: regenerate from merged sources, rather than picking either branch's counters. Result: **208 total / 112 wired / 96 unimplemented**. This audit includes shared desktop IPC names; it is not a claim that every command has a native mobile screen.

## Changes against the final mobile design

| Design / audit | Native Harmony change |
| --- | --- |
| DOCK-01 / FAB-01 / P01–P08 | Replace compact dual-dock expansion with four stable root buttons and a separate 56vp native menu button. Native `bindMenu` handles popup dismissal, focus and viewport placement; do not embed the HTML Portal/metaball implementation. |
| SET-01 / P08 / P11 / P12 | Add explicit market routing; treat history, market and translation as secondary tasks. Hide/disable compact Dock there and restore the originating root on back. Preserve the wide native rail and PC shortcut ordering. |
| DOCK-01 / SET-01 | Reserve 104vp plus the actual navigation-bar inset below compact root content. Retain wide-window rail clearance and capsule collision handling. |
| HIST-01 / M08 | Place compact history search below the list; keep it near the list on wide workspaces. Reject inverted calendar dates without mutating the accepted range. Compute exclusive end using the next calendar day, not a fixed 24-hour addition. |
| MKT-01 / M14 | Place compact market search below the list. Installation updates installed badges from the confirmed local pack snapshot without refetching/replacing the entire market list or clearing its query/selection. |
| VOC-01 / M09 | Validate trimmed, case-insensitive duplicate phrases and 20-character limits before add/edit IPC. Disable invalid additions, display inline validation, reject repeat submissions while busy. Core remains the persistence authority. Remove the lightweight vocabulary sheet's drag handle. |
| BG-02 / keyboard palette | Match App dark canvas/surface to `#000000` / `#1C1C1E`; neutralize IME selected-panel fill, remove dark key shadow and use the design's blue microphone accent. |
| API 23 / native platform | Add an all-view regression check against `Blank()` in Stack ancestry. Keep existing version guards for optional API 26 dock material, native `PasteButton`, SecurityMode policy, and IME geometry/gesture ownership. |

`PanelLayout.ets`, `KeyHoldGesture.ets`, and `SymbolGesture.ets` were not changed in this alignment pass.

## Verification and acceptance boundaries

Run from repository root:

```sh
node --test openless-all/app/scripts/harmony-*.test.mjs
node openless-all/harmony/scripts/audit-harmony-ipc.mjs --check
git diff --check
bash openless-all/harmony/scripts/build-harmony-app.sh
```

Final results: **79 tests passed, 0 failed**, IPC audit `--check` passed, and `git diff --check` passed. The native build completed successfully, generated a locally debug-signed `entry-default-signed.hap`, and `verify-harmony-hap.sh` verified its signature, native libraries, Rime data and absence of the removed Web bundle. HAP identity: **2.0.4 / 152**, minimum API metadata **60100023 (6.1 / API 23)**, compile SDK **26.0.0.105**.

The new design regression file exercises native navigation/back origins, Dock visibility, phrase validation, date rejection, market refresh behavior, dark tokens and Stack ancestry. Existing IME security, clipboard, voice, layout, multi-input and SDK tests remain part of the suite.

Build output is outside the checkout under `/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/`. Local debug signing is not AppGallery/release signing. Compiler warnings (including potentially throwing system APIs and deprecated `showOptionalInputMethods`) still require review; a successful compile is not an API 23 device test.

### Remaining design / device acceptance work

This is **not** a declaration that all P01–P16 interactions have reached pixel/motion parity:

- Native menu replaces the HTML's exact metaball/anchor-morph animation. Full shared-container transitions, interactive cancellation, staged multiselect/Peel and reduced-motion behavior need independent native interaction review; do not treat the browser prototype's audit results as Harmony results.
- The current settings presentation, full real-keyboard settings preview, multilingual text/search coverage and full translation-target editing need further inventory-to-native review. The existing functional UI has not been wholesale rewritten to simulate missing backend capabilities.
- Account/E2EE, provider errors, ZIP validation, model preparation and live synchronization must be tested against real Core/service results, including refusal and cancellation paths. No fake successful login/unlock/import states were introduced to imitate the prototype.
- Test API 23 phone: bottom gesture bar, rotation, keyboard hide/show, password/security mode, permission denial, explicit secure paste, voice cancel/review/write and app/IME configuration synchronization.
- Test portrait tablet and PC/2-in-1: resize across breakpoints with drafts/selections alive, split keyboard, native rail, focus/keyboard activation, shortcuts and floating capsule collision/hide behavior.

**Handoff status:** suitable for independent review and test-HAP packaging/device testing. Not yet a final design-completeness, release-signing or real-device acceptance sign-off.

## Follow-up: Settings L1/L2 and three-form-factor navigation

The settings page no longer exposes every editable group at L1. `Nav.settingsItems()` is the shared route/label/group registry for both the compact root and wide settings index:

| L2 route | Entry | Retained controls |
| --- | --- | --- |
| `settings-models` | 模型与语音 | Models/providers, pipeline status, input device, microphone meter, system speech trial |
| `settings-keyboard` | 键盘与输入 | Native IME guidance, secure clipboard guidance, translation output language |
| `settings-general` | 外观与通用 | Theme, current interface language, updates, help, licenses, version |
| `settings-account` | 账户与同步 | Real GitHub device flow and existing backup/restore/delete/logout actions |
| `settings-desktop` | 平板与 PC | App-local shortcuts, floating capsule, transcript visibility/font size |
| `settings-advanced` | 高级设置 | Microphone permission, recording retention/history clearing, diagnostics and platform contract |

- L2 owns a secondary route: compact Dock is hidden/disabled and shared back returns one level to Settings. Credentials and system speech trial return to their originating settings category.
- One Settings component and a retained L1 scroll tree preserve root search/scroll during L1/L2 navigation. Wide windows add a native category index, not a separate state model. Narrow 2-in-1 windows can still configure desktop features.
- L1 search returns entry points by visible category names and row keywords; separate L2 search is scoped to the selected category. Compact L2 search is below content and clears the live bottom navigation inset; root content retains 104vp + inset Dock clearance.
- Category changes cancel login and release microphone monitoring; a generation guard also stops a delayed microphone start after leaving its page. Preferences still render the snapshots returned by Core.
- No new Web/React UI, security-policy changes or edits to `PanelLayout.ets`, `KeyHoldGesture.ets`, `SymbolGesture.ets`.

Validation for this follow-up: **87/87 Harmony tests passed**, `git diff --check` and IPC audit `--check` passed. Official CLI lint using `DEVECO_CLI_CLT_PATH=/home/aeoform/.local/share/harmony/current`: **0 errors / 100 warnings** for the full scan; Settings alone has 2 existing advisory warnings (deep-clone and state-loop access).

Toolchain caveat: `current` now resolves to CLT **26.0.1.450**, while the repository pins compile SDK **26.0.0**. The standard builder stops at this version mismatch. To independently validate the new ArkTS, only the cache staging profile was temporarily matched to compile SDK **26.0.1**, retaining minimum **6.1.0(23)** and target **26.0.0**; official `devecocli build` then passed. The resulting debug HAP was locally signed and verified. No repository SDK-version change or standard-builder-success claim is implied; SDK pin/toolchain alignment remains a separate packaging prerequisite.

## Current follow-up: Dock index, market error isolation and translation targets

- Dock indicator index now derives from `Nav.rootOf(route)`: settings children, market and translation map to their owning root instead of `-1`, which previously hid/jumped the thumb. Active icon/label use the same root mapping. Indicator timing now follows HTML `--m2-dur-indicator` = 340ms spring-pop (reduced motion 0), replacing the short 280ms dock handoff. No AttributeModifier animation call was added.
- Market first-load no longer reports a false network error: the shared `error` state is no longer written/cleared by market loading, auth-status failure is treated as signed-out rather than a list failure, and only `marketError` drives the market error card. Removed the redundant refresh menu item (pull-to-refresh remains).
- Translation targets rewritten as a native mobile page: large title/edit action, default output language + enable switch, filtered target-language list with active check and editing remove control, add-language entry that focuses bottom search, real model row, current translation configuration (target + real PolishMode writes), and bottom `MarketSearchBar`. Canonical native language names and `/translationTargetLanguage` writes are unchanged; no invented `/translationEnabled` field.
- Validation: 124/124 Harmony tests pass, official lint 0 errors / 105 warnings, staging native build success. New tests cover Dock root mapping/timing, market error isolation/auth failure/removed option, and translation page structure/real writes.

## Current follow-up: Dock replay, market header/loading

- Root cause of Dock replay: `SlidingSelection` had an implicit `.animation()` on the translated thumb. Every width remeasure or parent reflow restarted that attribute animation from its initial x, so tapping then waiting replayed a left→right slide. Removed it. Selection now updates `thumbX` through explicit `UIContext.animateTo` (340ms Friction, 0 reduced motion) **only** in the `selected` watcher after the track has been measured. `onAreaChange`/first layout sets the target directly. `ProductDock` remains mounted inside the single AppShell Tabs host; route changes only alter props.
- Dock selected index and primary button state both map through `Nav.rootOf`, so secondary routes (settings children/market/translation/history) never produce `-1`.
- Market top-right: removed the entire more/menu control and its sort/category/account menu; the trailing 44vp slot is empty like the final prototype. Removed the now-dead category/menu helpers.
- First-load experience: native `LoadingProgress` with “正在加载风格市场…” (or “正在重新连接…”). Public list is fetched before supplemental auth status; auth failure is ignored. A transient list failure silently retries once after 700ms, only surfacing a friendly network error if the retry also fails. Retry budget is not reset by the retry itself, preventing loops. Loading/error are isolated from local style errors.
- Validation: 125/125 Harmony tests, official lint 0 errors / 105 warnings, staging ArkTS build success. Tests cover root mapping, explicit-only indicator animation, absence of top-right menu, progress UI, one-shot auto retry and final error.

## Current acceptance correction: Translation and market async isolation

The preceding translation enable/configuration blocks and UI-level market silent retry are historical and **superseded**. See [TRANSLATION_MARKET_FIX.md](TRANSLATION_MARKET_FIX.md) for the Android source comparison, direct edit action, revision-bound language picker, async request-chain evidence, removed ordering controls, test results and actual device-validation limits. Current gates: 134/134 Harmony regressions, 15/15 Rust Host tests, official lint 0 errors / 105 warnings, native CLI build/signature/overwrite installation/startup passed. Installation/startup is not a claim of completed interactive page acceptance or API 23 device testing.
