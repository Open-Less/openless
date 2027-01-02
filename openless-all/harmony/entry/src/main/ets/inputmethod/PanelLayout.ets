import { HEADER_HEIGHT, KEYBOARD_CHROME, DEFAULT_HEIGHT, ROW_GAP, KEY_GAP, DIGIT_EXTENSION, PILL_RAISE_VP, RAISED_ASSISTANT_HEIGHT, RAISED_COMPUTER_HEIGHT } from './KeyboardMetrics';
import { openImePreferences } from '../common/ImeSharing';
import { inputMethodEngine, InputMethodExtensionContext } from '@kit.IMEKit';
import { display, window } from '@kit.ArkUI';
import { deviceInfo } from '@kit.BasicServicesKit';
import { preferences } from '@kit.ArkData';
import { imeStorage } from './InputSession';

// Native fixed IME windows extend under the system gesture indicator. This
// clearance is independent of the user's optional extra bottom offset.
export const BOTTOM_SAFE_INSET_VP: number = 24;
export const FLOAT_HANDLE_VP: number = 32;
// Keep the drag handle below the system overlay in screen coordinates.
const FLOAT_TOP_GUARD_VP: number = 32;

// HM-R4: the docked keyboard's share of the display. Android caps its docked
// panel at a fixed dp rather than a portrait fraction, so a rotated phone
// stops filling 70% of the short side; landscape uses the tighter 0.6.
export const PORTRAIT_KEYBOARD_FRACTION: number = 0.7;
export const LANDSCAPE_KEYBOARD_FRACTION: number = 0.6;

/** HM-R4: display cap (vp) for the docked keyboard + safe inset + pill band,
 *  before any raised card. Never past the physical display minus the drag
 *  guard, so the window can always be dragged/seen. */
export function fixedKeyboardCapVp(screenWpx: number, screenHpx: number, density: number): number {
  const landscapeFraction = screenHpx / density >= 600 ? 0.51 : LANDSCAPE_KEYBOARD_FRACTION;
  const fraction = screenWpx > screenHpx ? landscapeFraction : PORTRAIT_KEYBOARD_FRACTION;
  return Math.min(Math.max(0, screenHpx / density - FLOAT_TOP_GUARD_VP), Math.floor(screenHpx * fraction) / density);
}

/** 键盘底部距屏幕底边的最大距离 (vp，HM-R3)：固定形态靠窗口底部留白带
 * 抬高键盘、悬浮形态整窗底边距；超过即钳制，与上边可见钳制共同保证
 * 键盘始终完整留在画面内。 */
export const MAX_BOTTOM_OFFSET_VP: number = 720;

// HM-S5: distinguishes a bottom_offset this version deliberately persisted
// from the huge auto-migrated value HM-R3 wrote on every save (derived from
// the historical default y=0.7). Legacy files lack the marker.
const BOTTOM_OFFSET_MARKER_KEY: string = 'bottom_offset_v2';
// Sentinel for `preferences.get(key, default)` so a missing key is detectable
// (a stored boolean `false` must not look like "never written").
const ABSENT_VALUE: string = '__openless_absent__';

// Orientation changes available space, never the user's selected form.
export function resolveTypingLayout(requested: string, _widthVp: number, _heightVp: number): string {
  return requested;
}

// Tablets adapt horizontally; the typing rows keep the same physical vp size.
export function defaultPanelHeight(_deviceType: string, _widthVp: number, _heightVp: number): number {
  return DEFAULT_HEIGHT;
}

// These are IME panel modes, not application overlay windows.
class PanelLayout {
  private panel?: inputMethodEngine.Panel;
  private fixedRect?: inputMethodEngine.EnhancedPanelRect;
  private inputDensity: number = 1;
  private editorHost: boolean = false;
  private photoOverlay: boolean = false;
  setPhotoOverlay(open: boolean): Promise<void> {
    if (this.photoOverlay === open) return Promise.resolve();
    this.photoOverlay = open;
    return this.refresh();
  }
  private landscapeSlack: number = 0;
  private portraitSlack: number = 0;
  private inputLandscape: boolean = false;
  private pillBounds: number[] = [];

  private inputRegions(size: window.Rect, active: boolean, slack: number): window.Rect[] {
    if (this.photoOverlay) return [{ left: 0, top: 0, width: size.width, height: size.height }];
    // The fixed surface starts below the 8vp gutter and the preedit band.
    const top = Math.min(size.height - 1, slack + Math.round((8 + PILL_RAISE_VP) * this.inputDensity));
    const regions: window.Rect[] = [{ left: 0, top: top, width: size.width, height: size.height - top }];
    if (active && this.pillBounds.length === 4) {
      const left = Math.max(0, this.pillBounds[0]);
      const y = Math.max(0, this.pillBounds[1]);
      const right = Math.min(size.width, this.pillBounds[2]);
      const bottom = Math.min(top, this.pillBounds[3]);
      if (right > left && bottom > y) regions.push({ left: left, top: y, width: right - left, height: bottom - y });
    }
    return regions;
  }

  private applyInputRegions(rect: inputMethodEngine.EnhancedPanelRect): void {
    if (rect.landscapeRect) rect.landscapeInputRegion = this.inputRegions(rect.landscapeRect, this.inputLandscape, this.landscapeSlack);
    if (rect.portraitRect) rect.portraitInputRegion = this.inputRegions(rect.portraitRect, !this.inputLandscape, this.portraitSlack);
  }

  setPillArea(x: number, y: number, width: number, height: number): void {
    const rect = this.fixedRect;
    const panel = this.panel;
    if (!rect || !panel) return;
    const d = this.inputDensity;
    const bounds: number[] = [];
    if (width > 0 && height > 0 && Number.isFinite(x + y + width + height)) {
      bounds.push(Math.floor(x * d), Math.floor(y * d), Math.ceil((x + width) * d), Math.ceil((y + height) * d));
    }
    this.submitPillBounds(bounds, ++this.pillRequest, true);
  }

  private pillRequest: number = 0;
  private submitPillBounds(bounds: number[], request: number, retry: boolean): void {
    const rect = this.fixedRect;
    const panel = this.panel;
    if (!rect || !panel || request !== this.pillRequest) return;
    if (bounds.join(':') === this.pillBounds.join(':')) return;
    const previous = this.pillBounds;
    const next: inputMethodEngine.EnhancedPanelRect = {
      landscapeRect: rect.landscapeRect, portraitRect: rect.portraitRect,
      landscapeAvoidY: rect.landscapeAvoidY, portraitAvoidY: rect.portraitAvoidY
    };
    this.pillBounds = bounds;
    this.applyInputRegions(next);
    try {
      panel.adjustPanelRect(inputMethodEngine.PanelFlag.FLG_FIXED, next);
      this.fixedRect = next;
    } catch (_) {
      this.pillBounds = previous;
      // Never replay a stale clear over a new composition, rotation or panel.
      if (retry) Promise.resolve().then(() => {
        if (panel === this.panel && rect === this.fixedRect) this.submitPillBounds(bounds, request, false);
      });
    }
  }
  private settings?: preferences.Preferences;
  private settingsContext?: InputMethodExtensionContext;
  private settingsLoaded: boolean = false;
  // True while a persisted field has been changed in memory but not yet
  // flushed; an attach (reloadAppLayout on every keyboardShow) must not
  // overwrite those unsaved values with stale preferences.
  private dirty: boolean = false;
  private mode: string = 'standard';
  private scale: number = 1;
  private panelHeight: number = DEFAULT_HEIGHT;
  private heightCustomized: boolean = false;
  private x: number = 0.5;
  private y: number = 0.7;
  private width: number = 0;
  private height: number = 0;
  private queue: Promise<void> = Promise.resolve();
  private dragX: number = 0;
  private dragY: number = 0;
  private nextX: number = 0;
  private nextY: number = 0;
  private moving: boolean = false;
  // Frozen window size (vp) for the current drag gesture.
  private dragSize: number[] = [];
  // Custom floating bounds (vp); 0 = unset, legacy scale-derived size applies.
  private floatWidth: number = 0;
  private floatHeight: number = 0;
  // 键盘底部距屏幕底边的距离 (vp，HM-R3)：下边手柄的调整对象（固定形态
  // 靠窗口底部留白带抬高、悬浮形态整窗抬升）；与旧 y 分数互斥，attach 时
  // 优先读 bottom_offset，缺失才由旧 y 一次性换算迁移。
  private fixedBottom: number = 0;
  private sideInset: number = 0;
  private floatingBottom: number = BOTTOM_SAFE_INSET_VP;
  private movingWindow(): boolean { return this.mode === 'floating' || this.mode === 'voice'; }
  private get bottomOffset(): number { return this.movingWindow() ? this.floatingBottom : this.fixedBottom; }
  private set bottomOffset(value: number) {
    if (this.movingWindow()) this.floatingBottom = value;
    else this.fixedBottom = value;
  }
  private boundsMoving: boolean = false;
  private commitBounds: boolean = false;
  private nextFloatWidth: number = 0;
  private nextFloatHeight: number = 0;
  private nextFloatX: number = 0.5;
  private nextFloatY: number = 0.7;
  private geometry: string = '';
  private flag: inputMethodEngine.PanelFlag = inputMethodEngine.PanelFlag.FLG_FIXED;
  // Raised extension card above the candidate strip (translation / polish /
  // computer input). Android RaisedKeyboardHost parity: the card protrudes
  // UP and the keyboard below keeps its exact height — the window grows by
  // this amount instead of the keys shrinking. 0 = no card.
  private extensionHeight: number = 0;
  // HM-R5 (task-17): upward drag reserve owned by the size editor. Kept
  // separate from the raised card so reserving travel never overwrites a
  // live 翻译/润色/输入到电脑 card (and releasing it never closes one).
  private dragReserveVp: number = 0;
  private dragGeneration: number = 0;
  // Single-hand edge side (spec G1 #1.6): settings key `actorLeftHand` in
  // ime_cloud_candidates, loaded at attach and mirrored to 0-content insets
  // so the panel can pad the keyboard to the chosen edge. Default right.
  private leftHand: boolean = false;
  private onehandLeftInset: number = 0;
  private onehandRightInset: number = 0;

