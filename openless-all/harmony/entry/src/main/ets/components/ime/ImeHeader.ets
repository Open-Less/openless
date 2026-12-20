/**
 * ImeHeader — shared compact keyboard header (HarmonyOS IME, T13).
 *
 * Mirrors Android `ImeKeyboardHeader.kt` / `ImeToolbarSlots.kt` /
 * `ImeKeyboardModePopup.kt` (`ImeToolDropdownMenu`) with dp → vp 1:1.
 *
 * Composition:
 * - 36vp-tall toolbar; the 90-design-unit buttons scale with header width via
 *   `imeToolbarScale(width) = min(width / 1080, 36 / 90)` so they stay 30–36vp
 *   and never grow past the compact header height.
 * - Left OpenLess brand button: tap toggles the three-section tool panel
 *   (`onTools`), long press opens the five-item bubble menu (translation /
 *   polish / camera / voice / voice settings) inline, never as a system popup.
 * - Right side: four fixed tool slots (empty slots still reserve space, like
 *   Android `ImeToolbarSlots`), then the collapse-keyboard button.
 * - Clipboard capsule (single chip or 2:3 result/equation chips) hides the
 *   flexible tool slots while shown; grapheme-safe truncation uses T09.
 * - Header-only swipe: horizontal LEFT/RIGHT steps the input mode
 *   (`onModeStep(1)` / `onModeStep(-1)`), swipe DOWN calls `onHide()`.
 *   Threshold is max(width / 3, touchSlop); DOWN uses 100vp.
 * - Deliberately no backend health indicator dot (no yellow dot, no pulse
 *   animation), per the Harmony rewrite contract.
 *
 * The header owns presentation only. Tool routing, panel expansion, mode
 * stepping and hiding are delegated to callbacks so input/engine state stays
 * with the panel owner.
 */

import { common } from '@kit.AbilityKit';
import { GestureAxis, GestureDirection, GestureSession } from './ImeGestureModel';
import { previewToWidth } from './ImeTextUtils';
import {
  IME_TOOLBAR_DEFAULT_HIDDEN,
  IME_TOOLBAR_DEFAULT_ORDER,
  IME_TOOLBAR_MAX_VISIBLE,
  imeToolbarLabel,
  openImeToolbarPreferences,
  readImeToolbarVisible,
  resolveImeToolbarVisible
} from './ImeToolbarModel';
import { ImePalette, imePaletteIsDark, resolveImePalette } from './ImeThemeTokens';

/* ------------------------------------------------------------------ */
/* Geometry constants (Android dp → Harmony vp 1:1)                    */
/* ------------------------------------------------------------------ */

const HEADER_HEIGHT_VP: number = 36;
const HEADER_DESIGN_WIDTH_VP: number = 1080;
const HEADER_ITEM_DESIGN_VP: number = 90;
const HEADER_ITEM_MAX_VP: number = 36;
const HEADER_SLOT_GAP_DESIGN_VP: number = 40;
const HEADER_PADDING_DESIGN_VP: number = 68;
const HEADER_HIDE_MARGIN_DESIGN_VP: number = 22;
const HEADER_SLOTS_MARGIN_DESIGN_VP: number = 22;
const HEADER_TOUCH_SLOP_VP: number = 8;
const HEADER_DISMISS_DOWN_VP: number = 100;
const BRAND_CHEVRON_RATIO: number = 0.52;
const BRAND_LOGO_RADIUS_RATIO: number = 0.22;
const SLOT_ICON_RATIO: number = 0.58;

/* ------------------------------------------------------------------ */
/* Bubble menu constants (Android ImeToolDropdownMenu)                 */
/* ------------------------------------------------------------------ */

