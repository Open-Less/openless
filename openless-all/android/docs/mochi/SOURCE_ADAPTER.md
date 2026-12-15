# Shared control source adapter

This is a local Apache-2.0 source subset, not a linked Mochi library. The
coordinates in COMPATIBILITY.md remain unused. No checkout, external theme,
new dependency or repository is needed. Target: the existing Kotlin 2.2.10 /
Compose Foundation 1.8.3 candidate, not the default Views host.

Verified HKLHaoBin/mochi-compose commit `ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3`,
tree `0e55e5c2baecd800acf0d502f6ebbc21baa0af7f`. Git blob IDs and repo-relative paths:

```text
25ee6810336be2bab00d489fed078b41e8ddfd10  mochi-compose/src/main/java/ui/feice/mochi/basic/Text.kt
b26c3566be26acdefbd373984537e714bd6406fd  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiButtonDefaults.kt
53c23f39dfd3b566daac66ea495e75564477bea8  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiButton.kt
74701a0cfea4dab805f97abeda0948f212c86882  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiSearchBar.kt
51ac41bf754c73f231b1fc337034f72af1c691aa  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiFloatingActionButton.kt
d645695673349e3947e8e5ae42332d0ac3164cd7  LICENSE
8cf11c18d23a7e141496352b5d1efcb152d258cc  THIRD_PARTY_NOTICES.md
```

## Production paths and modifications

- ComposeMochiShell → SettingsRoute → OpenLessSemanticButton (Save settings)
  and OpenLessSearchField. In designsystem/mochi/MochiMeasuredText.kt,
  Text / MochiMeasuredText use explicit product styles, not theme locals or
  crossfades. MochiScaleAutoSize.getFontSize and hasAutoSizeOverflow retain
  exact-size probing, the minimum probe, half-sp binary search, ellipsized
  line detection and final layout cache correction. Apply ButtonTextMinFontScale
  (80%) to plain labels and, locally, hints. Explicit multiline labels wrap
  without shrinking. The editor value never passes through autosizing.
- In designsystem/mochi/MochiControls.kt, MochiButtonContent takes the
  centered content path from MochiButtonImpl, replacing group padding and
  the single-line local with product padding and an explicit label policy.
  Custom RowScope content bypasses the label path entirely. MochiSearchDecoration
  adapts MochiSearchBar's center-start overlapping empty hint and input;
  no extra editor, requester, icons or fade. The hint clears only its own
  semantics. The caller modifier and accessible name stay on BasicTextField.
- ComposeMochiShell → GlobalDockAndFab → GlobalNavigationFab uses both the
  custom menu row and OpenLessFloatingActionButton. Modifier.mochiAction
  shares MochiFloatingActionButton's solid enabled/disabled container and
  press-dependent shadow selection with the ordinary button. Instead of
  flex, custom shadow rendering or continuous interpolation, a single
  Foundation clickable supplies press state to a 0/2 dp layer. Flat/forced
  colors and reduced motion suppress lift. Busy actions are disabled and
  expose indeterminate progress without a frame loop. The product keeps
  its focus border, touch sizes, centered BoxScope slot and solid fallback.

The module's main resources include META-INF/openless-mochi/LICENSE.txt and
NOTICE.txt (attribution, changes and source IDs). The upstream notices were
checked: no glass engine, proprietary curves, shaders, backdrop, overscroll,
icons, sounds, fonts, dictionaries or other assets are included. Recheck
notices and blobs before updating. Replace the internal calls in
OpenLessDesignSystem.kt to remove this subset without changing callers.

MochiSourceAdapterContractTest guards production wiring and isolation at
source level. Compilation, package inspection, performance, visual and
assistive-technology behavior require separate verification.
