import { ImeThemeV2 } from '../ime_v2/ImeThemeV2';
import { DEFAULT_HEIGHT as LEGACY_HEIGHT, KEY_GAP, PILL_RAISE_VP, RAISED_ASSISTANT_HEIGHT, RAISED_COMPUTER_HEIGHT } from './KeyboardMetrics';
import { openImePreferences } from '../common/ImeSharing';
import { inputMethodEngine, InputMethodExtensionContext } from '@kit.IMEKit';
import { display } from '@kit.ArkUI';
import { deviceInfo } from '@kit.BasicServicesKit';
import { preferences } from '@kit.ArkData';
import { imeStorage } from './InputSession';

// Keep a small physical bottom band so the keyboard never occupies the
// system navigation/back-key hit area.
export const BOTTOM_SAFE_INSET_VP: number = 16;

/** 键盘底部距屏幕底边的最大距离 (vp，HM-R3)：固定形态靠窗口底部留白带
 * 抬高键盘、悬浮形态整窗底边距；超过即钳制，与上边可见钳制共同保证
 * 键盘始终完整留在画面内。 */
export const MAX_BOTTOM_OFFSET_VP: number = 240;

// HM-S5: distinguishes a bottom_offset this version deliberately persisted
// from the huge auto-migrated value HM-R3 wrote on every save (derived from
// the historical default y=0.7). Legacy files lack the marker.
const BOTTOM_OFFSET_MARKER_KEY: string = 'bottom_offset_v2';
// Sentinel for `preferences.get(key, default)` so a missing key is detectable
// (a stored boolean `false` must not look like "never written").
const ABSENT_VALUE: string = '__openless_absent__';

const DEFAULT_HEIGHT: number = 300;

// Android OpenLessImeService.kt / ImeFlexShell default is 300dp. Keep the
// Harmony declaration at that physical keyboard baseline on tablets, while
// user-selected heights continue through the screen-aware caps below.
export function resolveTypingLayout(requested: string, _widthVp: number, _heightVp: number): string {
  return requested;
}

// Android default is 300dp. The fixed panel's declared height is capped for
// both orientations below because ImsaKit validates both rects.
export function defaultPanelHeight(_deviceType: string, _widthVp: number, _heightVp: number): number {
  return DEFAULT_HEIGHT;
}