const DROPDOWN_WIDTH_VP: number = 224;
const DROPDOWN_OFFSET_Y_VP: number = 2;
const DROPDOWN_RADIUS_VP: number = 18;
const DROPDOWN_PADDING_V_VP: number = 6;
const DROPDOWN_ROW_HEIGHT_VP: number = 46;
const DROPDOWN_ICON_VP: number = 20;
const DROPDOWN_ICON_RATIO: number = 0.82;
const DROPDOWN_ICON_DRAW_VP: number = DROPDOWN_ICON_VP * DROPDOWN_ICON_RATIO;
const DROPDOWN_ICON_LABEL_GAP_VP: number = 12;
const DROPDOWN_DIVIDER_HEIGHT_VP: number = 1;
const DROPDOWN_DIVIDER_LEFT_VP: number = 46;
const DROPDOWN_DIVIDER_RIGHT_VP: number = 16;
const DROPDOWN_LABEL_FONT_VP: number = 15;
const DROPDOWN_ROW_PADDING_H_VP: number = 16;
const DROPDOWN_LIGHT_STROKE: number = 0x14000000;
const DROPDOWN_LIGHT_SURFACE: number = 0xFFFFFFFF;
const DROPDOWN_SHADOW_COLOR: number = 0x33000000;
const TOOL_MENU_HEIGHT_VP: number =
  DROPDOWN_PADDING_V_VP * 2 +
  DROPDOWN_ROW_HEIGHT_VP * 5 +
  DROPDOWN_DIVIDER_HEIGHT_VP * 4;

/* ------------------------------------------------------------------ */
/* Clipboard capsule constants                                         */
/* ------------------------------------------------------------------ */

const CAPSULE_HEIGHT_VP: number = 32;
const CAPSULE_RADIUS_VP: number = 16;
const CAPSULE_PADDING_H_VP: number = 8;
const CAPSULE_FONT_VP: number = 14;
const CAPSULE_GAP_VP: number = 4;
const CAPSULE_MARGIN_H_VP: number = 8;

/** Default four visible slots when no persisted toolbar snapshot is bound. */
const DEFAULT_VISIBLE_TOOLS: string[] = resolveImeToolbarVisible(
  IME_TOOLBAR_DEFAULT_ORDER,
  IME_TOOLBAR_DEFAULT_HIDDEN
);
const EMPTY_SLOT_COUNT: number = IME_TOOLBAR_MAX_VISIBLE;

/**
 * Harmony equivalent of Android `View.toolbarScale`:
 * 90 design units shrink proportionally to the panel width and are capped at
 * 36vp (the compact header height).
 */
export function imeToolbarScale(widthVp: number): number {
  const width: number = Number.isFinite(widthVp) && widthVp > 0 ? widthVp : 0;
  const byWidth: number = width / HEADER_DESIGN_WIDTH_VP;
  const byHeight: number = HEADER_ITEM_MAX_VP / HEADER_ITEM_DESIGN_VP;
  return Math.min(byWidth, byHeight);
}

/** Parses an ArkUI Area length (vp) into a finite number; unknown values → 0. */
function parseVpLength(value: Length): number {
  if (typeof value === 'number') {
    return Number.isFinite(value) ? value : 0;
  }
  if (typeof value === 'string') {
    const parsed: number = Number.parseFloat(value);
    return Number.isFinite(parsed) ? parsed : 0;
  }
  return 0;
}

@Component
export struct ImeHeader {
  /** Semantic palette; changing it only recolours, never rebuilds the panel. */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** English labels (default Chinese, matching the Android reference copy). */
  @Prop english: boolean = false;
  /** Tool panel (T31) expanded state; swaps the brand glyph to a chevron. */
  @Prop @Watch('onExpandedChanged') expanded: boolean = false;
  /** Allow the clipboard capsule to remain visible while the tool panel is open. */
  @Prop allowExpandedChip: boolean = false;
  /** Symbol page owns the top strip and hides the left brand control. */
  @Prop topLeftHidden: boolean = false;
  /** Candidate strip active: brand/hide collapse and tool slots turn invisible. */
  @Prop candidatesActive: boolean = false;
  /** Clipboard capsule primary text; blank hides the whole capsule. */
  @Prop clipboardText: string = '';
  /** Optional clipboard equation; when present the capsule splits 2:3. */
  @Prop clipboardEquation: string = '';
  /** Persisted visible tool ids (max 4). Empty loads defaults / preferences. */
  @Prop visibleTools: string[] = [];

  /** Tap on the OpenLess icon: open/close the three-section tool panel. */
  onTools: () => void = () => {};
  /** Optional central toolbar router; takes precedence over specific routes. */
  onToolbarAction?: (id: string) => void;
  onTranslation: () => void = () => {};
  onPolish: () => void = () => {};
  onCamera: () => void = () => {};
  onVoice: () => void = () => {};
  onKeyboardSettings: () => void = () => {};
  onModeStep: (direction: number) => void = (direction: number) => {};
  onHide: () => void = () => {};
  onClipboardPaste: () => void = () => {};