  /** Open the layout preferences, falling back to the plain store (same file
   * name) if the shared opener rejects cache eviction — never leave
   * `settings` undefined so every later save() silently drops (HM-S5 #1). */
  private async openSettings(context: InputMethodExtensionContext): Promise<preferences.Preferences> {
    try {
      return await openImePreferences(context, 'ime_panel_layout');
    } catch (_) {
      return preferences.getPreferences(context, { name: 'ime_panel_layout' });
    }
  }

  async attach(panel: inputMethodEngine.Panel, context: InputMethodExtensionContext): Promise<void> {
    // keyboardShow reattaches the same native panel. Its flag survives hiding.
    if (this.panel !== panel) this.flag = inputMethodEngine.PanelFlag.FLG_FIXED;
    this.panel = panel;
    this.fixedRect = undefined; this.pillBounds = [];
    this.geometry = '';
    this.editorHost = false;
    this.settings = undefined;
    this.settingsContext = context;
    // Every keyboardShow calls reloadAppLayout() -> attach(). Snapshot any
    // in-memory adjustment that has not been flushed yet so the preference
    // re-read below cannot clobber it (HM-S5 #1).
    const hasPending = this.dirty;
    const pendingMode = this.mode;
    const pendingScale = this.scale;
    const pendingHeight = this.panelHeight;
    const pendingCustomized = this.heightCustomized;
    const pendingX = this.x;
    const pendingY = this.y;
    const pendingFixed = this.fixedBottom;
    const pendingFloating = this.floatingBottom;
    const pendingFloatW = this.floatWidth;
    const pendingFloatH = this.floatHeight;
    let fallbackHeight = this.resolveDefaultHeight(Number.NaN, Number.NaN);
    try {
      const screen = display.getDefaultDisplaySync();
      fallbackHeight = this.resolveDefaultHeight(screen.width / screen.densityPixels, screen.height / screen.densityPixels);
      // Read into locals: preference IO can finish after a newer panel attaches.
      // An old attach must not publish its settings or apply to that new owner.
      const settings = await this.openSettings(context);
      const saved = await settings.get('mode', 'standard');
      const scale = this.clamp(Number(await settings.get('scale', 1)), 0.8, 1.2);
      const savedHeight = Number(await settings.get('height', fallbackHeight));
      // HM-S5 #1: migrate legacy 300/360 defaults ONLY when no
      // `height_customized` key exists at all (legacy installs). Once the key
      // is present — true OR false, e.g. the settings page writing 300 with
      // height_customized=false — the saved height is an explicit user choice
      // and must survive reopen instead of snapping back to the default.
      const rawCustomized = await settings.get('height_customized', ABSENT_VALUE);
      const hasCustomizedKey = rawCustomized !== ABSENT_VALUE;
      const heightCustomized = rawCustomized === true;
      const migratedHeight = !hasCustomizedKey && (savedHeight === 300 || savedHeight === 360)
        ? fallbackHeight : savedHeight;
      const panelHeight = this.clamp(migratedHeight, 180, 720);
      const x = this.clamp(Number(await settings.get('x', 0.5)), 0, 1);
      const y = this.clamp(Number(await settings.get('y', 0.7)), 0, 1);
      const savedBottom = Number(await settings.get('bottom_offset', -1));
      const savedFixed = Number(await settings.get('fixed_bottom_offset', -1));
      const savedSide = this.clamp(Number(await settings.get('side_inset', 0)), 0, 120);
      const savedFloating = Number(await settings.get('floating_bottom_offset', -1));
      // HM-S5 #3: a marker written by save() proves bottom_offset was an
      // explicit value stored by this schema.
      const bottomMarker = await settings.get(BOTTOM_OFFSET_MARKER_KEY, ABSENT_VALUE);
      const bottomTrusted = bottomMarker !== ABSENT_VALUE;
      const floatWidth = this.clamp(Number(await settings.get('float_width', 0)), 0, 720);
      const floatHeight = this.clamp(Number(await settings.get('float_height', 0)), 0, 720);
      let leftHand = false;
      try {
        const main = await openImePreferences(context, 'ime_cloud_candidates');
        leftHand = (await main.get('actorLeftHand', false)) === true;
      } catch (_) { /* one-hand defaults to the right edge */ }
      if (this.panel !== panel) return;
      this.settings = settings;
      this.settingsLoaded = true;
      if (!hasPending) this.sideInset = savedSide;
      imeStorage.setOrCreate('keyboardSideInset', this.sideInset);
      this.mode = saved === 'split' || saved === 'floating' || saved === 'onehand' || saved === 'voice'
        ? saved : 'standard';
      this.scale = scale;
      this.heightCustomized = heightCustomized || migratedHeight !== fallbackHeight;
      this.panelHeight = panelHeight;
      this.x = x;
      this.y = y;
      this.floatWidth = floatWidth >= 240 ? floatWidth : 0;
      this.floatHeight = floatHeight >= 220 ? floatHeight : 0;
      // HM-P1-F/HM-S5 #3 迁移：旧 y 分数只描述悬浮窗顶边位置，固定形态
      // （standard/split/onehand/voice）过去误把它当固定留白带，默认 y=0.7
      // 被旧代码换算并被钳成 240vp 后随任意一次 save() 写盘，所以升级后
      // 即使新迁移逻辑已不再自动换算，旧盘里的巨大 bottom_offset 仍会让
      // “默认状态底部仍有很大一块避让空间”。这里以 marker 为准：缺失 marker
      // 且数值正好命中旧自动换算签名 (= (1-0.7) * (screenH - baseH)) 的
      // 视为脏迁移数据丢弃；非签名的无标记值仍按用户显式值保留（兼容旧版
      // 手动拖过的距底），只有 floating 且未命中时由旧 y 分数重新换算。
      const screenH = screen.height / screen.densityPixels;
      const legacyBaseH = floatHeight >= 220 ? floatHeight : 304 * scale;
      const legacyAutoBottom = this.clamp((1 - 0.7) * Math.max(0, screenH - legacyBaseH), 0, 240);
      const isLegacyAuto = savedBottom >= 0 && !bottomTrusted && Math.abs(savedBottom - legacyAutoBottom) <= 1;
      // Migrate the old shared field only into its original form. A settings
      // page mode change must not turn a floating position into a fixed gap.
      const legacy = savedBottom >= 0 && !isLegacyAuto ? savedBottom : -1;
      const fixed = savedFixed >= 0 ? savedFixed : this.movingWindow() ? 0 : legacy;
      this.fixedBottom = this.clamp(fixed, 0, MAX_BOTTOM_OFFSET_VP);
      const legacyY = Math.abs(y - 0.7) > 0.001 ? (1 - y) * Math.max(0, screenH - legacyBaseH) : BOTTOM_SAFE_INSET_VP;
      const floating = savedFloating >= 0 ? savedFloating : this.movingWindow() && legacy >= 0 ? legacy : legacyY;
      this.floatingBottom = Math.max(0, floating);
      this.leftHand = leftHand;
      if (hasPending) {
        // The pending in-memory values are newer than the persisted ones read
        // above; keep them and let save() below flush them to the new store.
        this.mode = pendingMode;
        this.scale = pendingScale;
        this.panelHeight = pendingHeight;
        this.heightCustomized = pendingCustomized;
        this.x = pendingX;
        this.y = pendingY;
        this.fixedBottom = pendingFixed;
        this.floatingBottom = pendingFloating;
        this.floatWidth = pendingFloatW;
        this.floatHeight = pendingFloatH;
        this.dirty = true;
      } else {
        this.dirty = false;
      }
    } catch (_) {
      if (this.panel !== panel) return;
      if (hasPending) {
        this.mode = pendingMode;
        this.scale = pendingScale;
        this.panelHeight = pendingHeight;
        this.heightCustomized = pendingCustomized;
        this.x = pendingX;
        this.y = pendingY;
        this.fixedBottom = pendingFixed;
        this.floatingBottom = pendingFloating;
        this.floatWidth = pendingFloatW;
        this.floatHeight = pendingFloatH;
        this.dirty = true;
      } else if (!this.settingsLoaded) {
        this.heightCustomized = false;
        this.panelHeight = fallbackHeight;
      }
      console.warn('[OpenLess IME] layout preferences unavailable');
    }
    try { await this.apply(); }
    catch (_) {
      if (this.panel !== panel) return;
      if (!hasPending) this.mode = 'standard';
      await this.apply();
    }
    if (this.dirty && this.panel === panel) await this.save();
  }