// These are IME panel modes, not application overlay windows.
class PanelLayout {
  private panel?: inputMethodEngine.Panel;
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
  private queuedPanelHeight: number = Number.NaN;
  private heightFlushQueued: boolean = false;
  private dragX: number = 0;
  private dragY: number = 0;
  private nextX: number = 0;
  private nextY: number = 0;
  private moving: boolean = false;
  // Custom floating bounds (vp); 0 = unset, legacy scale-derived size applies.
  private floatWidth: number = 0;
  private floatHeight: number = 0;
  // 键盘底部距屏幕底边的距离 (vp，HM-R3)：下边手柄的调整对象（固定形态
  // 靠窗口底部留白带抬高、悬浮形态整窗抬升）；与旧 y 分数互斥，attach 时
  // 优先读 bottom_offset，缺失才由旧 y 一次性换算迁移。
  private fixedBottomOffset: number = 0;
  private floatingBottomOffset: number = 0;
  private voiceBottomOffset: number = 0;
  private get bottomOffset(): number {
    return this.mode === 'floating' ? this.floatingBottomOffset :
      (this.mode === 'voice' ? this.voiceBottomOffset : this.fixedBottomOffset);
  }
  private set bottomOffset(value: number) {
    if (this.mode === 'floating') this.floatingBottomOffset = value;
    else if (this.mode === 'voice') this.voiceBottomOffset = value;
    else this.fixedBottomOffset = value;
  }
  private refreshQueued: boolean = false;
  private geometrySaveTimer: number = -1;
  private moveLastSentAt: number = 0;
  private moveCompletion: Promise<void> = Promise.resolve();
  private boundsMoving: boolean = false;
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
  private raisedCardHeight: number = 0;
  private resizeAvoidHeight: number = 0;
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
    this.panel = panel;
    this.geometry = '';
    this.flag = inputMethodEngine.PanelFlag.FLG_FIXED;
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
    const pendingFixed = this.fixedBottomOffset;
    const pendingFloating = this.floatingBottomOffset;
    const pendingVoice = this.voiceBottomOffset;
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
      const migratedHeight = (!heightCustomized && savedHeight === LEGACY_HEIGHT) ||
        (!hasCustomizedKey && (savedHeight === 300 || savedHeight === 360))
        ? fallbackHeight : savedHeight;
      const maxPanelVp = this.maxFixedHeightVp(0);
      const panelHeight = this.clamp(migratedHeight, Math.min(this.minFixedHeightVp(), maxPanelVp), maxPanelVp);
      const x = this.clamp(Number(await settings.get('x', 0.5)), 0, 1);
      const y = this.clamp(Number(await settings.get('y', 0.7)), 0, 1);
      const savedBottom = Number(await settings.get('bottom_offset', -1));
      const fixed = Number(await settings.get('fixed_bottom_offset', -1));
      const floating = Number(await settings.get('floating_bottom_offset', -1));
      const voice = Number(await settings.get('voice_bottom_offset', -1));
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
      const legacyAutoBottom = this.clamp((1 - 0.7) * Math.max(0, screenH - legacyBaseH), 0, MAX_BOTTOM_OFFSET_VP);
      const isLegacyAuto = savedBottom >= 0 && !bottomTrusted && Math.abs(savedBottom - legacyAutoBottom) <= 1;
      // Legacy shared value belongs only to the mode that wrote it.
      this.fixedBottomOffset = 0;
      this.floatingBottomOffset = 0;
      this.voiceBottomOffset = 0;
      if (savedBottom >= 0 && !isLegacyAuto) {
        this.bottomOffset = this.clamp(savedBottom, 0, MAX_BOTTOM_OFFSET_VP);
      } else if (this.mode === 'floating' && Math.abs(y - 0.7) > 0.001) {
        const baseH = this.floatHeight > 0 ? this.floatHeight : 304 * this.scale;
        const roomVp = Math.max(0, screenH - baseH);
        const maxVp = Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, roomVp - 12));
        this.bottomOffset = this.clamp((1 - y) * roomVp, 0, maxVp);
      } else {
        this.bottomOffset = 0;
      }
      if (fixed >= 0) this.fixedBottomOffset = Math.min(fixed, MAX_BOTTOM_OFFSET_VP);
      if (floating >= 0) this.floatingBottomOffset = Math.min(floating, screenH);
      if (voice >= 0) this.voiceBottomOffset = Math.min(voice, screenH);
      this.leftHand = leftHand;
      // Refit after restoring the fixed offset.
      if (this.mode !== 'floating' && this.mode !== 'voice' && !hasPending) {
        const reMax = this.maxFixedHeightVp();
        this.panelHeight = this.clamp(this.panelHeight, Math.min(this.minFixedHeightVp(), reMax), reMax);
      }
      if (hasPending) {
        // The pending in-memory values are newer than the persisted ones read
        // above; keep them and let save() below flush them to the new store.
        this.mode = pendingMode;
        this.scale = pendingScale;
        this.panelHeight = pendingHeight;
        this.heightCustomized = pendingCustomized;
        this.x = pendingX;
        this.y = pendingY;
        this.fixedBottomOffset = pendingFixed;
        this.floatingBottomOffset = pendingFloating;
        this.voiceBottomOffset = pendingVoice;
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
        this.fixedBottomOffset = pendingFixed;
        this.floatingBottomOffset = pendingFloating;
        this.voiceBottomOffset = pendingVoice;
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

  detach(): void { this.panel = undefined; this.raisedCardHeight = 0; this.resizeAvoidHeight = 0; }

  setResizeAvoidHeight(heightVp: number): Promise<void> {
    const target = Number.isFinite(heightVp) ? Math.max(0, heightVp) : 0;
    if (target === this.resizeAvoidHeight) return Promise.resolve();
    this.resizeAvoidHeight = target;
    return this.refresh();
  }

  /**
   * Open/close the raised extension card above the keyboard (Android
   * onExtensionHeightChanged parity). The card occupies *additional* window
   * height above the unchanged keyboard area; closing releases it and the
   * plain keyboard returns seamlessly. Idempotent per height value.
   */
  setExtensionHeight(heightVp: number): Promise<void> {
    const target = Number.isFinite(heightVp) ? Math.max(0, heightVp) : 0;
    if (Math.abs(target - this.raisedCardHeight) < 0.5) return Promise.resolve();
    // HM-S5 #2: the raised card grows the window UP only. bottomOffset is the
    // distance from the keyboard bottom to the screen bottom and is wholly
    // independent of extensionHeight — never touch it here (apply() adds the
    // extension exclusively to the top band).
    this.raisedCardHeight = target;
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
    const bottomPx = Math.min(Math.round(this.bottomOffset * density),
      Math.max(0, screenHeightPx - totalHeightPx));
    return Math.max(0, screenHeightPx - totalHeightPx - bottomPx);
  }

  /** Current raised-extension height in vp (0 = closed). */
  extensionHeightVp(): number { return this.raisedCardHeight; }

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

  /** Android 220..420vp, further constrained by the screen and lift.
   *  覆盖层 maxFixedHeight 同口径：65% 首选安全高扣除顶部拼音带，且上边
   *  线距屏顶至少留 96vp；屏幕极矮时退化为 220 下限。
   *  r8-height：固定形态窗口总高 = panelHeight + PILL_RAISE + bottomOffset
   *  留白带（见 apply() 的 bottomBand），故上限须再扣当前 bottomOffset，
   *  否则距底抬升后调高到上限会把窗口顶边（含工具栏）推出可视区。
   *  仅固定形态（非 floating/voice）扣距底；悬浮/语音不走此上限。 */
  fixedWindowCapVp(screenH: number): number { return Math.floor(screenH * 0.68); }

  maxFixedHeightVp(lift: number = this.fixedBottomOffset, screenH: number = 0): number {
    if (screenH <= 0) {
      try { screenH = this.screenSizeVp()[1]; } catch (_) { return 220; }
    }
    const cap = Math.min(Math.floor(screenH * 0.65), this.fixedWindowCapVp(screenH) - lift);
    return Math.max(220, Math.min(420, screenH - 96 - lift, cap - PILL_RAISE_VP - BOTTOM_SAFE_INSET_VP));
  }

  // heightVp includes the header, row padding and any default digit bonus.
  maxFixedBottomVp(heightVp: number, screenH: number): number {
    return Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screenH - heightVp - 96,
      this.fixedWindowCapVp(screenH) - heightVp - PILL_RAISE_VP - BOTTOM_SAFE_INSET_VP));
  }

  minFixedHeightVp(): number { return 220; }

  /** Current bottom offset in vp (distance from keyboard bottom to the
   * screen bottom edge, scoped to the active mode). */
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
    const maxOffset = this.mode === 'floating' || this.mode === 'voice' ?
      Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screenH - baseH - 12)) : this.maxFixedBottomVp(baseH, screenH);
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
    this.deferGeometrySave();
    void this.refresh().catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '键盘位置调整失败，请重新选择布局');
    });
  }

  /**
   * Set the fixed-panel height directly. Unlike resizePanel(delta) this is
   * idempotent, so the overlay slider can report an absolute value on every
   * tick without accumulating drift. Floating keeps resize(delta)'s scale and
   * voice its small window: both refuse here. The range is screen-limited
   * (maxFixedHeightVp; the 420vp hard cap is removed) with a digits-aware
   * floor (minFixedHeightVp) so an enabled number row never disappears.
   */
  setPanelHeight(heightVp: number): void {
    if (!Number.isFinite(heightVp)) return;
    const maxVp = this.maxFixedHeightVp();
    this.queuedPanelHeight = this.clamp(heightVp, Math.min(this.minFixedHeightVp(), maxVp), maxVp);
    if (this.heightFlushQueued) return;
    this.heightFlushQueued = true;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      try {
        while (panel && this.panel === panel) {
          const target = this.queuedPanelHeight;
          if (!Number.isFinite(target) || this.mode === 'floating' || this.mode === 'voice' ||
            Math.abs(target - this.panelHeight) < 0.5) break;
          const previous = this.panelHeight;
          const previousCustomized = this.heightCustomized;
          this.panelHeight = target;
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
          if (this.panel === panel) this.deferGeometrySave();
          if (this.queuedPanelHeight === target) break;
        }
      } finally {
        this.heightFlushQueued = false;
      }
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '键盘高度调整失败');
    });
  }

  resetPanelHeight(): void { this.setPanelHeight(DEFAULT_HEIGHT); }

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
      this.floatingBottomOffset = 0;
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
  floatingOffset(): number[] { return [this.x, this.floatingBottomOffset]; }

  /**
   * Persist floating bounds from the four-edge editor, coalescing a drag
   * stream into one queued apply/save chain (Android ImeFlexShell parity).
   */
  /** Debounce persistence outside the native geometry queue. */
  private deferGeometrySave(): void {
    if (this.geometrySaveTimer >= 0) clearTimeout(this.geometrySaveTimer);
    const panel = this.panel;
    this.geometrySaveTimer = setTimeout((): void => {
      this.geometrySaveTimer = -1;
      this.queue = this.queue.then(async (): Promise<void> => {
        if (panel && this.panel === panel) await this.save();
      }).catch(() => {});
    }, 180);
  }

  setFloatingBounds(widthVp: number, heightVp: number, x: number, bottomOffsetVp: number): void {
    if (this.mode !== 'floating' || !this.panel || !Number.isFinite(widthVp) ||
      !Number.isFinite(heightVp) || !Number.isFinite(x) || !Number.isFinite(bottomOffsetVp)) return;
    this.nextFloatWidth = this.clamp(widthVp, 240, 720);
    this.nextFloatHeight = this.clamp(heightVp, 220, 720);
    this.nextFloatX = this.clamp(x, 0, 1);
    // HM-R3: 第四参由旧 y 分数改为距底距离 (vp)；与新高联立钳制，保证
    // 上边线不被拖出画面顶部（顶边可见钳制），与覆盖层口径一致。
    const screen = display.getDefaultDisplaySync();
    const screenH = screen.height / screen.densityPixels;
    this.nextFloatWidth = this.clamp(this.nextFloatWidth, Math.min(240, screen.width / screen.densityPixels - 16),
      Math.min(720, screen.width / screen.densityPixels - 16));
    this.nextFloatHeight = this.clamp(this.nextFloatHeight, Math.min(220, screenH - 12), Math.min(720, screenH - 12));
    const maxBottom = Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screenH - this.nextFloatHeight - 12));
    this.nextFloatY = this.clamp(bottomOffsetVp, 0, maxBottom);
    if (this.boundsMoving) return;
    this.boundsMoving = true;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      try {
        while (this.mode === 'floating' && this.panel === panel) {
          this.floatWidth = this.nextFloatWidth;
          this.floatHeight = this.nextFloatHeight;
          this.x = this.nextFloatX;
          this.bottomOffset = this.nextFloatY;
          this.geometry = '';
          this.dirty = true;
          await this.moveCompletion;
          await this.apply();
          if (this.panel !== panel) break;
          this.deferGeometrySave();
          if (this.panel !== panel || (this.floatWidth === this.nextFloatWidth &&
            this.floatHeight === this.nextFloatHeight && this.x === this.nextFloatX &&
            this.bottomOffset === this.nextFloatY)) break;
        }
      } finally { this.boundsMoving = false; }
    }).catch(() => { this.boundsMoving = false; });
  }

  private async apply(): Promise<void> {
    const panel = this.panel;
    if (!panel) return;
    const screen = display.getDefaultDisplaySync();
    const density = screen.densityPixels;
    // 悬浮语音：一块能拖动的小窗，只放麦克风与实时文字（参考小艺输入法的悬浮语音键盘）。
    if (this.mode === 'voice') {
      // Entering voice leaves the cached standard geometry behind; clear it so
      // the next standard apply cannot early-return and stay in the small
      // floating window.
      this.geometry = '';
      const capWidth = Math.round(Math.min(screen.width * 0.86, 360 * density));
      const capHeight = Math.round(Math.min(148 * density, screen.height * 0.24));
      this.width = capWidth;
      this.height = capHeight;
      if (this.flag !== inputMethodEngine.PanelFlag.FLG_FLOATING) {
        panel.changeFlag(inputMethodEngine.PanelFlag.FLG_FLOATING);
        this.flag = inputMethodEngine.PanelFlag.FLG_FLOATING;
      }
      await panel.resize(capWidth, capHeight);
      // The panel can be detached/replaced while resize is in flight: never
      // move or write back through a stale owner.
      if (this.panel !== panel) return;
      // Voice has its own bottom anchor.
      await panel.moveTo(Math.round(this.x * (screen.width - capWidth)),
        Math.max(0, screen.height - capHeight - Math.round(this.bottomOffset * density)));
      if (this.panel !== panel) return;
      imeStorage.setOrCreate('keyboardLayout', 'voice');
      imeStorage.setOrCreate('keyboardBottomSafeInset', 0);
      imeStorage.setOrCreate('keyboardBottomOffset', this.bottomOffset);
      imeStorage.setOrCreate('keyboardPanelDefaultHeight', this.resolveDefaultHeight(screen.width / density, screen.height / density));
      imeStorage.setOrCreate('keyboardPanelHeight', this.panelHeight);
      imeStorage.setOrCreate('keyboardPanelActualHeight', this.height / density);
      imeStorage.setOrCreate('keyboardExtensionHeight', 0);
      return;
    }
    const layout = resolveTypingLayout(this.mode, screen.width / density, screen.height / density);
    const floating = layout === 'floating';
    const digits = imeStorage.get<boolean>('numberRowEnabled') !== false;
    // Snapshot every geometry input for this apply pass. A watcher can change
    // extensionHeight while panel.resize() is awaited; publishing a height
    // computed for one extension together with the newer extension value
    // made the ArkUI keyboard jump up/down on every 翻译/润色 toggle.
    const extensionSnapshot = this.raisedCardHeight;
    const resizeSnapshot = this.resizeAvoidHeight;
    const bottomSnapshot = this.bottomOffset;
    const modeSnapshot = this.mode;
    const leftHandSnapshot = this.leftHand;
    const screenHeightVp = screen.height / density;
    const baseHeightVp = floating ? Math.min(this.floatingBaseHeightVp(), screenHeightVp - 12) :
      Math.min(this.panelHeight + BOTTOM_SAFE_INSET_VP + PILL_RAISE_VP, this.fixedWindowCapVp(screenHeightVp));
    const stableBottomVp = floating ? bottomSnapshot : Math.min(Math.max(0, bottomSnapshot),
      this.maxFixedBottomVp(this.panelHeight, screenHeightVp));
    const windowCapVp = floating ? screenHeightVp - Math.max(12, stableBottomVp) : this.fixedWindowCapVp(screenHeightVp);
    // Keep the same card slot while closed. The keyboard and its bottom band
    // then have identical geometry before, during and after a translation toggle.
    const extensionSlotVp = Math.max(0, Math.min(Math.max(RAISED_ASSISTANT_HEIGHT, RAISED_COMPUTER_HEIGHT),
      windowCapVp - baseHeightVp - (floating ? 0 : stableBottomVp) - resizeSnapshot));
    // HM-Q4: leftHand is part of the geometry key — flipping the single-hand
    // edge swaps the published insets, which the cached-geometry early
    // return above would otherwise swallow until an unrelated resize.
    const geometry = screen.width + ':' + screen.height + ':' + density + ':' + modeSnapshot + ':' + this.scale + ':' + this.panelHeight + ':' + digits + ':' + this.floatWidth + ':' + this.floatHeight + ':' + this.x + ':' + bottomSnapshot + ':' + extensionSlotVp + ':' + resizeSnapshot + ':' + String(leftHandSnapshot);
    // A resize can itself emit display/keyboard notifications. Do not resize
    // again unless the screen or requested layout actually changed.
    if (this.geometry === geometry) return;
    this.geometry = '';
    // The safe area belongs to the native window, never to the typing rows.
    const inset = floating ? 0 : BOTTOM_SAFE_INSET_VP;
    const pill = floating ? 0 : PILL_RAISE_VP;
    const requestedHeight = baseHeightVp + extensionSlotVp;
    const minimumPanelVp = ImeThemeV2.headerHeight + inset + pill + 4 * 12 + extensionSlotVp;
    // The 65%-of-screen cap applies to the keyboard proper; a raised card
    // may protrude past it (Android RaisedKeyboardHost grows the window by
    // the extension height on top of the keyboard) but never past the
    // physical display. Key rows are sized from the keyboard part only, so
    // opening a card can never compress them.
    // HM-R3: 固定形态窗口在键盘之下还要装 bottomOffset 的留白带，总高
    // 上限同步放宽（且永不越物理屏、永不低于最小可用高），使下边手柄
    // 抬升距底时键盘真实高度不被 65% 上限压缩。
    const fixedCapVp = floating ? screen.height / density : this.fixedWindowCapVp(screen.height / density);
    // Toolfix: FLG_FIXED 70% 硬上限内，距底留白带须给升起卡片+键盘最小行让位。
    // 旧口径 bottomBand 全额计入后 fitted 可超窗（矮屏+大 bottomOffset+高面板
    // 时 fitted 535 > 窗 420），发布高被钳、渲染 body() 反推塌到 0，表现为
    // 翻译/润色/输入到电脑三卡点开后键区消失。仅本次几何让位：bottomEff 不
    // 回写 bottomOffset 存盘值，抬升量在矮屏时被压缩但键区与卡片完整可见。
    // minimumPanelVp 已含 extensionSnapshot；PILL_RAISE 不在 minimum 内，另扣。
    const bottomBandRaw = floating ? 0 : Math.max(0, bottomSnapshot);
    // [jedit] 距底带让位先于键行压缩：旧口径只按 12vp 地板收口，cap 绑定时
    // 键行被压到 12-18vp，关卡又弹回全高——开/关升起卡片即上下抖（数值推演
    // screen800 bottom240+卡136: 键高 49.25->18.25）。现按请求键高让位：
    // cap 先装完整 requestedHeight(键+卡+拼音带)，余量才给距底带；救不回时
    // maxPanelVp 的 70% 封顶再兜底，键区与卡片仍完整可见（同 HM-N1-GUARD）。
    // minimumPanelVp 地板保留为下限护栏，不再是唯一让位标准。不回写存盘值。
    const baseBottom = floating ? 0 : Math.min(bottomBandRaw, this.maxFixedBottomVp(this.panelHeight, screen.height / density));
    const bottomBand = baseBottom;
    // HM-N1-GUARD: FLG_FIXED 窗口高为 SDK 硬上限 70% 屏高（@ohos.inputMethodEngine.d.ts
    // adjustPanelRect 注释）。65% 首选上限按设计放卡片外凸，但总高超过 70% 时末段钳制会把
    // 顶部卡片区截出窗外——翻译/润色/输入到电脑表现为「完全打不开」。故固定态先把总高
    // 封顶在 70% 内，键行由 availableKeyHeight 自然压缩（12vp 地板兜底），卡片永远完整可见；
    // 浮动态上限为全屏高不受此限。minimumPanelVp 地板同样不得越 70%（极矮屏优先保卡）。
    const maxPanelVp = Math.min(fixedCapVp, screen.height / density, requestedHeight + bottomBand);
    const surfaceVp = maxPanelVp - bottomBand - inset - pill - extensionSlotVp;
    const showNumberRow = digits && surfaceVp >= 220;
    const rows = showNumberRow ? 5 : 4;
    const width = floating ? Math.round(Math.min(screen.width - 16 * density, Math.max(240 * density, (this.floatWidth > 0 ? this.floatWidth : Math.min(screen.width / density * 0.9, 400 * this.scale)) * density))) : screen.width;
    const split = layout === 'split';
    const gap = KEY_GAP;
    const columns = split ? 12 : 10;
    const gaps = split ? 10 : 9;
    // Width adaptation is independent of the user's fixed-panel height.
    // Rotating a wide tablet changes the effective split, not its saved height.
    const keyboardWidth = modeSnapshot === 'onehand' ? Math.min(420, width / density * 0.72) - 12 : width / density - 12;
    // Single-hand edge (spec G1 #1.6): the narrowed keyboard hugs the
    // chosen edge and the panel pads the opposite side. A zero keyboard
    // width would leave the panel at 12vp, so the pad never goes negative.
    const onehand = modeSnapshot === 'onehand';
    const padVp = onehand ? Math.max(0, width / density - 12 - keyboardWidth) : 0;
    const onehandLeftInset = onehand && !leftHandSnapshot ? padVp : 0;
    const onehandRightInset = onehand && leftHandSnapshot ? padVp : 0;
    const keyWidth = (keyboardWidth - gaps * gap) / columns;
    // V2 keys pad inside their equal-weight rows.
    const keyHeight = Math.max(1, (surfaceVp - ImeThemeV2.headerHeight) / rows);
    const baseWindowVp = maxPanelVp;
    const resizeVp = floating ? 0 : Math.min(resizeSnapshot, Math.max(0, fixedCapVp - baseWindowVp));
    let height = Math.round((baseWindowVp + resizeVp) * density);
    const flag = floating ? inputMethodEngine.PanelFlag.FLG_FLOATING : inputMethodEngine.PanelFlag.FLG_FIXED;
    if (flag !== this.flag) { panel.changeFlag(flag); this.flag = flag; }
    // HM-N1 系统底部返回键条带覆盖：FLG_FIXED 面板 resize() 只定尺寸，停靠
    // 位置由系统决定——三键导航下系统把固定面板停在可用区底部（导航栏
    // 之上），键底与物理屏幕底边之间露出返回键条带。SDK 自 API 12 起
    // inputMethodEngine.Panel.adjustPanelRect(FLG_FIXED, PanelRect) 允许以
    // 屏幕像素坐标显式给定面板矩形（固定态硬上限：高 ≤ 屏高 70%、宽 ≤ 屏宽，
    // window.Rect left/top 定位），据此把固定形态矩形底边锚到物理屏幕底边，
    // 窗口铺进系统导航区：根 Stack 全窗铺 ImeTheme.keyboard，导航条带随键
    // 盘底色着色，键区（HM-X6 已去尾部死区）真正贴到屏幕底边。系统导航
    // 栏窗口仍由系统绘制在最上层、返回键照常可用——本修复不拦截、不隐藏
    // 系统导航，只消除键底与屏幕底边之间的空白带。底距抬升（bottomOffset
    // 透明带）仍计入矩形总高，从屏幕底边向上计。失败时回退 resize()，
    // 行为与旧版一致（回到系统默认停靠位）。
    // Only the transparent pill and raised card are exempt from host avoidance.
    // Resize growth is part of the typing surface, not another card.
    // EnhancedPanelRect.portraitAvoidY/landscapeAvoidY — "Distance between
    // the avoid line and the top of the panel ... Other system components
    // in the application avoid the input method panel area below the
    // avoid line"; portraitInputRegion — "Region where the panel receives
    // input events ... relative to the left vertex of the panel window".
    if (!floating) {
      // ImsaKit validates both orientations, even the inactive one.
      const shortSide = Math.min(screen.width, screen.height);
      const longSide = Math.max(screen.width, screen.height);
      const portraitHeight = Math.min(height, Math.floor(longSide * 0.68));
      const landscapeHeight = Math.min(height, Math.floor(shortSide * 0.68));
      height = screen.width > screen.height ? landscapeHeight : portraitHeight;
      // Anchor avoidance to the card-free keyboard even when the cap consumes
      // some bottom space. Round the avoided height once, not each band.
      const avoidVp = Math.min(fixedCapVp, Math.min(requestedHeight - extensionSlotVp,
        Math.floor(screen.height * 0.65 / density)) + baseBottom + resizeVp) - PILL_RAISE_VP;
      // Nonnegative avoidY bounds each avoided height by its capped rect.
      const avoidPx = Math.max(1, Math.round(avoidVp * density));
      const pillPx = Math.floor(PILL_RAISE_VP * density);
      const portraitTop = Math.min(pillPx, portraitHeight - 1);
      const landscapeTop = Math.min(pillPx, landscapeHeight - 1);
      const rect: inputMethodEngine.PanelRect = {
        landscapeRect: { left: 0, top: shortSide - landscapeHeight, width: longSide, height: landscapeHeight },
        portraitRect: { left: 0, top: longSide - portraitHeight, width: shortSide, height: portraitHeight }
      };
      const enhanced: inputMethodEngine.EnhancedPanelRect = {
        landscapeRect: rect.landscapeRect,
        portraitRect: rect.portraitRect,
        landscapeAvoidY: Math.max(0, landscapeHeight - avoidPx),
        portraitAvoidY: Math.max(0, portraitHeight - avoidPx),
        landscapeInputRegion: [{ left: 0, top: landscapeTop, width: longSide, height: landscapeHeight - landscapeTop }],
        portraitInputRegion: [{ left: 0, top: portraitTop, width: shortSide, height: portraitHeight - portraitTop }]
      };
      try {
        panel.adjustPanelRect(inputMethodEngine.PanelFlag.FLG_FIXED, enhanced);
      } catch (_) {
        try {
          panel.adjustPanelRect(inputMethodEngine.PanelFlag.FLG_FIXED, rect);
        } catch (_) {
          await panel.resize(width, height);
        }
      }
    } else if (width !== this.width || height !== this.height) {
      await panel.resize(width, height);
    }
    if (this.panel !== panel) return;
    if (this.raisedCardHeight !== extensionSnapshot || this.resizeAvoidHeight !== resizeSnapshot || this.bottomOffset !== bottomSnapshot) return;
    if (floating) await panel.moveTo(Math.round(this.x * (screen.width - width)),
      this.floatingTopPx(screen.height, density, height));
    if (this.panel !== panel) return;
    // Another extension/geometry change arrived while the native resize was
    // in flight: this pass is superseded. Skip publishing so the queued apply
    // lands the final (height, extension, bottomOffset) set atomically; the
    // keyboard stays anchored at the bottom instead of jumping mid-toggle.
    if (this.raisedCardHeight !== extensionSnapshot || this.resizeAvoidHeight !== resizeSnapshot || this.bottomOffset !== bottomSnapshot || this.mode !== modeSnapshot) return;
    this.width = width;
    this.height = height;
    this.geometry = geometry;
    this.onehandLeftInset = onehandLeftInset;
    this.onehandRightInset = onehandRightInset;
    imeStorage.setOrCreate('onehandLeftInset', onehandLeftInset);
    imeStorage.setOrCreate('onehandRightInset', onehandRightInset);
    // Publish the effective UI layout, but save() retains the requested mode.
    // Rotating back to portrait therefore restores the full keyboard.
    imeStorage.setOrCreate('keyboardLayout', layout);
    imeStorage.setOrCreate('keyboardBottomSafeInset', floating ? 0 : BOTTOM_SAFE_INSET_VP);
    // Toolfix: 发布本次几何实际用的距底带（70% 让位后可能 < 存盘 bottomOffset），
    // 渲染 body()/bottomBand() 须与 fitted 同口径，否则矮屏下留白带被双计塌键区。
    imeStorage.setOrCreate('keyboardBottomOffset', bottomBand);
    imeStorage.setOrCreate('keyHeight', keyHeight);
    imeStorage.setOrCreate('keyWidth', keyWidth);
    imeStorage.setOrCreate('keyboardWidth', keyboardWidth);
    imeStorage.setOrCreate('showNumberRow', showNumberRow);
    imeStorage.setOrCreate('keyboardPanelDefaultHeight', this.resolveDefaultHeight(screen.width / density, screen.height / density));
    imeStorage.setOrCreate('keyboardPanelHeight', this.panelHeight);
    imeStorage.setOrCreate('keyboardPanelActualHeight', height / density);
    imeStorage.setOrCreate('keyboardExtensionHeight', extensionSlotVp);
    console.info('[OpenLess IME] layout=' + layout + ' requested=' + this.mode + ' width=' + width + ' height=' + height);
  }

  refresh(): Promise<void> {
    if (this.refreshQueued) return this.queue;
    this.refreshQueued = true;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      this.refreshQueued = false;
      if (this.panel !== panel) return;
      await this.apply();
    }).catch(() => {
      this.refreshQueued = false;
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
      this.mode = mode;
      this.dirty = true;
      try { await this.apply(); }
      catch (error) {
        console.error('[OpenLess IME] layout failed: ' + JSON.stringify(error));
        // A failure raised by an old panel after detach/attach belongs to that
        // old target: do not roll the new panel back or overwrite its status.
        if (this.panel !== panel) return;
        this.mode = previous;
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

  // Floating keeps resize(delta)'s independent scale and voice its small window.
  resizePanel(delta: number): void {
    if (!Number.isFinite(delta)) return;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel || this.mode === 'floating' || this.mode === 'voice') return;
      const previous = this.panelHeight;
      const previousCustomized = this.heightCustomized;
      const maxVp = this.maxFixedHeightVp();
      this.panelHeight = this.clamp(this.panelHeight + delta, Math.min(this.minFixedHeightVp(), maxVp), maxVp);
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

  // HM-Fix 悬浮移位防卡顿：beginMove 时缓存一次屏幕几何，拖动期间不再每
  // 个 Move 事件同步调 display.getDefaultDisplaySync()（每帧一次系统调用
  // 是整窗拖动卡顿的主因之一）。0/1 表示未缓存，drag 内回退查询。
  private moveWidthPx: number = 0
  private moveHeightPx: number = 0
  private moveDensityPx: number = 1

  private moveStarted: boolean = false;
  beginMove(): void {
    this.moveStarted = true;
    this.dragX = this.x; this.dragY = this.bottomOffset;
    try {
      const screen = display.getDefaultDisplaySync();
      this.moveWidthPx = screen.width; this.moveHeightPx = screen.height; this.moveDensityPx = screen.densityPixels;
    } catch (_) { this.moveWidthPx = 0; this.moveHeightPx = 0; this.moveDensityPx = 1; }
    // [jqa1] Seed the pump targets from this snapshot. endMove() syncs
    // x/bottomOffset from nextX/nextY before saving; without a seed, a
    // Down/Up (or coordinate-less Cancel from the middle handle) that
    // never reached drag() persisted the PREVIOUS drag's target — the
    // window jumped to a stale position on a bare tap. Seeding makes a
    // no-move release a true no-op in every entry (toolbar + middle bar).
    this.nextX = this.dragX;
    this.nextY = Math.round(this.dragY * this.moveDensityPx);
  }

  drag(dx: number, dy: number): void {
    if (this.mode !== 'floating' || !this.panel || !Number.isFinite(dx) || !Number.isFinite(dy)) return;
    // HM-Fix: 优先用 beginMove 缓存的屏幕几何，未缓存才回退查询。
    let screenW: number = this.moveWidthPx;
    let screenH: number = this.moveHeightPx;
    let densityPx: number = this.moveDensityPx;
    if (screenW <= 0 || screenH <= 0 || densityPx <= 0) {
      const screen = display.getDefaultDisplaySync();
      screenW = screen.width; screenH = screen.height; densityPx = screen.densityPixels;
      this.moveWidthPx = screenW; this.moveHeightPx = screenH; this.moveDensityPx = densityPx;
    }
    // y is defined over the BASE height (see floatingTopPx), so drag room
    // must exclude the extension too — otherwise grabbing the toolbar
    // with a card open re-bases y and the keyboard jumps sideways.
    const basePx = this.height;
    this.nextX = this.clamp(this.dragX + dx * densityPx / Math.max(1, screenW - this.width), 0, 1);
    // HM-P1-F 悬浮移位：dx/dy 是相对按下点的累计 vp 位移，基准必须是
    // beginMove 拍下的 dragY 快照（而不是每帧被队列写回的实时 bottomOffset）。
    // 旧实现拿实时 bottomOffset 再减累计 dy，第二次 Move 会把位移再加一遍，
    // 手只动一点键盘就指数式飞远。距底 px = dragY(vp)*density - dy(vp)*density，
    // density 只在此处乘一次（vp -> px），队列里再除回 vp。
    const roomPx = Math.max(1, screenH - basePx);
    const bottomPx = Math.round(this.dragY * densityPx);
    this.nextY = Math.round(this.clamp(bottomPx - dy * densityPx, 0, Math.max(0, roomPx - 12 * densityPx)));
    // 轻量去重：钳制后目标没变就不再发 moveTo（拖动过程仅直移窗口，不走
    // apply/resize；松手由 endMove 落盘）。
    if (!this.moving && this.nextX === this.x &&
      this.nextY === Math.round(this.bottomOffset * densityPx)) return;
    if (this.moving) return;
    this.moving = true;
    const panel = this.panel;
    // HM-Fix 拖位跟手：moveTo 不再挂共享 queue。queue 串着 apply() 的
    // resize/save，工具栏拖动期间每个 Move 都要等上一笔原生 resize 落地
    // 才执行一帧 moveTo——手指已走远、窗口迟到一个来回，看起来"不跟手"。
    // 这里独立泵送：同一时刻只在飞一笔 moveTo，未完成时新的 nextX/nextY
    // 只更新待发目标，落地后立刻以最新目标再发一笔（天然合帧）。
    // SDK @ohos.inputMethodEngine.d.ts Panel.moveTo：px、仅 FLG_FLOATING 生效。
    const pump = (): void => {
      if (this.panel !== panel || this.mode !== 'floating') { this.moving = false; return }
      const tx: number = this.nextX;
      const tyPx: number = this.nextY;
      this.x = tx; this.bottomOffset = tyPx / densityPx;
      this.y = this.clamp(1 - this.bottomOffset / Math.max(1, screenH / densityPx - this.floatingBaseHeightVp()), 0, 1);
      this.dirty = true;
      const px: number = Math.round(tx * (screenW - this.width));
      const py: number = this.floatingTopPx(screenH, densityPx, this.height);
      const waitMs = Math.max(0, 16 - (Date.now() - this.moveLastSentAt));
      this.moveCompletion = new Promise<void>((resolve) => {
        setTimeout((): void => resolve(), waitMs);
      }).then(async (): Promise<void> => {
        if (this.panel !== panel || this.mode !== 'floating') return;
        this.moveLastSentAt = Date.now();
        await panel.moveTo(px, py);
      }).then((): void => {
        if (this.panel !== panel || this.mode !== 'floating') { this.moving = false; return }
        if (this.x === tx && Math.round(this.bottomOffset * densityPx) === tyPx &&
          this.nextX === tx && this.nextY === tyPx) { this.moving = false; return }
        pump();
      }).catch(() => { this.moving = false; });
    };
    pump();
  }

  endMove(): void {
    if (!this.moveStarted) return;
    this.moveStarted = false;
    const panel = this.panel;
    // HM-Fix: 解耦泵可能还有最新一笔 nextX/nextY 未落地，落盘前先同步内存目标，
    // 否则松手保存的是上一帧位置（慢半拍）。px->vp 除法与 drag 内口径一致。
    if (this.moveDensityPx > 0) {
      this.x = this.nextX; this.floatingBottomOffset = this.nextY / this.moveDensityPx;
      if (this.moveHeightPx > 0) {
        this.y = this.clamp(1 - this.floatingBottomOffset /
          Math.max(1, this.moveHeightPx / this.moveDensityPx - this.floatingBaseHeightVp()), 0, 1);
      }
      this.dirty = true;
    }
    this.queue = this.queue.then(() => {
      if (panel && this.panel === panel) return this.save();
      return undefined;
    }).catch(() => {});
  }

  private async save(): Promise<void> {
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
      const fixedBottom = this.fixedBottomOffset;
      const floatingBottom = this.floatingBottomOffset;
      const voiceBottom = this.voiceBottomOffset;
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
      await settings.put('fixed_bottom_offset', fixedBottom);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('floating_bottom_offset', floatingBottom);
      if (this.panel !== panel || this.settings !== settings) return;
      await settings.put('voice_bottom_offset', voiceBottom);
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