  @State private menuOpen: boolean = false;
  @State private headerWidth: number = 360;
  @State private loadedTools: string[] = [];

  private readonly gestureSession: GestureSession = new GestureSession(HEADER_TOUCH_SLOP_VP);
  private swipeGuard: boolean = false;
  private longPressTriggered: boolean = false;
  private alive: boolean = true;
  private toolbarEpoch: number = 0;

  aboutToAppear(): void {
    this.alive = true;
    this.refreshToolbar().catch((): void => {});
  }

  aboutToDisappear(): void {
    this.alive = false;
    this.toolbarEpoch++;
    this.cancelInteractions();
  }

  /**
   * Reads `openless_ime_ui` toolbar preferences. Skipped when the owner binds
   * `visibleTools`; failures keep the built-in defaults instead of faking 0.
   */
  async refreshToolbar(): Promise<void> {
    if (this.visibleTools.length > 0) {
      return;
    }
    const epoch: number = ++this.toolbarEpoch;
    try {
      const host = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined;
      if (host === undefined) {
        return;
      }
      const prefs = await openImeToolbarPreferences(host);
      const visible: string[] = await readImeToolbarVisible(prefs);
      if (!this.alive || epoch !== this.toolbarEpoch) {
        return;
      }
      if (this.visibleTools.length === 0) {
        this.loadedTools = visible;
      }
    } catch (_) {
      // Keep default slots when persisted toolbar configuration is unavailable.
    }
  }

  /** Mirrors Android `setPanelExpanded`: collapse state updates controls. */
  setPanelExpanded(value: boolean, allowChip: boolean = false): void {
    this.expanded = value;
    this.allowExpandedChip = allowChip;
    if (value) {
      this.menuOpen = false;
    }
  }

  /** Mirrors Android `setCandidatesActive`; layout derives from the prop. */
  setCandidatesActive(value: boolean): void {
    this.candidatesActive = value;
  }

  /** Mirrors Android `setTopLeftHidden`; hides the brand control. */
  setTopLeftHidden(hidden: boolean): void {
    this.topLeftHidden = hidden;
  }

  /** Dismisses the inline five-item bubble menu without touching IME input. */
  dismissMenu(): void {
    this.menuOpen = false;
  }

  /** Full cancel: closes the menu and cancels any in-flight header gesture. */
  cancelInteractions(): void {
    this.menuOpen = false;
    this.gestureSession.cancel();
  }

  private onExpandedChanged(): void {
    if (this.expanded) {
      this.menuOpen = false;
    }
  }

  private localized(zh: string, en: string): string {
    return this.english ? en : zh;
  }

  private isDark(): boolean {
    return imePaletteIsDark(this.palette);
  }

  private popupSurface(): number {
    return this.isDark() ? this.palette.auxiliary : DROPDOWN_LIGHT_SURFACE;
  }

  /* ---------------------------------------------------------------- */
  /* Sizing                                                            */
  /* ---------------------------------------------------------------- */

  private toolbarScale(): number {
    return imeToolbarScale(this.headerWidth);
  }

  private itemSize(): number {
    return HEADER_ITEM_DESIGN_VP * this.toolbarScale();
  }

  private slotGap(): number {
    return HEADER_SLOT_GAP_DESIGN_VP * this.toolbarScale();
  }

  private paddingH(): number {
    return HEADER_PADDING_DESIGN_VP * this.toolbarScale();
  }

  private hideMargin(): number {
    return HEADER_HIDE_MARGIN_DESIGN_VP * this.toolbarScale();
  }

  private slotsMargin(): number {
    return HEADER_SLOTS_MARGIN_DESIGN_VP * this.toolbarScale();
  }

  private slotIconSize(): number {
    return this.itemSize() * SLOT_ICON_RATIO;
  }

  private brandChevronSize(): number {
    return this.itemSize() * BRAND_CHEVRON_RATIO;
  }

  private brandRadius(): number {
    const rounded: number = this.itemSize() * BRAND_LOGO_RADIUS_RATIO;
    return Math.max(4, rounded);
  }

  private hideIconSize(): number {
    return this.itemSize() * BRAND_CHEVRON_RATIO;
  }

  /* ---------------------------------------------------------------- */
  /* Visibility rules (Android ImeKeyboardHeader.updateControls)       */
  /* ---------------------------------------------------------------- */

  private hasCapsule(): boolean {
    return this.clipboardText.trim().length > 0;
  }

