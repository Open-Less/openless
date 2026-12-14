# Candidate route and motion seams

MainActivity → ComposeMochiShell. The debug candidate uses the existing host and bridge. ReturnToViews and HostModeResolver.EXTRA_FORCE_VIEWS remain the rollback. No APK or runtime assertions here.

- P01 Home → retained records or settings shortcut. P02 Vocabulary → P03 Add or menu → P04 selection. Confirmed removal uses sequential native acknowledgements, not an atomic batch. Reload after uncertainty. No native identity-preserving undo, confirmed share or keyboard sync.
- P05 StyleRoute and P06 SettingsRoute keep the original load, edit, save and recovery callbacks. P07 FAB → P08 History → P09 lifted record or P10 selection. The Activity owns detail, transient modes, FAB and parent Back. ChildPage delegates when no local dismissal is active.
- P07 → P11 market or P12 translation follows the existing Styles subsection, including restoration. The market fails closed without a catalog; device locale choices are an explicitly unsaved preview, not engine support.
- P01/P06 → P13 Voice, P14 Keyboard or P15 Developer → P16 editor → picker. Restore only section, portal kind and request counters. Drafts, preview changes, pending work and credentials do not enter the saved projection. Permission does not start recording. Model checks, secondary saves and provider validation have no matching command.

## ELEMENT_ANIM_SPECS

Source mapping, not timing or visual parity evidence. A mapped interpolation primitive is not a claim that an existing child animates every frame. OpenLess motion durations and WordMotion snap under reduced motion; reduced transparency is independent of renderer fallback.

| ID | Owner or primitive | Trigger and boundary |
| --- | --- | --- |
| BG-01 | `ComposeMochiShell` | Keep canvas and atmosphere outside the keyed safe area on every transition. |
| BG-02 | `shellAppearance` | Theme changes reproject the canvas; isFlat suppresses the light atmosphere. |
| NAV-01 | `titleCollapseProgress` | Scroll interpolation policy for large titles, not a second scrolling owner. |
| NAV-02 | `OpenLessEdgeBackController` | ChildPage claims a horizontal edge drag, cancels on pointer loss and commits once through Back. |
| DOCK-01 | `GlobalDock` | Selection changes use the dock spring or reduced snap. |
| FAB-01 | `FabPortal` | ToggleFab opens a viewport flyout outside the fixed hit box. OpenFabRoute uses the host, not a parallel stack. |
| HERO-01 | `OverviewShortcuts` | Cycle three fixed-slot shortcuts in place; selected action opens the corresponding settings section. |
| HOME-01 | `HomeHistoryCard` | OpenHistory invokes the host statistic entry. Settings links use the same sections from overview and settings. |
| HIST-01 | `HistorySecondaryScreen` | Secondary search keeps the dock out; searchMorphProgress maps focus and query transitions. |
| HIST-02 | `HistoryMenu` | ToggleMenu owns the in-place menu; morphProgress is the interpolation policy. |
| HIST-03 | `HistorySecondaryRecord` | HistoryRecordOpened enters HistoryScreen detail; containerTransformProgress maps expansion. |
| HIST-04 | `HistorySelectionBar` | EnterSelection and ExitSelection retain the list; flipTransform maps row reflow. |
| HIST-05 | `HistoryPeelActions` | LiftRecord precedes PerformPeel. Native history delete/share remain unavailable; no speculative removal. |
| HIST-06 | `HistoryFrame` | Dates while menu is open closes the menu before editing. Validate inclusive ISO days, scope SelectAll to matching loaded rows. |
| VOC-01 | `AddSheet` | Add opens the word panel. Submission belongs to VocabularyPort, not the sheet. |
| VOC-02 | `VocabularyOverlays` | Menu opens a single panel; WordMotion controls entrance and exit. |
| VOC-03 | `VocabularyFilters` | SetFilter projects visible rows; flipTransform maps reordering without narrowing duplicate admission. |
| VOC-04 | `VocabularySecondary` | Sweep and selection use WordMotion; Cancel dismisses confirmation before selection. |
| STY-01 | `StyleCard` | SelectStyle remains with the library reducer. containerTransformProgress maps the selected card, not native activation. |
| STY-02 | `StyleRoute` | ToggleEdit and RequestRemoveStyle retain the existing read-only denial; no optimistic disappearing row. |
| MKT-01 | `StyleMarketScreen` | Refresh and retry issue generation-bound Load. OpenDetail and Install require admitted items, never local packs. |
| TRN-01 | `TranslationLanguageRow` | CommitSwipe must open the row before deletion. Denial releases the pending identity without removing a row. |
| TRN-02 | `TranslationOutputMenu` | Local locale preview only. Default choice and reset reproject menu and empty guidance. |
| SET-01 | `SettingsLinks` | Typed section or history entry replaces primary content, Back returns to the originating root. |
| SET-02 | `OpenLessSearchField` | Existing primary and secondary search owners retain their query boundaries; searchMorphProgress maps expansion. |
| SET-03 | `CaptureMethodPortal` | Engine/model intents settle inline; platform permission is a separate user action. |
| SET-04 | `DictusKeyboardPreview` | SnapControl projects height, volume and vibration; reset restores preview defaults only. |
| SET-05 | `OpenLessMochiAdapter` | SettingsRoute theme draft reprojects in place. Accent and language have no editable native route here. |
| DEV-01 | `DeveloperSettingsSection` | Pipeline is preview-only. No provider deletion, toggle or undo is acknowledged without persistence. |
| DEV-02 | `SettingsPortalSurface` | Provider configuration and picker are mutually exclusive. Rejection stays inline, picker Back returns to the editor. |
| TOAST-01 | `VocabularyOverlays` | Toast lifetime follows event identity, not motion policy. SettingsSession strips save announcements for unsuccessful operations. |
| ACT-01 | `VocabularyPanel` | DeleteSelected and Clear require Confirm. WordMotion sequences peel and reflow only after full acknowledgement. |

## IRON_LAWS

| Law | Owner or primitive | Boundary |
| --- | --- | --- |
| 01 | `ComposeMochiShell` | Fixed shared canvas, safe-area content only. |
| 02 | `ChildPage` | One drag pose; no route animation stacked on the drag. |
| 03 | `OpenLessEdgeBackController` | Single pointer, cancellation and one commit path. |
| 04 | `WordMotion` | Selection, staggered peel and reflow remain reducer-driven. |
| 05 | `SettingsSecondaryOverlay` | One foreground portal; no stacked provider dialogs. |
| 06 | `FabPortal` | Viewport menu with masked primary semantics; HistoryMenu and VocabularyOverlays own their local menus. |
| 07 | `HistorySelectionBar` | In-place selection and scoped updates; VocabularySecondary keeps sweep ownership. |
| 08 | `DictusKeyboardPreview` | Existing keyboard geometry; flat dark comes from OpenLessMochiAdapter. |
| 09 | `Feedback` | Nonblocking truthful status, no success toast for rejected writes. |
| 10 | `NativeUiGateway` | Typed commands stay in the adapter. No credential storage, JNI calls or service implementation in screens. |