  detach(): void { this.panel = undefined; this.photoOverlay = false; this.extensionHeight = 0; this.dragReserveVp = 0; this.dragSize = []; }

  /**
   * Open/close the raised extension card above the keyboard (Android
   * onExtensionHeightChanged parity). The card occupies *additional* window
   * height above the unchanged keyboard area; closing releases it and the
   * plain keyboard returns seamlessly. Idempotent per height value.
   */
  // HM-R5 (task-17): the size overlay reserves upward travel by calling this
  // with the drag GROWTH only (absolute=false). Passing an absolute target
  // there overwrote any live raised card (翻译/润色/输入到电脑), so entering
  // the size editor under a card — or the reserve racing a card open —
  // suddenly shrank/grew the host by the card height mid-drag.
  // cleanup=true (default) is the raised-card path: the extension IS the
  // card. For the drag reserve the call is released by passing 0 absolute
  // after the height bottom offset writes land.
  setExtensionHeight(heightVp: number, absolute: boolean = true): Promise<void> {
    const target = Number.isFinite(heightVp) ? Math.max(0, heightVp) : 0;
    // HM-R5: idempotency is per-channel. The old check compared against the
    // card alone, so a drag reserve that coincided with the card height was
    // silently dropped (reserve never applied) and a reserve release that
    // matched the card was silently kept (window stayed tall).
    if (absolute && Math.abs(target - this.extensionHeight) < 0.5 && this.dragReserveVp === 0) return Promise.resolve();
    if (!absolute && target > 0) this.dragGeneration++;
    if (!absolute && Math.abs(target - this.dragReserveVp) < 0.5) return Promise.resolve();
    // HM-S5 #2: the raised card grows the window UP only. bottomOffset is the
    // distance from the keyboard bottom to the screen bottom and is wholly
    // independent of extensionHeight — never touch it here (apply() adds the
    // extension exclusively to the top band).
    // HM-R5: keep the two meanings apart. The drag RESERVE occupies the same
    // top band; storing it into extensionHeight destroyed the live card.
    // Drag reserves live in dragReserveVp and are added on top of the card
    // only while the size editor owns the host.
    if (absolute) {
      this.extensionHeight = target;
      this.dragReserveVp = 0;
    } else {
      this.dragReserveVp = target;
    }
    // Keep the cached geometry key: apply() already includes extensionHeight
    // in it, so the next apply runs on a real change while an open→close
    // toggle that returns to the cached state becomes a no-op (no extra
    // native resize, no keyboard bounce).
    return this.refresh();
  }

  /** Floating keyboard height WITHOUT the raised extension (vp). */
  private floatingBaseHeightVp(): number {
    return this.floatHeight > 0 ? this.floatHeight : 304 * this.scale;
  }

  // Keep drag and resize on the same native positioning path, including rotation.
  private positionFloating(panel: inputMethodEngine.Panel, screen: display.Display, width: number, height: number): boolean {
    if (typeof panel.adjustPanelRect !== 'function') return false;
    const density = screen.densityPixels;
    const shortSide = Math.min(screen.width, screen.height);
    const longSide = Math.max(screen.width, screen.height);
    const landscapeWidth = Math.min(width, longSide);
    const portraitWidth = Math.min(width, shortSide);
    const landscapeHeight = Math.min(height, shortSide);
    const portraitHeight = Math.min(height, longSide);
    const rect: inputMethodEngine.PanelRect = {
      landscapeRect: { left: Math.round(this.x * (longSide - landscapeWidth)),
        top: this.floatingTopPx(shortSide, density, landscapeHeight), width: landscapeWidth, height: landscapeHeight },
      portraitRect: { left: Math.round(this.x * (shortSide - portraitWidth)),
        top: this.floatingTopPx(longSide, density, portraitHeight), width: portraitWidth, height: portraitHeight }
    };
    try {
      panel.adjustPanelRect(inputMethodEngine.PanelFlag.FLG_FLOATING, rect);
      return true;
    } catch (_) { return false; }
  }

  inputTopVp(): number {
    const rect = this.fixedRect;
    if (!rect || this.inputDensity <= 0) return 0;
    const regions = this.inputLandscape ? rect.landscapeInputRegion : rect.portraitInputRegion;
    return regions && regions.length > 0 ? regions[0].top / this.inputDensity : 0;
  }

  editorSlackVp(): number {
    if (!this.fixedRect) return 0;
    return (this.inputLandscape ? this.landscapeSlack : this.portraitSlack) / this.inputDensity;
  }

  /**
   * HM-Q6 floating top edge, bottom-anchored: the stored y fraction is
   * defined over the BASE keyboard height, and the extension height is
   * subtracted in px, so opening a raised card moves the window top UP
   * by exactly the card height while the keyboard bottom (and every key)
   * keeps its absolute screen Y. Clamped into the physical display — a
   * card opened flush against the top edge cannot grow above it.
   */
  private floatingTopPx(screenHeightPx: number, density: number, totalHeightPx: number): number {
    // HM-R3: 底锚——顶位由距底距离 bottomOffset 直接推出（总高含扩展卡，
    // 卡在底边之上向上生长、键盘底边与按键位置不动），再钳进物理屏幕；
    // 键盘再高也不能把上边线推到画面顶部之外被遮挡（顶边可见钳制）。
    const bottomPx = Math.min(Math.round(Math.max(this.bottomOffset, this.movingWindow() ? 0 : BOTTOM_SAFE_INSET_VP) * density),
      Math.max(0, screenHeightPx - totalHeightPx -
        (this.movingWindow() ? Math.ceil(FLOAT_TOP_GUARD_VP * density) : 0)));
    return Math.max(0, screenHeightPx - totalHeightPx - bottomPx);
  }

  /** Current raised-extension height in vp (0 = closed). Includes the drag
   *  reserve while the size overlay owns the host, so the overlay budget —
   *  and only that — sees the reserved headroom. */
  extensionHeightVp(): number { return this.extensionHeight + this.dragReserveVp; }

  /** Live raised-card height alone (drag reserve excluded). */
  raisedCardHeightVp(): number { return this.extensionHeight; }

  /** HM-R5 (task-17): release the upward drag reserve WITHOUT touching a
   *  live card. The host calls this after the committed height/bottom writes
   *  have landed, so the window never carries reserve + final geometry at
   *  the same time (two-step jump). Idempotent. */
  releaseDragReserve(): Promise<void> {
    if (this.dragReserveVp === 0) return Promise.resolve();
    this.dragReserveVp = 0;
    this.geometry = '';
    return this.refresh();
  }

  /** HM-R5 (task-17): resolves once every queued geometry write has landed.
   *  The host drains this BEFORE releasing the drag reserve, so the release
   *  window height is the committed one — no reserve-only intermediate. */
  queueDrained(): Promise<void> {
    return this.queue.then(() => undefined);
  }

  private defaultDigitExtra(widthVp: number, heightVp: number, inset: number, digits: boolean,
    height: number, customized: boolean): number {
    if (!digits || customized || height !== DEFAULT_HEIGHT) return 0;
    if (Math.min(widthVp, heightVp) < 600) return DIGIT_EXTENSION;
    // Five 43.6vp rows and four 8vp gutters on landscape tablets.
    const target = widthVp > heightVp ? HEADER_HEIGHT + 8 + 5 * 43.6 + 4 * 8
      : Math.min(HEADER_HEIGHT + 8 + 5 * 64 + 4 * 6, Math.round(heightVp * 0.365) - inset + 8);
    return Math.max(DIGIT_EXTENSION, target - DEFAULT_HEIGHT);
  }