  private equationVisible(): boolean {
    return this.hasCapsule() && this.clipboardEquation.trim().length > 0;
  }

  private capsuleVisible(): boolean {
    if (!this.hasCapsule()) {
      return false;
    }
    return !(this.expanded && !(this.allowExpandedChip && this.equationVisible()));
  }

  /** Candidates only take over when no clipboard capsule exists (Android rule). */
  private candidateMode(): boolean {
    return this.candidatesActive && !this.hasCapsule();
  }

  private logoVisible(): boolean {
    if (this.topLeftHidden) {
      return false;
    }
    return !(this.candidateMode() && !this.expanded);
  }

  private shortcutsInvisible(): boolean {
    return this.expanded || this.candidateMode();
  }

  private hideVisible(): boolean {
    return !(this.expanded || this.candidateMode());
  }

  private menuX(): number {
    return Math.max(0, this.headerWidth - DROPDOWN_WIDTH_VP);
  }

  /** Extend the header hit region over the inline menu while it is open. */
  private headerResponseRegion(): Rectangle {
    const height: number = this.menuOpen
      ? HEADER_HEIGHT_VP + DROPDOWN_OFFSET_Y_VP + TOOL_MENU_HEIGHT_VP
      : HEADER_HEIGHT_VP;
    return {
      x: 0,
      y: 0,
      width: '100%',
      height: height
    };
  }

  /* ---------------------------------------------------------------- */
  /* Toolbar slots                                                     */
  /* ---------------------------------------------------------------- */

  private slotIds(): string[] {
    const source: string[] = this.visibleTools.length > 0
      ? this.visibleTools
      : (this.loadedTools.length > 0 ? this.loadedTools : DEFAULT_VISIBLE_TOOLS);
    const ids: string[] = [];
    for (let i: number = 0; i < source.length && ids.length < IME_TOOLBAR_MAX_VISIBLE; i++) {
      const id: string = source[i].trim();
      if (id.length > 0 && ids.indexOf(id) < 0) {
        ids.push(id);
      }
    }
    while (ids.length < EMPTY_SLOT_COUNT) {
      ids.push('');
    }
    return ids;
  }

  private slotLabel(id: string): string {
    return imeToolbarLabel(id, this.english);
  }

  private toolIcon(id: string): Resource {
    switch (id) {
      case 'camera':
        return $r('app.media.ime_camera');
      case 'symbols':
        return $r('app.media.ime_symbols');
      case 'polish':
        return $r('app.media.ime_polish');
      case 'translation':
        return $r('app.media.ime_language');
      case 'computer':
        return $r('app.media.ime_cloud');
      case 'settings':
        return $r('app.media.ime_settings');
      case 'kaomoji':
        return $r('app.media.ime_emoji');
      case 'numbers':
        return $r('app.media.ime_number');
      case 'language':
        return $r('app.media.ime_language');
      case 'clipboard':
        return $r('app.media.ime_clipboard');
      case 'modes':
        return $r('app.media.ime_keyboard');
      case 'resize':
        return $r('app.media.ime_split');
      case 'customize':
        return $r('app.media.ime_tools');
      case 'floating':
        return $r('app.media.ime_floating');
      case 'onehand':
        return $r('app.media.ime_onehand');
      case 'handwriting':
        return $r('app.media.ime_handwrite');
      case 'system':
        return $r('app.media.ime_switch');
      case 'voice':
        return $r('app.media.ime_microphone');
      default:
        return $r('app.media.ime_tools');
    }
  }

  private tapBlocked(): boolean {
    return this.swipeGuard || this.longPressTriggered;
  }

  /** Mirrors PopupWindow outside touch: dismiss the menu without firing the control. */
  private consumeMenuDismiss(): boolean {
    if (!this.menuOpen) {
      return false;
    }
    this.menuOpen = false;
    return true;
  }

  private onBrandTap(): void {
    if (this.longPressTriggered) {
      // Long press already opened the bubble menu; suppress the trailing click.
      this.longPressTriggered = false;
      return;
    }
    if (this.swipeGuard) {
      return;
    }
    if (this.consumeMenuDismiss()) {
      return;
    }
    this.onTools();
  }

  private onBrandLongPress(): void {
    if (this.swipeGuard) {
      return;
    }
    this.longPressTriggered = true;
    this.gestureSession.cancel();
    this.menuOpen = !this.menuOpen;
  }

