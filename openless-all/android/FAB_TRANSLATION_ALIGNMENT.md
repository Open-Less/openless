# Android FAB / Translation HTML alignment

## Authority

`docs/design/mobile-ui-wireframe.html` is the authority, specifically P07
(`FAB Menu`) and P12 (`TranslationView`), including the interactive simulator,
not the older static translation arc or an inferred Material design.

## Comparison checklist

| HTML evidence | Native implementation |
| --- | --- |
| `.nav2-menu`, `.nav2-menu-item` (3062–3108): one 202px container, radius 28, inset 8, transparent 48px rows, gap 2, 16px medium text, icon 20, icon/text gap 12, row horizontal inset 14 | `FloatingMainDock`: one overlay/menu with these dp/sp dimensions, no separate row capsules or Material button insets |
| `fabMenu` / `contextualMenuByTab` (4964–4980), `nav2MenuItemsHTML` (10137–10154) | Grid / translate / clock, in market / translation / history order. Vocabulary adds Add word first; styles adds Import style pack first; contextual items are accent-colored and separated from global items |
| `.nav2-fab-backdrop` (2938–2948): blur 14 and light/dark scrim; root recedes without moving the four-tab dock | Overlay mounts below the actual dock. API 31+ uses RenderEffect; API 26–30 uses a downsampled native snapshot with separable blur. The body scales independently; the dock stays in place and interactive |
| `.lg-fab-flyer`, `.nav2-fab-glyph`, SVG `ol-lg-fab-light/dark` (3008–3060, 4866–4883) | `LiquidFabField` renders the two blurred bodies together and applies alpha threshold `26a - 13.5`, independently of crisp text. A 56dp body expands/rises into the menu, ending 12dp above FAB. Open runs 440ms, close 200ms; plus rotates 45 degrees. Reduced motion skips animation |
| Translation searchable body (10785–10854) | Output language, target languages, model, in that order. Each group has a 13sp header, 8dp header gap, 24dp card corners, 52dp minimum rows, 17sp labels, 16dp row horizontal padding, 14dp section spacing. Plain separators start at 16dp. Light translucent flat cards/dark flat cards follow the final `.nav2-sky-canvas` override (3296–3317) |
| Translation toolbar (11204–11210) | 44dp circular ImageButton with pencil, directly toggles editing; close glyph finishes editing. No overflow menu |
| Target-language edit slots / swipe rules (3517–3535, 3606–3671) | Red minus disks and reorder handles appear only in edit mode. Handles support native drag/drop and persist order. Outside edit mode a 64dp horizontal reveal exposes a 40dp icon-only destructive circle; long press exposes the same inline action. Gesture cancellation does not delete |
| Add-language row and dedicated page (10837–10840, 11261–11283) | Accent `+ Add language` row inside the same card, not a filled button. Dedicated in-page language picker lists only missing catalog entries, with 16sp names and trailing plus. Back returns to Translation |
| Default-language origin submenu (4041–4072) | Right-aligned 192dp popup, 6dp inset, 22dp radius, 40dp rows, gap 2, 15sp medium text and an active checkmark; opens with top-right clip reveal. Selection saves immediately, with no separate Save button |
| Bottom search and empty-state branches | A 48dp native search bar filters target names and language codes. Empty targets and no results are distinct. No extra enable-target/current-configuration rows |

## Persistence and backend boundaries

- Android's real host exposes exactly one Core `translationTargetLanguage`, not
  a multi-target translation engine. Default output changes go through
  `update_setting_fields` with the current `expectedRevision`. Responses must
  confirm both the target value and an increased revision.
- The UI's target-language shortlist/order is stored in Android private
  preferences (`native-translation-page/targets`). It is not presented as a Core
  multi-target configuration or a cloud-synchronized list.
- Removing the default first saves the next language (or an empty target if the
  list becomes empty). Only a confirmed save removes it from the shortlist.
- Lost acknowledgements/stale writes are reconciled by reading current host
  state. Dispatched writes are never automatically replayed. Subsequent writes
  use the refreshed revision. Unsupported hosts are read-only.
- Model text comes from the preferred enabled LLM channel's real model field
  when supported, with channel-name/unconfigured fallback, not a hard-coded
  `deepseek-chat` from the mockup.

## Validation / delivery

- Full `:app:testDebugUnitTest`: **609 tests, 0 failures, 0 errors, 0 skipped**,
  across 80 suites, including native-pixel liquid-field rendering, FAB geometry,
  contextual action ordering, default-language persistence, two sequential CAS
  writes, lost acknowledgements, reorder/removal persistence, empty/add/search
  states, direct edit entry, read-only behavior and cancelled swipe gestures.
- Fresh Kotlin/DEX/resources assembled as ARM64-only Debug. Existing staged
  native libraries/Rime data were reused; no Rust/native source changed. Host
  readiness remains `readyForDistribution=false`; this is local debug acceptance,
  not a production-distribution claim.
- APK: `/data-win/openless-cache/agent/scratch/OpenLess-android-fab-trans-arm64-debug.apk`.
- APK Signature Scheme v2 and 16KiB zip alignment checked. The debug certificate
  matches the already-installed application's certificate. `adb -s
  192.168.1.24:5555 install -r` returned `Success`; no uninstall or data reset.
- Full build/test log: `/data-win/openless-cache/agent/scratch/android-fab-trans-full.log`.
- Physical device is Android 10 (API 29). After installation it was at the secure
  password lock screen. On-device visual/gesture acceptance remains pending
  owner unlock; successful installation and JVM tests are not a claim of
  pixel-perfect physical-device acceptance.

## Repository cognition status

AOCI maintenance was attempted but is blocked by pre-existing repository-wide
index drift (hundreds of missing/stale objects and 117 orphan entries), with no
current semantic batch, no pending Recovery and no third-party conflict. This
Android task does not delete unrelated index entries, rewrite Root/Meta, or
claim whole-repository cognition alignment. The business changes and their
source-bound evidence are documented here; the global index debt is separate.