  /** Fixed-form window height (px) for an arbitrary display orientation.
   *  Mirrors apply()'s fixed budget exactly (safe inset, tablet default,
   *  bottom band, portrait 0.7 / landscape 0.6 keyboard cap, raised card),
   *  so adjustPanelRect can pre-set the rect the system shows right after a
   *  rotation instead of the stale 0.7-of-short-side guess that snapped once
   *  the display-change refresh landed. */
  private fixedHeightPx(screenWpx: number, screenHpx: number, density: number, digits: boolean, extension: number,
    beforeEdit: boolean = false): number {
    const wide = screenWpx / density >= 600;
    const inset = wide ? 32 : BOTTOM_SAFE_INSET_VP;
    const height = beforeEdit ? this.resizeSnapshot[0] : this.panelHeight;
    const customized = beforeEdit ? this.resizeSnapshot[1] === 1 : this.heightCustomized;
    const bottom = beforeEdit ? this.resizeSnapshot[7] : this.bottomOffset;
    const extra = this.defaultDigitExtra(screenWpx / density, screenHpx / density, inset, digits, height, customized);
    const physicalCap = Math.max(0, screenHpx / density - FLOAT_TOP_GUARD_VP);
    const baseCap = fixedKeyboardCapVp(screenWpx, screenHpx, density);
    const baseRequested = height + extra + inset + PILL_RAISE_VP;
    const body = Math.min(baseCap, baseRequested);
    const band = this.clamp(bottom, 0, Math.max(0, physicalCap - body - this.raisedCardHeightVp()));
    const baseTotal = body + band;
    const card = Math.min(extension, Math.max(0, physicalCap - baseTotal));
    return Math.round(Math.min(baseTotal + card, physicalCap) * density);
  }

  private resolveDefaultHeight(widthVp: number, heightVp: number): number {
    let deviceType = '';
    // Only the non-identifying device class is read; failures use dimensions.
    try { deviceType = deviceInfo.deviceType; } catch (_) {}
    return defaultPanelHeight(deviceType, widthVp, heightVp);
  }

  private clamp(value: number, min: number, max: number): number {
    return Number.isFinite(value) ? Math.max(min, Math.min(max, value)) : min;
  }

  /** Current fixed-panel height in vp; used by the in-keyboard size overlay. */
  panelHeightVp(): number { return this.panelHeight; }

  /** HM-R4: the docked keyboard's display cap for the CURRENT orientation
   *  (vp). The size overlay previews against this same number, so a drag can
   *  never preview a height the native window will clip at the top. */
  fixedTravelVp(): number {
    return Math.max(0, this.screenSizeVp()[1] - FLOAT_TOP_GUARD_VP - this.raisedCardHeightVp());
  }

  fixedCapVp(): number {
    try {
      const screen = display.getDefaultDisplaySync();
      return fixedKeyboardCapVp(screen.width, screen.height, screen.densityPixels);
    } catch (_) {
      return this.panelHeight;
    }
  }

  /** Current form's adjustable bottom offset, not including fixed clearance. */
  panelBottomOffsetVp(): number { return this.bottomOffset; }