  private onHideTap(): void {
    if (this.tapBlocked() || this.consumeMenuDismiss()) {
      return;
    }
    this.onHide();
  }

  private onSlotTap(id: string): void {
    if (this.tapBlocked() || this.consumeMenuDismiss()) {
      return;
    }
    this.routeToolbarAction(id);
  }

  private onCapsuleTap(): void {
    if (this.tapBlocked() || this.consumeMenuDismiss()) {
      return;
    }
    this.onClipboardPaste();
  }

  private routeToolbarAction(id: string): void {
    const route: ((id: string) => void) | undefined = this.onToolbarAction;
    if (route !== undefined) {
      route(id);
      return;
    }
    switch (id) {
      case 'translation':
        this.onTranslation();
        break;
      case 'polish':
        this.onPolish();
        break;
      case 'camera':
        this.onCamera();
        break;
      case 'voice':
        this.onVoice();
        break;
      default:
        break;
    }
  }

  private onMenuTap(id: string): void {
    if (this.tapBlocked()) {
      return;
    }
    this.menuOpen = false;
    if (id === 'voice-settings') {
      this.onKeyboardSettings();
      return;
    }
    this.routeToolbarAction(id);
  }

  /* ---------------------------------------------------------------- */
  /* Header-only swipe gesture (T04 GestureSession, horizontal + down) */
  /* ---------------------------------------------------------------- */

  private onHeaderTouch(event: TouchEvent): void {
    if (event.type === TouchType.Down) {
      this.swipeGuard = false;
      this.longPressTriggered = false;
    }
    if (this.menuOpen) {
      if (event.type === TouchType.Cancel) {
        this.cancelInteractions();
      }
      return;
    }
    if (event.type === TouchType.Down) {
      if (event.touches.length !== 1) {
        this.cancelInteractions();
        return;
      }
      const point: TouchObject = event.touches[0];
      this.gestureSession.begin(point.x, point.y, true, false, true);
      return;
    }
    if (event.type === TouchType.Move) {
      if (event.touches.length !== 1) {
        this.cancelInteractions();
        return;
      }
      const point: TouchObject = event.touches[0];
      this.gestureSession.move(point.x, point.y);
      if (this.gestureSession.axis !== GestureAxis.NONE) {
        this.swipeGuard = true;
      }
      return;
    }
    if (event.type === TouchType.Up) {
      const lifted: TouchObject | undefined =
        event.changedTouches.length > 0 ? event.changedTouches[0] : undefined;
      if (lifted === undefined) {
        this.gestureSession.cancel();
        return;
      }
      const direction: GestureDirection | null = this.gestureSession.release(
        lifted.x,
        lifted.y,
        Math.max(this.headerWidth / 3, HEADER_TOUCH_SLOP_VP),
        HEADER_DISMISS_DOWN_VP
      );
      if (direction === GestureDirection.LEFT) {
        this.onModeStep(1);
      } else if (direction === GestureDirection.RIGHT) {
        this.onModeStep(-1);
      } else if (direction === GestureDirection.DOWN) {
        this.onHide();
      }
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.cancelInteractions();
    }
  }

  /* ---------------------------------------------------------------- */
  /* Clipboard preview sizing                                          */
  /* ---------------------------------------------------------------- */

  private capsuleTextMaxWidth(weight: number): number {
    let reserved: number = this.paddingH() * 2 + CAPSULE_MARGIN_H_VP * 2;
    if (this.logoVisible()) {
      reserved += this.itemSize();
    }
    if (this.hideVisible()) {
      reserved += this.itemSize() + this.hideMargin();
    }
    const capsuleWidth: number = Math.max(0, this.headerWidth - reserved);
    const total: number = this.equationVisible()
      ? Math.max(0, capsuleWidth - CAPSULE_GAP_VP)
      : capsuleWidth;
    const chipWidth: number = total * weight / 5;
    return Math.max(0, chipWidth - CAPSULE_PADDING_H_VP * 2);
  }

