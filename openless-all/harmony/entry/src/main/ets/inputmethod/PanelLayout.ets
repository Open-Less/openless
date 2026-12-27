import { HEADER_HEIGHT, KEYBOARD_CHROME, DEFAULT_HEIGHT, ROW_GAP, KEY_GAP, DIGIT_EXTENSION, PILL_RAISE_VP, RAISED_ASSISTANT_HEIGHT, RAISED_COMPUTER_HEIGHT } from './KeyboardMetrics';
import { openImePreferences } from '../common/ImeSharing';
import { inputMethodEngine, InputMethodExtensionContext } from '@kit.IMEKit';
import { display } from '@kit.ArkUI';
import { deviceInfo } from '@kit.BasicServicesKit';
import { preferences } from '@kit.ArkData';
import { imeStorage } from './InputSession';

// Native fixed IME windows extend under the system gesture indicator. This
// clearance is independent of the user's optional extra bottom offset.
export const BOTTOM_SAFE_INSET_VP: number = 24;
export const FLOAT_HANDLE_VP: number = 32;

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
    this.geometry = '';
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

  detach(): void { this.panel = undefined; this.extensionHeight = 0; }

  /**
   * Open/close the raised extension card above the keyboard (Android
   * onExtensionHeightChanged parity). The card occupies *additional* window
   * height above the unchanged keyboard area; closing releases it and the
   * plain keyboard returns seamlessly. Idempotent per height value.
   */
  setExtensionHeight(heightVp: number): Promise<void> {
    const target = Number.isFinite(heightVp) ? Math.max(0, heightVp) : 0;
    if (Math.abs(target - this.extensionHeight) < 0.5) return Promise.resolve();
    // HM-S5 #2: the raised card grows the window UP only. bottomOffset is the
    // distance from the keyboard bottom to the screen bottom and is wholly
    // independent of extensionHeight — never touch it here (apply() adds the
    // extension exclusively to the top band).
    this.extensionHeight = target;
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
    const bottomPx = Math.min(Math.round(Math.max(this.bottomOffset, this.mode === 'floating' ? 0 : BOTTOM_SAFE_INSET_VP) * density),
      Math.max(0, screenHeightPx - totalHeightPx));
    return Math.max(0, screenHeightPx - totalHeightPx - bottomPx);
  }

  /** Current raised-extension height in vp (0 = closed). */
  extensionHeightVp(): number { return this.extensionHeight; }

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
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel || this.movingWindow()) return;
      this.panelHeight = this.clamp(heightVp, 180, 720);
      this.fixedBottom = Math.max(0, bottomVp);
      this.heightCustomized = true;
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
  floatingOffset(): number[] { return [this.x, this.bottomOffset]; }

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
    const limit = Math.min(720, Math.floor(screen[1] * 0.85), anchoredTop ? height + bottom : screen[1] - bottom);
    const h = this.clamp(height + (fromTop ? -dy : anchoredTop ? dy : 0), 220, limit);
    const b = anchoredTop ? height + bottom - h : fromBottom ? bottom - dy : bottom;
    return [w, h, fraction, this.clamp(b, 0, Math.max(0, screen[1] - h))];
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
    const maxBottom = Math.max(0, screenH - this.nextFloatHeight);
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

  private voiceWindowHeight(screenPx: number, density: number): number {
    // Leave room for the result preview and controls even in landscape.
    return Math.min(screenPx, Math.round(Math.max(100 * density, Math.min(148 * density, screenPx * 0.24))));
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
      const capHeight = this.voiceWindowHeight(screen.height, density);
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
      // HM-R3: 语音窗同样以距底定位（与悬浮形态共用 bottomOffset）。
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
    const extensionSnapshot = this.extensionHeight;
    const bottomSnapshot = this.bottomOffset;
    const modeSnapshot = this.mode;
    const leftHandSnapshot = this.leftHand;
    // HM-Q4: leftHand is part of the geometry key — flipping the single-hand
    // edge swaps the published insets, which the cached-geometry early
    // return above would otherwise swallow until an unrelated resize.
    const geometry = screen.width + ':' + screen.height + ':' + density + ':' + modeSnapshot + ':' + this.scale + ':' + this.panelHeight + ':' + digits + ':' + this.floatWidth + ':' + this.floatHeight + ':' + this.x + ':' + bottomSnapshot + ':' + extensionSnapshot + ':' + String(leftHandSnapshot);
    // A resize can itself emit display/keyboard notifications. Do not resize
    // again unless the screen or requested layout actually changed.
    if (this.geometry === geometry) return;
    this.geometry = '';
    // The safe area belongs to the native window, never to the typing rows.
    const wide = screen.width / density >= 600;
    const inset = floating ? 0 : wide ? 32 : BOTTOM_SAFE_INSET_VP;
    // On a portrait tablet the five-row default occupies about 36.5% of
    // the screen, including the safe area but not the transparent pill band.
    // Limit the grid to the host's 64vp row cap. Never rewrite saved bounds.
    const tabletDefault = wide && screen.height > screen.width && modeSnapshot !== 'floating';
    const tabletHeight = Math.min(HEADER_HEIGHT + 8 + 5 * 64 + 4 * 6,
      Math.round(screen.height / density * 0.365) - inset + 8);
    const extra = digits && !this.heightCustomized && this.panelHeight === DEFAULT_HEIGHT
      ? Math.max(DIGIT_EXTENSION, tabletDefault ? tabletHeight - DEFAULT_HEIGHT : 0) : 0;
    // The raised pinyin pill floats above the candidate strip, so the window
    // carries PILL_RAISE_VP of extra height for its band; key rows are sized
    // below from the same total, so they never shrink when a draft appears.
    const requestedHeight = floating ? Math.round((this.floatHeight > 0 ? this.floatHeight : 304 * this.scale) + extensionSnapshot) : this.panelHeight + extra + inset + PILL_RAISE_VP + extensionSnapshot;
    // Toolbar and composition occupy the same slot; only the three row gaps are extra.
    // 65% remains a preferred safety cap, not permission to compress the
    // encoding/candidate header. Preserve 12vp rows on very short screens,
    // but never ask the native panel to extend beyond the physical display.
    const minimumPanelVp = KEYBOARD_CHROME + inset + 3 * ROW_GAP + 4 * 12 + (floating ? 30 : 0) + extensionSnapshot;
    // The 65%-of-screen cap applies to the keyboard proper; a raised card
    // may protrude past it (Android RaisedKeyboardHost grows the window by
    // the extension height on top of the keyboard) but never past the
    // physical display. Key rows are sized from the keyboard part only, so
    // opening a card can never compress them.
    // HM-R3: 固定形态窗口在键盘之下还要装 bottomOffset 的留白带，总高
    // 上限同步放宽（且永不越物理屏、永不低于最小可用高），使下边手柄
    // 抬升距底时键盘真实高度不被 65% 上限压缩。
    const bottomBand = floating ? 0 : this.clamp(bottomSnapshot, 0, Math.max(0, screen.height / density - requestedHeight));
    const maxPanelVp = Math.min(screen.height / density, requestedHeight + bottomBand,
      Math.max(minimumPanelVp + bottomBand, Math.floor(screen.height * 0.85 / density) + extensionSnapshot + bottomBand));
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
    const availableKeyHeight = (maxPanelVp - bottomBand - inset - PILL_RAISE_VP - KEYBOARD_CHROME - (floating ? 30 + FLOAT_HANDLE_VP : 0) - extensionSnapshot - (rows - 1) * ROW_GAP) / rows;
    const keyHeight = Math.max(12, availableKeyHeight);
    const fittedHeight = rows * keyHeight + (rows - 1) * ROW_GAP + inset + PILL_RAISE_VP + KEYBOARD_CHROME + (floating ? 30 + FLOAT_HANDLE_VP : 0) + extensionSnapshot + bottomBand;
    const height = Math.round(Math.min(maxPanelVp, fittedHeight) * density);
    const flag = floating ? inputMethodEngine.PanelFlag.FLG_FLOATING : inputMethodEngine.PanelFlag.FLG_FIXED;
    if (flag !== this.flag) { panel.changeFlag(flag); this.flag = flag; }
    if (this.width !== width || this.height !== height) await panel.resize(width, height);
    if (this.panel !== panel) return;
    if (this.extensionHeight !== extensionSnapshot || this.bottomOffset !== bottomSnapshot) return;
    if (floating) await panel.moveTo(Math.round(this.x * (screen.width - width)),
      this.floatingTopPx(screen.height, density, height));
    if (this.panel !== panel) return;
    // Another extension/geometry change arrived while the native resize was
    // in flight: this pass is superseded. Skip publishing so the queued apply
    // lands the final (height, extension, bottomOffset) set atomically; the
    // keyboard stays anchored at the bottom instead of jumping mid-toggle.
    if (this.extensionHeight !== extensionSnapshot || this.bottomOffset !== bottomSnapshot || this.mode !== modeSnapshot) return;
    this.width = width;
    this.height = height;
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
    imeStorage.setOrCreate('keyboardPanelActualHeight', height / density);
    imeStorage.setOrCreate('keyboardExtensionHeight', extensionSnapshot);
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

  beginMove(): void {
    const screen = display.getDefaultDisplaySync();
    this.dragX = this.x;
    this.dragY = (screen.height - this.height - this.floatingTopPx(screen.height, screen.densityPixels, this.height)) / screen.densityPixels;
  }

  drag(dx: number, dy: number): void {
    if (this.mode !== 'floating' || !this.panel) return;
    const screen = display.getDefaultDisplaySync();
    this.nextX = this.clamp(this.dragX + dx * screen.densityPixels / Math.max(1, screen.width - this.width), 0, 1);
    // HM-P1-F 悬浮移位：dx/dy 是相对按下点的累计 vp 位移，基准必须是
    // beginMove 拍下的 dragY 快照（而不是每帧被队列写回的实时 bottomOffset）。
    // 旧实现拿实时 bottomOffset 再减累计 dy，第二次 Move 会把位移再加一遍，
    // 手只动一点键盘就指数式飞远。距底 px = dragY(vp)*density - dy(vp)*density，
    // density 只在此处乘一次（vp -> px），队列里再除回 vp。
    const roomPx = Math.max(0, screen.height - this.height);
    const bottomPx = Math.round(this.dragY * screen.densityPixels);
    this.nextY = Math.round(this.clamp(bottomPx - dy * screen.densityPixels,
      0, roomPx));
    if (this.moving) return;
    this.moving = true;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      try {
        while (this.mode === 'floating' && this.panel === panel) {
          const targetX = this.nextX;
          const targetY = this.nextY;
          this.x = targetX; this.bottomOffset = targetY / screen.densityPixels;
          this.y = this.clamp(1 - this.bottomOffset / Math.max(1, screen.height / screen.densityPixels - this.floatingBaseHeightVp()), 0, 1);
          this.dirty = true;
          await panel.moveTo(Math.round(this.x * (screen.width - this.width)),
            this.floatingTopPx(screen.height, screen.densityPixels, this.height));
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
  private resizeDirty: boolean = false;
  private resizeOwner?: inputMethodEngine.Panel;

  beginResizeEditor(): void {
    if (this.resizeSnapshot.length > 0) return;
    this.resizeOwner = this.panel;
    this.resizeDirty = this.dirty;
    this.resizeSnapshot = [this.panelHeight, this.heightCustomized ? 1 : 0, this.scale,
      this.floatWidth, this.floatHeight, this.x, this.y, this.fixedBottom, this.floatingBottom, this.sideInset];
  }

  finishResizeEditor(confirm: boolean): void {
    const snapshot = this.resizeSnapshot;
    if (snapshot.length === 0) return;
    const owner = this.resizeOwner;
    const dirty = this.resizeDirty;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (this.resizeSnapshot !== snapshot) return;
      if (!confirm) {
        this.panelHeight = snapshot[0]; this.heightCustomized = snapshot[1] === 1;
        this.scale = snapshot[2]; this.floatWidth = snapshot[3]; this.floatHeight = snapshot[4];
        this.x = snapshot[5]; this.y = snapshot[6]; this.fixedBottom = snapshot[7];
        this.floatingBottom = snapshot[8]; this.sideInset = snapshot[9];
        this.dirty = dirty;
        imeStorage.setOrCreate('keyboardSideInset', this.sideInset);
        this.geometry = '';
      }
      this.resizeSnapshot = [];
      this.resizeOwner = undefined;
      if (!owner || this.panel !== owner) return;
      if (confirm) await this.save();
      else await this.apply();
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