  /**
   * Set the bottom offset (0..MAX_BOTTOM_OFFSET_VP vp) directly — the size
   * overlay's bottom-edge handle target. Fixed form leaves a transparent
   * band under the keyboard inside the grown window; floating form lifts
   * the whole window. Clamped again against the screen so the keyboard
   * top edge always stays visible.
   */
  setPanelBottomOffset(offsetVp: number): void {
    if (!Number.isFinite(offsetVp)) return;
    const screen = display.getDefaultDisplaySync();
    const screenH = screen.height / screen.densityPixels;
    const baseH = this.mode === 'floating' ? this.floatingBaseHeightVp() : this.panelHeight;
    const maxOffset = Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screenH - baseH - 12));
    const target = this.clamp(offsetVp, 0, maxOffset);
    if (Math.abs(target - this.bottomOffset) < 0.5) return;
    this.bottomOffset = target;
    this.geometry = '';
    this.dirty = true;
    // HM-S5 #1: persist the bottom-handle result. Without this the value was
    // applied in memory but never written to preferences, so every reopen
    // reset bottomOffset to the default. Queue apply + save like the other
    // mutators, bound to the owner panel captured at key time.
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel) return;
      await this.apply();
      if (this.panel !== panel) return;
      await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '键盘位置调整失败，请重新选择布局');
    });
  }

  /**
   * Set the fixed-panel height directly (180..720vp, limited by the display).
   * Unlike resizePanel(delta), this is idempotent, so the overlay slider can report an
   * absolute value on every tick without accumulating drift. Floating keeps
   * resize(delta)'s scale and voice its small window: both refuse here.
   */
  setPanelHeight(heightVp: number): void {
    if (!Number.isFinite(heightVp)) return;
    const target = this.clamp(heightVp, 180, 720);
    if (Math.abs(target - this.panelHeight) < 0.5) return;
    this.resizePanel(target - this.panelHeight);
  }

  setFixedBounds(heightVp: number, bottomVp: number): void {
    this.queueFixedBounds(bottomVp, heightVp);
  }

  // Position-only gestures must follow queued height changes without marking
  // the default height as customized or replaying a stale height snapshot.
  setFixedPosition(bottomVp: number): void {
    this.queueFixedBounds(bottomVp);
  }

  private queueFixedBounds(bottomVp: number, heightVp?: number): void {
    if (!Number.isFinite(bottomVp)) return;
    const panel = this.panel;
    const generation = this.dragGeneration;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel || this.movingWindow()) return;
      // Commit the requested geometry without adding the same travel twice.
      // A newer gesture can already own even an identical reserve.
      if (generation === this.dragGeneration) this.dragReserveVp = 0;
      if (heightVp !== undefined) {
        this.panelHeight = this.clamp(heightVp, 180, 720);
        this.heightCustomized = true;
      }
      this.fixedBottom = this.clamp(bottomVp, 0, MAX_BOTTOM_OFFSET_VP);
      this.dirty = true;
      await this.apply();
      if (this.panel === panel) await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '键盘尺寸调整失败，请重新选择布局');
    });
  }

  resetPanelHeight(): void {
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel || this.movingWindow()) return;
      this.panelHeight = DEFAULT_HEIGHT;
      this.heightCustomized = false;
      this.dirty = true;
      await this.apply();
      if (this.panel === panel) await this.save();
    }).catch(() => {});
  }

  /** Current floating-panel scale (0.8..1.2); used by the size overlay. */
  floatingScale(): number { return this.scale; }

  /** Restore the floating panel to scale 1.0 and persist it. */
  resetFloatingScale(): void {
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel || this.mode !== 'floating') return;
      this.scale = 1;
      this.floatWidth = 0;
      this.floatHeight = 0;
      this.geometry = '';
      this.dirty = true;
      await this.apply();
      if (this.panel !== panel) return;
      await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '悬浮键盘重置失败');
    });
  }

  /**
   * Restore the floating panel to scale 1.0 even when the current form is
   * not floating (spec G1 #1.4 read-only reset entry in the settings page):
   * clears custom bounds and persists scale=1 without resizing a non-
   * floating window. The next floating attach reads the reset value.
   */
  resetFloatingScaleFromSettings(): void {
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel) return;
      this.scale = 1;
      this.floatWidth = 0;
      this.floatHeight = 0;
      this.floatingBottom = BOTTOM_SAFE_INSET_VP;
      this.x = 0.5;
      this.geometry = '';
      this.dirty = true;
      if (this.mode === 'floating') await this.apply();
      if (this.panel !== panel) return;
      await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '悬浮键盘重置失败');
    });
  }

  /** Screen density (px per vp). NOTE: TouchObject.displayX/displayY are
   * already in vp (SDK docs), so touch handlers must NOT divide by this —
   * kept only for px-space callers (PanelLayout.drag multiplies vp back). */
  densityVp(): number {
    try { return display.getDefaultDisplaySync().densityPixels; } catch (_) { return 1; }
  }

  /** Screen size in vp, for the resize preview's real-to-preview mapping. */
  screenSizeVp(): number[] {
    const screen = display.getDefaultDisplaySync();
    return [screen.width / screen.densityPixels, screen.height / screen.densityPixels];
  }

  /** Current floating width in vp (custom bounds, else legacy scale-derived). */
  floatingWidthVp(): number {
    return this.floatWidth > 0 ? this.floatWidth : Math.round(400 * this.scale);
  }

  /** Current floating height in vp (custom bounds, else legacy scale-derived). */
  floatingHeightVp(): number {
    return this.floatHeight > 0 ? this.floatHeight : Math.round(304 * this.scale);
  }

  /** Floating position [x fraction 0..1, bottomOffset vp] (HM-R3：第二项
   * 由旧 y 分数改为距底距离，供大小覆盖层初值换算）。 */
  floatingOffset(): number[] {
    if (this.mode !== 'floating') return [this.x, this.bottomOffset];
    if (this.height <= 0) return [this.x, this.bottomOffset];
    // Rotation and raised cards can clamp the displayed origin without
    // changing preferences. Start a resize at the visible opposite corner.
    const screen = display.getDefaultDisplaySync();
    const top = this.floatingTopPx(screen.height, screen.densityPixels, this.height);
    return [this.x, Math.max(0, screen.height - this.height - top) / screen.densityPixels];
  }

  setSideInset(value: number): void {
    const inset = this.clamp(value, 0, 120);
    if (this.sideInset === inset) return;
    this.sideInset = inset;
    this.dirty = true;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (panel && this.panel === panel) await this.save();
    });
  }

  // Return [width, height, horizontal fraction, bottom] in display vp. Freeze
  // the opposite corner, including when a min/max constraint is reached.
  floatingResize(edge: string, width: number, height: number, x: number, bottom: number,
    dx: number, dy: number): number[] {
    const screen = this.screenSizeVp();
    const left = x * Math.max(0, screen[0] - width);
    const fromLeft = edge.includes('left');
    const fromRight = edge.includes('right');
    const fromTop = edge.includes('top');
    const fromBottom = edge.includes('bottom');
    const right = left + width;
    const w = this.clamp(width + (fromLeft ? -dx : fromRight ? dx : 0), 240,
      Math.min(720, fromLeft ? right : screen[0] - left));
    const room = screen[0] - w;
    const fraction = room > 0 ? this.clamp((fromLeft ? right - w : left) / room, 0, 1) : 0;
    const anchoredTop = fromBottom;
    const usable = Math.max(0, screen[1] - FLOAT_TOP_GUARD_VP - this.extensionHeightVp());
    const limit = Math.min(720, Math.floor(screen[1] * 0.85), anchoredTop ? height + bottom : usable - bottom);
    const h = this.clamp(height + (fromTop ? -dy : anchoredTop ? dy : 0), 220, limit);
    const b = anchoredTop ? height + bottom - h : bottom;
    return [w, h, fraction, this.clamp(b, 0, Math.max(0, usable - h))];
  }

  // Coalesce native changes; only the terminal event writes preferences.
  setFloatingBounds(widthVp: number, heightVp: number, x: number, bottomOffsetVp: number, commit: boolean = true): void {
    if (!Number.isFinite(widthVp) || !Number.isFinite(heightVp)) return;
    this.nextFloatWidth = this.clamp(widthVp, 240, 720);
    this.nextFloatHeight = this.clamp(heightVp, 220, 720);
    this.nextFloatX = this.clamp(x, 0, 1);
    // HM-R3: 第四参由旧 y 分数改为距底距离 (vp)；与新高联立钳制，保证
    // 上边线不被拖出画面顶部（顶边可见钳制），与覆盖层口径一致。
    const screen = display.getDefaultDisplaySync();
    const screenH = screen.height / screen.densityPixels;
    const maxBottom = Math.max(0, screenH - FLOAT_TOP_GUARD_VP - this.extensionHeightVp() - this.nextFloatHeight);
    this.nextFloatY = this.clamp(bottomOffsetVp, 0, maxBottom);
    this.commitBounds = commit;
    if (this.boundsMoving) return;
    this.boundsMoving = true;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      try {
        while (this.mode === 'floating' && this.panel === panel) {
          // Collect touch updates for one frame before issuing native calls.
          await new Promise<void>((resolve) => { setTimeout(resolve, 16); });
          if (this.panel !== panel || this.mode !== 'floating') break;
          this.floatWidth = this.nextFloatWidth;
          this.floatHeight = this.nextFloatHeight;
          this.x = this.nextFloatX;
          this.bottomOffset = this.nextFloatY;
          await this.apply();
          if (this.panel !== panel) break;
          if (this.commitBounds && this.floatWidth === this.nextFloatWidth && this.floatHeight === this.nextFloatHeight &&
            this.x === this.nextFloatX && this.bottomOffset === this.nextFloatY) {
            this.commitBounds = false;
            this.dirty = true;
            await this.save();
          }
          if (this.panel !== panel || (this.floatWidth === this.nextFloatWidth &&
            this.floatHeight === this.nextFloatHeight && this.x === this.nextFloatX &&
            this.bottomOffset === this.nextFloatY)) break;
        }
      } finally { this.boundsMoving = false; }
    }).catch(() => { this.boundsMoving = false; });
  }

  // A 108-unit orb on the 340×342 canvas retains a 48vp target inside a 152×153vp canvas.
  // Reserve 10vp on every edge for the floating shadows; never scale the keys up into it.
  // Only shrink on constrained displays; reserve both the top guard and drag travel.
  private voiceWindowSize(screen: display.Display): number[] {
    const density = screen.densityPixels;
    const usable = Math.max(1, screen.height - Math.ceil(FLOAT_TOP_GUARD_VP * density));
    const scale = Math.min(density, screen.width * 0.86 / 172, usable * 0.86 / 173);
    return [Math.max(1, Math.round(172 * scale)), Math.max(1, Math.round(173 * scale))];
  }

  private async apply(): Promise<void> {
    const panel = this.panel;
    if (!panel) return;
    const screen = display.getDefaultDisplaySync();
    const density = screen.densityPixels;
    // 悬浮语音：一块能拖动的小窗，只放麦克风与实时文字（参考小艺输入法的悬浮语音键盘）。
    if (this.mode === 'voice') {
      // The voice window must not inherit fixed keyboard touch regions.
      this.fixedRect = undefined; this.pillBounds = [];
      this.geometry = '';
      const size = this.voiceWindowSize(screen);
      const capWidth = size[0];
      const capHeight = size[1];
      if (this.flag !== inputMethodEngine.PanelFlag.FLG_FLOATING) {
        panel.changeFlag(inputMethodEngine.PanelFlag.FLG_FLOATING);
        this.flag = inputMethodEngine.PanelFlag.FLG_FLOATING;
      }
      // Establish floating bounds for both orientations, not just a transient
      // moveTo over the fixed keyboard’s last native panel rectangle.
      if (!this.positionFloating(panel, screen, capWidth, capHeight)) {
        await panel.resize(capWidth, capHeight);
        if (this.panel !== panel) return;
        await panel.moveTo(Math.round(this.x * (screen.width - capWidth)),
          this.floatingTopPx(screen.height, density, capHeight));
      }
      if (this.panel !== panel) return;
      this.width = capWidth;
      this.height = capHeight;
      // The voice window bypasses normal typing geometry. Do not carry a
      // tablet-wide one-hand gutter into the narrow floating surface.
      this.onehandLeftInset = 0;
      this.onehandRightInset = 0;
      imeStorage.setOrCreate('onehandLeftInset', 0);
      imeStorage.setOrCreate('onehandRightInset', 0);
      imeStorage.setOrCreate('keyboardWidth', Math.max(0, capWidth / density - 12));
      imeStorage.setOrCreate('keyboardLayout', 'voice');
      imeStorage.setOrCreate('keyboardBottomSafeInset', 0);
      imeStorage.setOrCreate('keyboardBottomOffset', this.bottomOffset);
      imeStorage.setOrCreate('keyboardPanelDefaultHeight', this.resolveDefaultHeight(screen.width / density, screen.height / density));
      imeStorage.setOrCreate('keyboardPanelHeight', this.panelHeight);
      imeStorage.setOrCreate('keyboardPanelActualHeight', this.height / density);
      imeStorage.setOrCreate('keyboardExtensionHeight', 0);
      return;
    }
    const layout = resolveTypingLayout(this.photoOverlay ? 'standard' : this.mode, screen.width / density, screen.height / density);
    const floating = layout === 'floating';
    const digits = imeStorage.get<boolean>('numberRowEnabled') !== false;
    // Snapshot every geometry input for this apply pass. A watcher can change
    // extensionHeight while panel.resize() is awaited; publishing a height
    // computed for one extension together with the newer extension value
    // made the ArkUI keyboard jump up/down on every 翻译/润色 toggle.
    // HM-R5: snapshot BOTH channels. The window carries card + drag reserve;
    // snapshotting the card alone made every reserve change look like a
    // no-op against the geometry key (early return, window never grew), and
    // made the superseded check fire on every reserve tick.
    const extensionSnapshot = this.extensionHeight + this.dragReserveVp;
    const bottomSnapshot = this.bottomOffset;
    const modeSnapshot = this.mode;
    const leftHandSnapshot = this.leftHand;
    // HM-Q4: leftHand is part of the geometry key — flipping the single-hand
    // edge swaps the published insets, which the cached-geometry early
    // return above would otherwise swallow until an unrelated resize.
    const inEditor = !floating && this.resizeOwner === panel && this.resizeSnapshot.length > 0;
    // A refresh (e.g. rotation) is not a drag. Legacy panels have no separate
    // avoidance region, so only reserve full travel once geometry actually changes.
    const legacyPreview = inEditor && typeof panel.adjustPanelRect !== 'function' &&
      (this.panelHeight !== this.resizeSnapshot[0] || this.fixedBottom !== this.resizeSnapshot[7]);
    if (inEditor && (legacyPreview || this.dragReserveVp > 0)) this.resizeTravelStarted = true;
    const needsTravel = this.editorHost || this.resizeTravelStarted;
    const editing = needsTravel && inEditor;
    // The compositor animates a shrinking dock. Retain its transparent headroom
    // until the next attach, but immediately restore touch and avoidance bounds.
    if (floating || typeof panel.adjustPanelRect !== 'function') this.editorHost = false;
    const expanded = editing || this.editorHost || this.photoOverlay;
    const geometry = screen.width + ':' + screen.height + ':' + density + ':' + modeSnapshot + ':' + this.scale + ':' + this.panelHeight + ':' + this.heightCustomized + ':' + digits + ':' + this.floatWidth + ':' + this.floatHeight + ':' + this.x + ':' + bottomSnapshot + ':' + extensionSnapshot + ':' + this.extensionHeight + ':' + String(leftHandSnapshot) + ':' + String(editing) + ':' + String(this.photoOverlay);
    // A resize can itself emit display/keyboard notifications. Do not resize
    // again unless the screen or requested layout actually changed.
    if (this.geometry === geometry) return;
    this.geometry = '';
    // The safe area belongs to the native window, never to the typing rows.
    const wide = screen.width / density >= 600;
    const inset = floating ? 0 : wide ? 32 : BOTTOM_SAFE_INSET_VP;
    const extra = floating ? 0 : this.defaultDigitExtra(screen.width / density, screen.height / density, inset, digits,
      this.panelHeight, this.heightCustomized);
    // HM-R4 form budgets (vp). The KEYBOARD proper keeps a form-and-
    // orientation cap of its own: 0.85 of the display for floating, 0.7 in
    // portrait and 0.6 in landscape for the fixed forms (Android caps its
    // docked keyboard at 420dp rather than a portrait-shaped fraction, so a
    // rotated phone stops filling 70% of the short side). A raised card
    // (翻译/润色/输入到电脑) then protrudes ABOVE that keyboard cap — the
    // original design intent — limited only by the physical display minus
    // the drag guard. Opening a card therefore never compresses the keys and
    // never gets its top clipped by the system window cap.
    const displayVp = screen.height / density;
    const physicalCapVp = floating ? Math.floor(displayVp * 0.85) : Math.max(0, displayVp - FLOAT_TOP_GUARD_VP);
    const baseCapVp = floating ? physicalCapVp
      : fixedKeyboardCapVp(screen.width, screen.height, density);
    const floatBaseVp = this.floatHeight > 0 ? this.floatHeight : Math.round(304 * this.scale);
    const baseRequestedVp = floating ? floatBaseVp : this.panelHeight + extra + inset + PILL_RAISE_VP;
    const bodyVp = Math.min(baseCapVp, baseRequestedVp);
    const bottomBand = floating ? 0 : this.clamp(bottomSnapshot, 0, Math.max(0, physicalCapVp - bodyVp - this.raisedCardHeightVp()));
    const baseTotalVp = bodyVp + bottomBand;
    const extensionVp = Math.min(extensionSnapshot, Math.max(0, physicalCapVp - baseTotalVp));
    const maxPanelVp = Math.min(physicalCapVp, baseTotalVp + extensionVp);
    const showNumberRow = digits;
    const rows = 4;
    const width = floating ? Math.round(Math.min(screen.width, Math.max(240 * density, (this.floatWidth > 0 ? this.floatWidth : Math.min(screen.width / density * 0.9, 400 * this.scale)) * density))) : screen.width;
    const split = layout === 'split';
    const gap = KEY_GAP;
    const columns = split ? 12 : 10;
    const gaps = split ? 10 : 9;
    // Width adaptation is independent of the user's fixed-panel height.
    const keyboardWidth = modeSnapshot === 'onehand' ? Math.min(416, width / density * 0.72) - 12 : width / density - 12;
    // Single-hand edge (spec G1 #1.6): the narrowed keyboard hugs the
    // chosen edge and the panel pads the opposite side. A zero keyboard
    // width would leave the panel at 12vp, so the pad never goes negative.
    const onehand = modeSnapshot === 'onehand';
    const padVp = onehand ? Math.max(0, width / density - 12 - keyboardWidth) : 0;
    const onehandLeftInset = onehand && !leftHandSnapshot ? padVp : 0;
    const onehandRightInset = onehand && leftHandSnapshot ? padVp : 0;
    const keyWidth = (keyboardWidth - gaps * gap) / columns;
    // Do not cap fixed rows at 52vp or round each row down: the selected total
    // height must be used in full. Width and height are independent for corner drags.
    // Keys are sized from the KEYBOARD budget only (card excluded); the card
    // then adds its own height above them, so opening 润色/输入到电脑 never
    // shrinks a key row.
    const availableKeyHeight = (baseTotalVp - bottomBand - inset - PILL_RAISE_VP - KEYBOARD_CHROME - (floating ? 30 + FLOAT_HANDLE_VP : 0) - (rows - 1) * ROW_GAP) / rows;
    const keyHeight = Math.max(12, availableKeyHeight);
    const fittedHeight = rows * keyHeight + (rows - 1) * ROW_GAP + inset + PILL_RAISE_VP + KEYBOARD_CHROME + (floating ? 30 + FLOAT_HANDLE_VP : 0) + extensionVp + bottomBand;
    const height = Math.round(Math.min(maxPanelVp, fittedHeight) * density);
    // HM-R4: never display more than the current orientation physically
    // allows (a tall custom floating height must not fill a short landscape
    // screen), and never less than the system window floor.
    const heightPx = Math.round(Math.min(height / density, physicalCapVp) * density);
    // Keep the bottom-anchored host stationary throughout the editor transaction.
    // Only publish the visible geometry to the ArkUI key rows.
    let nativeHeight = expanded ? Math.round(physicalCapVp * density) : heightPx;
    const flag = floating ? inputMethodEngine.PanelFlag.FLG_FLOATING : inputMethodEngine.PanelFlag.FLG_FIXED;
    const flagChanged = flag !== this.flag;
    if (flagChanged) { panel.changeFlag(flag); this.flag = flag; }
    this.fixedRect = undefined;
    if (floating || this.inputLandscape !== (screen.width > screen.height) || this.inputDensity !== density) this.pillBounds = [];
    // Both orientations are mandatory; a rotation recomputes the actual fitted height.
    // Match the fixed input surface: neither the gutter nor the preedit overlay occupies editor space.
    const avoid = Math.round((8 + PILL_RAISE_VP) * density);
    let adjusted = false;
    // A separate resize and move exposes one frame at the old origin when
    // dragging a top or left corner. Submit both coordinates in one request.
    if (floating) adjusted = this.positionFloating(panel, screen, width, height);
    if (!floating && height > avoid && typeof panel.adjustPanelRect === 'function') {
      const shortSide = Math.min(screen.width, screen.height);
      const longSide = Math.max(screen.width, screen.height);
      // Pre-set BOTH orientations with the height this budget actually
      // produces there. The old code clamped the other orientation to a
      // 0.7-of-short-side guess (+pill), so a rotation first landed on that
      // guess and then snapped to the fitted height once the display-change
      // refresh ran — the visible rotation jump.
      // Avoid the visible card as well as the keys, but never the editor drag
      // reserve. Only confirmation may move the committed keyboard edge.
      const visibleLandscape = this.fixedHeightPx(longSide, shortSide, density, digits, extensionSnapshot);
      const visiblePortrait = this.fixedHeightPx(shortSide, longSide, density, digits, extensionSnapshot);
      const dockLandscape = this.fixedHeightPx(longSide, shortSide, density, digits, this.extensionHeight, inEditor);
      const dockPortrait = this.fixedHeightPx(shortSide, longSide, density, digits, this.extensionHeight, inEditor);
      // Keep both orientation hosts stable, including smaller editor previews.
      const reserve = Math.max(RAISED_ASSISTANT_HEIGHT, RAISED_COMPUTER_HEIGHT);
      const landscapeHeight = expanded ? Math.round(shortSide - FLOAT_TOP_GUARD_VP * density) :
        Math.max(visibleLandscape, this.fixedHeightPx(longSide, shortSide, density, digits, reserve, inEditor));
      const portraitHeight = expanded ? Math.round(longSide - FLOAT_TOP_GUARD_VP * density) :
        Math.max(visiblePortrait, this.fixedHeightPx(shortSide, longSide, density, digits, reserve, inEditor));
      this.landscapeSlack = editing ? 0 : Math.max(0, landscapeHeight - visibleLandscape);
      this.portraitSlack = editing ? 0 : Math.max(0, portraitHeight - visiblePortrait);
      const rect: inputMethodEngine.EnhancedPanelRect = {
        landscapeRect: { left: 0, top: shortSide - Math.min(landscapeHeight, shortSide),
          width: longSide, height: Math.min(landscapeHeight, shortSide) },
        portraitRect: { left: 0, top: longSide - Math.min(portraitHeight, longSide),
          width: shortSide, height: Math.min(portraitHeight, longSide) },
        // The system validates both orientations, even when only one is visible.
        landscapeAvoidY: Math.max(avoid + Math.max(0, landscapeHeight - dockLandscape), Math.min(landscapeHeight, shortSide) - Math.floor(shortSide * 0.7)),
        portraitAvoidY: Math.max(avoid + Math.max(0, portraitHeight - dockPortrait), Math.min(portraitHeight, longSide) - Math.floor(longSide * 0.7))
      };
      this.inputDensity = density;
      this.inputLandscape = screen.width > screen.height;
      this.applyInputRegions(rect);
      try {
        panel.adjustPanelRect(flag, rect);
        this.fixedRect = rect;
        nativeHeight = this.inputLandscape ? landscapeHeight : portraitHeight;
        this.editorHost = expanded;
        adjusted = true;
      } catch (_) {
        this.editorHost = false;
        if (!editing) nativeHeight = heightPx;
      }
    }
    if (!adjusted && (flagChanged || this.width !== width || this.height !== nativeHeight)) await panel.resize(width, nativeHeight);
    if (this.panel !== panel) return;
    // A newer extension/bottom/mode arriving mid-flight means the NEXT queued
    // pass owns the final geometry. Skip the move for this stale snapshot (it
    // would flash the old position) but never skip the publish below: the
    // native window has already been resized to THIS snapshot.
    const superseded = (this.extensionHeight + this.dragReserveVp) !== extensionSnapshot || this.bottomOffset !== bottomSnapshot ||
      this.mode !== modeSnapshot;
    if (floating && !adjusted && !superseded) await panel.moveTo(Math.round(this.x * (screen.width - width)),
      this.floatingTopPx(screen.height, density, heightPx));
    if (this.panel !== panel) return;
    // HM-R4: the native window has ALREADY been resized with THIS snapshot's
    // geometry. Bailing out here on a newer extension/bottom/mode left the
    // host rendering the previous published height against the new native
    // window for one or more frames — the visible mid-frame jump when 润色 /
    // 输入到电脑 toggled (final Q row differed by 1px, but frames did not).
    // Publish this snapshot now; the queued apply still lands the final set,
    // and the geometry key remains this snapshot's, so no pass is skipped.
    this.width = width;
    this.height = nativeHeight;
    this.geometry = geometry;
    this.onehandLeftInset = onehandLeftInset;
    this.onehandRightInset = onehandRightInset;
    imeStorage.setOrCreate('onehandLeftInset', onehandLeftInset);
    imeStorage.setOrCreate('onehandRightInset', onehandRightInset);
    imeStorage.setOrCreate('keyboardLayout', layout);
    imeStorage.setOrCreate('keyboardBottomSafeInset', inset);
    imeStorage.setOrCreate('keyboardBottomOffset', floating ? bottomSnapshot : bottomBand);
    imeStorage.setOrCreate('keyHeight', keyHeight);
    imeStorage.setOrCreate('keyWidth', keyWidth);
    imeStorage.setOrCreate('keyboardWidth', keyboardWidth);
    imeStorage.setOrCreate('showNumberRow', showNumberRow);
    imeStorage.setOrCreate('keyboardPanelDefaultHeight', this.resolveDefaultHeight(screen.width / density, screen.height / density));
    imeStorage.setOrCreate('keyboardPanelHeight', this.panelHeight);
    imeStorage.setOrCreate('keyboardPanelActualHeight', heightPx / density);
    // Publish the BUDGETED card height, not the requested one: on a short
    // screen the window may carry less than a full card, and the host lays
    // the card slot (and the key body) out from this value, so a bigger
    // number here would reserve space the window does not have.
    imeStorage.setOrCreate('keyboardExtensionHeight', extensionVp);
    if (!floating) console.info('[OpenLess IME] layout=' + layout + ' requested=' + this.mode + ' width=' + width + ' height=' + height);
  }

  refresh(): Promise<void> {
    const panel = this.panel;
    this.queue = this.queue.then(() => {
      // The owner can change while this request waits in the queue; an old
      // request must not resize a newer panel.
      if (this.panel !== panel) return;
      return this.apply();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '键盘尺寸调整失败，请重新选择布局');
    });
    return this.queue;
  }

  select(mode: string): void {
    if (!['standard', 'split', 'floating', 'onehand', 'voice'].includes(mode)) return;
    // Capture the request owner now: the queued task may run only after an old
    // resize and a detach/attach, and then this.panel already belongs to a new
    // extension — a late select must not land on that new panel.
    const panel = this.panel;
    console.info('[OpenLess IME] layout requested=' + mode + ' panel=' + !!panel);
    this.queue = this.queue.then(async (): Promise<void> => {
      if (this.panel !== panel) return;
      const previous = this.mode;
      const previousBottomOffset = this.bottomOffset;
      this.mode = mode;
      this.dirty = true;
      try { await this.apply(); }
      catch (error) {
        console.error('[OpenLess IME] layout failed: ' + JSON.stringify(error));
        // A failure raised by an old panel after detach/attach belongs to that
        // old target: do not roll the new panel back or overwrite its status.
        if (this.panel !== panel) return;
        this.mode = previous;
        this.bottomOffset = previousBottomOffset;
        await this.apply(); throw new Error('layout failed');
      }
      // apply() can early-return after its owner checks; a stale select must not
      // save its mode into the new extension's settings.
      if (this.panel !== panel) return;
      await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '布局切换失败，请重试');
    });
  }

  /**
   * Single-hand edge insets in vp [left, right]; 0 outside one-hand form.
   * The panel pads by these so the narrowed keyboard sits at the edge that
   * `actorLeftHand` selects (false = right edge, the historical default).
   */
  onehandInsetsVp(): number[] { return [this.onehandLeftInset, this.onehandRightInset]; }

  /** Current single-hand edge (true = left). */
  leftHandNow(): boolean { return this.leftHand; }

  /**
   * HM-Q4: flip the single-hand edge live and persist it. The caller
   * (InputSession.setActorLeftHand) has already flushed `actorLeftHand`
   * to ime_cloud_candidates — the store attach() reads — this only
   * re-applies so the insets swap in the same editor session. Queued
   * like select() so it cannot race a resize in flight.
   */
  setLeftHand(leftHand: boolean): void {
    const panel = this.panel;
    const next: boolean = leftHand === true;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (this.panel !== panel || this.leftHand === next) return;
      this.leftHand = next;
      this.geometry = '';
      await this.apply();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '单手左右手切换失败，请重试');
    });
  }

  // The native display cap is applied separately from the saved height.
  // Floating keeps resize(delta)'s independent scale and voice its small window.
  resizePanel(delta: number): void {
    if (!Number.isFinite(delta)) return;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel || this.mode === 'floating' || this.mode === 'voice') return;
      const previous = this.panelHeight;
      const previousCustomized = this.heightCustomized;
      this.panelHeight = this.clamp(this.panelHeight + delta, 180, 720);
      this.heightCustomized = true;
      this.dirty = true;
      try { await this.apply(); }
      catch (_) {
        if (this.panel !== panel) return;
        this.panelHeight = previous;
        this.heightCustomized = previousCustomized;
        await this.apply();
        throw new Error('panel height failed');
      }
      if (this.panel !== panel) return;
      await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '键盘高度调整失败');
    });
  }

  resize(delta: number): void {
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel || this.mode !== 'floating') return;
      this.scale = this.clamp(this.scale + delta, 0.8, 1.2);
      this.floatWidth = 0;
      this.floatHeight = 0;
      this.geometry = '';
      this.dirty = true;
      await this.apply();
      if (this.panel !== panel) return;
      await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '悬浮键盘调整失败');
    });
  }

  // HM-R4: actual window size in vp at drag start. Published geometry
  // (this.width/height) is 0 on the first show and stale after folds, so
  // a drag computed against it jumps on the first move. Prefer the
  // published floating size, fall back to custom/scale bounds.
  private dragSizeVp(): number[] {
    const screen = display.getDefaultDisplaySync();
    const density = screen.densityPixels;
    const displayHvp = screen.height / density;
    if (this.mode === 'voice') {
      const size = this.voiceWindowSize(screen);
      return [size[0] / density, size[1] / density];
    }
    // What the host is rendering right now is the truth; the panel's own
    // px cache is only valid after a completed apply.
    const storedW = Number(imeStorage.get<number>('keyboardWidth') || 0);
    const storedH = Number(imeStorage.get<number>('keyboardPanelActualHeight') || 0);
    const publishedW = this.width > 0 ? this.width / density : storedW > 0 ? storedW + 12 : 0;
    const publishedH = this.height > 0 ? this.height / density : storedH;
    const w = publishedW > 0 ? publishedW : this.floatingWidthVp();
    const h = publishedH > 0 ? publishedH : this.floatingHeightVp();
    return [Math.min(w, screen.width / density), Math.min(h, Math.floor(displayHvp * 0.85) + this.extensionHeightVp())];
  }

  beginMove(): void {
    const screen = display.getDefaultDisplaySync();
    // Freeze the size for the whole gesture: the published cache fills in
    // during the drag, and re-reading it mid-drag made the window jump.
    this.dragSize = this.dragSizeVp();
    const size = this.dragSize;
    this.dragX = this.x;
    this.dragY = (screen.height - Math.round(size[1] * screen.densityPixels) -
      this.floatingTopPx(screen.height, screen.densityPixels, Math.round(size[1] * screen.densityPixels))) / screen.densityPixels;
  }

  drag(dx: number, dy: number): void {
    if (!this.movingWindow() || !this.panel || !Number.isFinite(dx) || !Number.isFinite(dy)) return;
    const mode = this.mode;
    const screen = display.getDefaultDisplaySync();
    const dragSize = this.dragSize.length > 0 ? this.dragSize : this.dragSizeVp();
    this.nextX = this.clamp(this.dragX + dx * screen.densityPixels / Math.max(1, screen.width - Math.round(dragSize[0] * screen.densityPixels)), 0, 1);
    // HM-P1-F 悬浮移位：dx/dy 是相对按下点的累计 vp 位移，基准必须是
    // beginMove 拍下的 dragY 快照（而不是每帧被队列写回的实时 bottomOffset）。
    // 旧实现拿实时 bottomOffset 再减累计 dy，第二次 Move 会把位移再加一遍，
    // 手只动一点键盘就指数式飞远。距底 px = dragY(vp)*density - dy(vp)*density，
    // density 只在此处乘一次（vp -> px），队列里再除回 vp。
    const roomPx = Math.max(0, screen.height - Math.round(dragSize[1] * screen.densityPixels) - Math.ceil(FLOAT_TOP_GUARD_VP * screen.densityPixels));
    const bottomPx = Math.round(this.dragY * screen.densityPixels);
    this.nextY = Math.round(this.clamp(bottomPx - dy * screen.densityPixels,
      0, roomPx));
    if (this.moving) return;
    this.moving = true;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      try {
        while (this.mode === mode && this.panel === panel) {
          const targetX = this.nextX;
          const targetY = this.nextY;
          this.x = targetX; this.bottomOffset = targetY / screen.densityPixels;
          this.y = this.clamp(1 - this.bottomOffset / Math.max(1, screen.height / screen.densityPixels - this.floatingBaseHeightVp()), 0, 1);
          this.dirty = true;
          const width = Math.round(dragSize[0] * screen.densityPixels);
          const height = Math.round(dragSize[1] * screen.densityPixels);
          if (!this.positionFloating(panel, screen, width, height)) {
            await panel.moveTo(Math.round(this.x * (screen.width - width)),
              this.floatingTopPx(screen.height, screen.densityPixels, height));
            if (this.panel !== panel || this.mode !== mode) return;
          }
          imeStorage.setOrCreate('keyboardBottomOffset', this.bottomOffset);
          // Compare queued targets, not a rounded px→vp→px round trip.
          if (this.panel !== panel || (targetX === this.nextX && targetY === this.nextY)) break;
        }
      } finally { this.moving = false; }
    }).catch(() => { this.moving = false; });
  }

  endMove(): void {
    const panel = this.panel;
    this.queue = this.queue.then(() => {
      if (panel && this.panel === panel) return this.save();
      return undefined;
    }).catch(() => {});
  }

  private resizeSnapshot: number[] = [];
  private resizeTravelStarted: boolean = false;
  private resizeDirty: boolean = false;
  private resizeOwner?: inputMethodEngine.Panel;

  private resizeValues(): number[] {
    return [this.panelHeight, this.heightCustomized ? 1 : 0, this.scale,
      this.floatWidth, this.floatHeight, this.x, this.y, this.fixedBottom, this.floatingBottom, this.sideInset];
  }

  beginResizeEditor(): void {
    if (this.resizeSnapshot.length > 0) return;
    this.resizeOwner = this.panel;
    this.resizeDirty = this.dirty;
    this.resizeSnapshot = this.resizeValues();
    // Taking a snapshot alone must never expand a native dock, even on legacy panels.
  }

  finishResizeEditor(confirm: boolean): void {
    const snapshot = this.resizeSnapshot;
    if (snapshot.length === 0) return;
    const owner = this.resizeOwner;
    const dirty = this.resizeDirty;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (this.resizeSnapshot !== snapshot) return;
      const changed = this.resizeTravelStarted || this.resizeValues().some((value: number, index: number): boolean =>
        value !== snapshot[index]);
      if (!confirm) {
        this.panelHeight = snapshot[0]; this.heightCustomized = snapshot[1] === 1;
        this.scale = snapshot[2]; this.floatWidth = snapshot[3]; this.floatHeight = snapshot[4];
        this.x = snapshot[5]; this.y = snapshot[6]; this.fixedBottom = snapshot[7];
        this.floatingBottom = snapshot[8]; this.sideInset = snapshot[9];
        this.dirty = dirty;
        imeStorage.setOrCreate('keyboardSideInset', this.sideInset);
      }
      this.resizeSnapshot = [];
      this.resizeTravelStarted = false;
      this.resizeOwner = undefined;
      if (!owner || this.panel !== owner) return;
      // The visible size may match the last preview, but its avoidance is no longer frozen.
      // Keep the cache for an untouched editor: even an identical rect can animate the dock.
      if (changed) this.geometry = '';
      await this.apply();
      if (confirm && this.panel === owner) await this.save();
    }).catch(() => {
      imeStorage.setOrCreate('status', '键盘编辑提交或恢复失败，请重新打开键盘');
    });
  }

  private async save(): Promise<void> {
    // Native geometry may change during preview. Preferences change on confirm.
    if (this.resizeSnapshot.length > 0) return;
    try {
      const panel = this.panel;
      if (!panel) return;
      let settings = this.settings;
      const context = this.settingsContext;
      if (!settings && context) {
        // attach() could not open preferences; do not drop the user's change —
        // lazily open the same store so the next launch reads it back.
        try {
          const opened = await this.openSettings(context);
          if (this.panel !== panel) return;
          this.settings = opened;
          settings = opened;
        } catch (_) { settings = undefined; }
      }
      if (!settings) return;
      const mode = this.mode;
      const scale = this.scale;
      const panelHeight = this.panelHeight;
      const heightCustomized = this.heightCustomized;
      const x = this.x;
      const y = this.y;
      const floatWidth = this.floatWidth;
      const floatHeight = this.floatHeight;
      const bottomOffset = this.bottomOffset;
      const fixedBottom = this.fixedBottom;
      const floatingBottom = this.floatingBottom;
      await settings.put('mode', mode);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('scale', scale);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('height', panelHeight);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('height_customized', heightCustomized);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('x', x);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('y', y);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('bottom_offset', bottomOffset);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('side_inset', this.sideInset);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('fixed_bottom_offset', fixedBottom);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('floating_bottom_offset', floatingBottom);
      if (this.panel !== panel || this.settings !== settings) return;
      // Mark bottom_offset as an explicit value of this schema so attach()
      // never mistakes it for HM-R3's legacy auto-migrated band.
      await settings.put(BOTTOM_OFFSET_MARKER_KEY, true);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('float_width', floatWidth);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('float_height', floatHeight);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.flush();
      if (this.panel === panel && this.settings === settings) this.dirty = false;
    } catch (_) { console.warn('[OpenLess IME] layout preferences not saved'); }
  }
}

export const panelLayout: PanelLayout = new PanelLayout();

/**
 * Raised-card geometry for the three protruding tools (Android parity).
 * Translation and polish share the assistant card height; computer input
 * is a slightly shorter status card. Any other panel name closes the card.
 */
export function raisedExtensionHeight(panel: string): number {
  if (panel === '翻译' || panel === '润色') return RAISED_ASSISTANT_HEIGHT;
  if (panel === '输入到电脑') return RAISED_COMPUTER_HEIGHT;
  return 0;
}