  private capsulePreview(text: string, weight: number): string {
    const maxWidth: number = this.capsuleTextMaxWidth(weight);
    if (maxWidth <= 0) {
      return '';
    }
    return previewToWidth(text, maxWidth, CAPSULE_FONT_VP);
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  brandButton() {
    Stack({ alignContent: Alignment.Center }) {
      if (this.expanded) {
        Image($r('app.media.ime_chevron_down'))
          .width(this.brandChevronSize())
          .height(this.brandChevronSize())
          .objectFit(ImageFit.Contain)
          .fillColor(this.palette.accent)
      } else {
        Image($r('app.media.openless_icon'))
          .width('100%')
          .height('100%')
          .objectFit(ImageFit.Cover)
      }
    }
    .width(this.itemSize())
    .height(this.itemSize())
    .backgroundColor(this.palette.key)
    .borderRadius(this.brandRadius())
    .clip(true)
    .id('ime-toolbar-more')
    .focusable(true)
    .accessibilityText(this.expanded
      ? this.localized('收起面板', 'Collapse panel')
      : this.localized('键盘工具 / OpenLess 工具', 'Keyboard tools / OpenLess tools'))
    .onClick(() => {
      this.onBrandTap();
    })
    .gesture(
      LongPressGesture({ repeat: false, fingers: 1, duration: 500 })
        .onAction((event: GestureEvent) => {
          this.onBrandLongPress();
        })
    )
  }

  @Builder
  toolSlot(id: string, index: number) {
    Stack({ alignContent: Alignment.Center }) {
      Image(this.toolIcon(id))
        .width(this.slotIconSize())
        .height(this.slotIconSize())
        .objectFit(ImageFit.Contain)
        .fillColor(this.palette.text)
    }
    .width(this.itemSize())
    .height(this.itemSize())
    .backgroundColor(this.palette.key)
    .borderRadius(this.itemSize() / 2)
    .margin({ left: index === 0 ? 0 : this.slotGap() })
    .id('ime-toolbar-' + id)
    .focusable(true)
    .accessibilityText(this.slotLabel(id))
    .onClick(() => {
      this.onSlotTap(id);
    })
  }

  @Builder
  emptySlot(index: number) {
    Stack() {}
    .width(this.itemSize())
    .height(this.itemSize())
    .margin({ left: index === 0 ? 0 : this.slotGap() })
    .visibility(Visibility.Hidden)
    .hitTestBehavior(HitTestMode.None)
    .accessibilityLevel('no')
  }

  @Builder
  shortcutsRow() {
    Row() {
      ForEach(this.slotIds(), (id: string, index: number) => {
        if (id.length > 0) {
          this.toolSlot(id, index)
        } else {
          this.emptySlot(index)
        }
      }, (id: string, index: number) => index.toString() + ':' + id)
    }
    .height('100%')
    .layoutWeight(1)
    .margin({ left: this.slotsMargin() })
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .id('ime-toolbar-fixed-slots')
    .visibility(this.shortcutsInvisible() ? Visibility.Hidden : Visibility.Visible)
    .hitTestBehavior(this.shortcutsInvisible() ? HitTestMode.None : HitTestMode.Default)
  }

  @Builder
  capsuleChip(label: string, id: string, weight: number) {
    Row() {
      Text(label)
        .fontSize(CAPSULE_FONT_VP)
        .fontColor(this.palette.text)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
        .width('100%')
    }
    .height(CAPSULE_HEIGHT_VP)
    .layoutWeight(weight)
    .padding({ left: CAPSULE_PADDING_H_VP, right: CAPSULE_PADDING_H_VP })
    .backgroundColor(this.palette.key)
    .borderRadius(CAPSULE_RADIUS_VP)
    .alignItems(VerticalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .id(id)
    .accessibilityText(label)
    .onClick(() => {
      this.onCapsuleTap();
    })
  }

  @Builder
  clipboardCapsule() {
    Row({ space: CAPSULE_GAP_VP }) {
      if (this.equationVisible()) {
        this.capsuleChip(this.capsulePreview(this.clipboardText, 2), 'ime-math-result', 2)
        this.capsuleChip(this.capsulePreview(this.clipboardEquation, 3), 'ime-math-equation', 3)
      } else {
        this.capsuleChip(this.capsulePreview(this.clipboardText, 5), 'ime-toolbar-clipboard-capsule', 5)
      }
    }
    .height(CAPSULE_HEIGHT_VP)
    .layoutWeight(1)
    .margin({ left: CAPSULE_MARGIN_H_VP, right: CAPSULE_MARGIN_H_VP })
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  hideButton() {
    Stack({ alignContent: Alignment.Center }) {
      Image($r('app.media.ime_chevron_down'))
        .width(this.hideIconSize())
        .height(this.hideIconSize())
        .objectFit(ImageFit.Contain)
        .fillColor(this.palette.text)
    }
    .width(this.itemSize())
    .height(this.itemSize())
    .margin({ left: this.hideMargin() })
    .backgroundColor(this.palette.key)
    .borderRadius(this.itemSize() / 2)
    .id('ime-toolbar-hide')
    .focusable(true)
    .accessibilityText(this.localized('关闭键盘', 'Close keyboard'))
    .onClick(() => {
      this.onHideTap();
    })
  }

  @Builder
  menuRow(id: string, icon: Resource, label: string) {
    Row() {
      Image(icon)
        .width(DROPDOWN_ICON_DRAW_VP)
        .height(DROPDOWN_ICON_DRAW_VP)
        .objectFit(ImageFit.Contain)
        .fillColor(this.palette.text)
        .flexShrink(0)
      Text(label)
        .fontSize(DROPDOWN_LABEL_FONT_VP)
        .fontColor(this.palette.text)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .margin({ left: DROPDOWN_ICON_LABEL_GAP_VP })
        .layoutWeight(1)
    }
    .width('100%')
    .height(DROPDOWN_ROW_HEIGHT_VP)
    .padding({ left: DROPDOWN_ROW_PADDING_H_VP, right: DROPDOWN_ROW_PADDING_H_VP })
    .alignItems(VerticalAlign.Center)
    .id('ime-tool-menu-' + id)
    .focusable(true)
    .accessibilityText(label)
    .onClick(() => {
      this.onMenuTap(id);
    })
  }

  @Builder
  menuDivider() {
    Row()
      .width('100%')
      .height(DROPDOWN_DIVIDER_HEIGHT_VP)
      .backgroundColor(this.palette.separator)
      .margin({ left: DROPDOWN_DIVIDER_LEFT_VP, right: DROPDOWN_DIVIDER_RIGHT_VP })
  }

  @Builder
  toolMenu() {
    Column() {
      this.menuRow('translation', $r('app.media.ime_language'),
        this.localized('快捷翻译', 'Quick translate'))
      this.menuDivider()
      this.menuRow('polish', $r('app.media.ime_polish'),
        this.localized('润色帮写', 'Polish & write'))
      this.menuDivider()
      this.menuRow('camera', $r('app.media.ime_camera'),
        this.localized('拍摄输入', 'Photo input'))
      this.menuDivider()
      this.menuRow('voice', $r('app.media.ime_microphone'),
        this.localized('语音键盘', 'Voice keyboard'))
      this.menuDivider()
      this.menuRow('voice-settings', $r('app.media.ime_settings'),
        this.localized('语音设置', 'Voice settings'))
    }
    .width(DROPDOWN_WIDTH_VP)
    .padding({
      top: DROPDOWN_PADDING_V_VP,
      bottom: DROPDOWN_PADDING_V_VP
    })
    .backgroundColor(this.popupSurface())
    .borderRadius(DROPDOWN_RADIUS_VP)
    .border({
      width: this.isDark() ? 0 : 1,
      color: DROPDOWN_LIGHT_STROKE
    })
    .shadow({
      radius: 8,
      color: DROPDOWN_SHADOW_COLOR,
      offsetX: 0,
      offsetY: 4
    })
    .position({
      x: this.menuX(),
      y: HEADER_HEIGHT_VP + DROPDOWN_OFFSET_Y_VP
    })
    .zIndex(100)
    .id('ime-tool-dropdown')
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      Row() {
        if (this.logoVisible()) {
          this.brandButton()
        }
        if (this.capsuleVisible()) {
          this.clipboardCapsule()
        } else {
          this.shortcutsRow()
        }
        if (this.hideVisible()) {
          this.hideButton()
        }
      }
      .width('100%')
      .height(HEADER_HEIGHT_VP)
      .padding({ left: this.paddingH(), right: this.paddingH() })
      .alignItems(VerticalAlign.Center)

      if (this.menuOpen) {
        this.toolMenu()
      }
    }
    .width('100%')
    .height(HEADER_HEIGHT_VP)
    .clip(false)
    .id('ime-compact-toolbar')
    .responseRegion(this.headerResponseRegion())
    .onAreaChange((oldValue: Area, newValue: Area) => {
      const width: number = parseVpLength(newValue.width);
      if (width > 0 && width !== this.headerWidth) {
        this.headerWidth = width;
      }
    })
    .onTouch((event: TouchEvent) => {
      this.onHeaderTouch(event);
    })
  }
}
