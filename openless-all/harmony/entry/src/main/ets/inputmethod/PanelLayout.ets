import { openImePreferences } from '../common/ImeSharing';
import { inputMethodEngine, InputMethodExtensionContext } from '@kit.IMEKit';
import { display } from '@kit.ArkUI';
import { deviceInfo } from '@kit.BasicServicesKit';
import { preferences } from '@kit.ArkData';
import { imeStorage } from './InputSession';

// Reserve the gesture/navigation indicator region below fixed IME content.
// The native panel still reaches the display bottom, so ArkUI must leave this
// hit-safe band inside the panel rather than letting the last row sit under it.
export const BOTTOM_SAFE_INSET_VP: number = 24;

// Only the default layout adapts automatically. Do not treat a portrait
// tablet's large width, or an ordinary phone rotated sideways, as a reason
// to split. Inputs are vp in the display's current orientation.
export function resolveTypingLayout(requested: string, widthVp: number, heightVp: number): string {
  if (requested === 'standard' && Number.isFinite(widthVp) && Number.isFinite(heightVp) &&
    widthVp > heightVp && heightVp >= 600 && widthVp >= 900) return 'split';
  return requested;
}

// Device class sets the initial height without shrinking a tablet's typing
// rows beneath the full header. Unknown classes use a conservative viewport
// fallback; saved user heights always take priority over this default.
export function defaultPanelHeight(deviceType: string, widthVp: number, heightVp: number): number {
  if (deviceType === 'tablet') return 360;
  if (deviceType === 'phone') return 300;
  if (Number.isFinite(widthVp) && Number.isFinite(heightVp) &&
    Math.min(widthVp, heightVp) >= 600 && Math.max(widthVp, heightVp) >= 900) return 360;
  return 300;
}

// These are IME panel modes, not application overlay windows.
class PanelLayout {
  private panel?: inputMethodEngine.Panel;
  private settings?: preferences.Preferences;
  private mode: string = 'standard';
  private scale: number = 1;
  private panelHeight: number = 300;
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
  private geometry: string = '';
  private flag: inputMethodEngine.PanelFlag = inputMethodEngine.PanelFlag.FLG_FIXED;

  async attach(panel: inputMethodEngine.Panel, context: InputMethodExtensionContext): Promise<void> {
    this.panel = panel;
    this.geometry = '';
    this.flag = inputMethodEngine.PanelFlag.FLG_FIXED;
    this.settings = undefined;
    let fallbackHeight = this.resolveDefaultHeight(Number.NaN, Number.NaN);
    try {
      const screen = display.getDefaultDisplaySync();
      fallbackHeight = this.resolveDefaultHeight(screen.width / screen.densityPixels, screen.height / screen.densityPixels);
      // Read into locals: preference IO can finish after a newer panel attaches.
      // An old attach must not publish its settings or apply to that new owner.
      const settings = await openImePreferences(context, 'ime_panel_layout');
      const saved = await settings.get('mode', 'standard');
      const scale = this.clamp(Number(await settings.get('scale', 1)), 0.8, 1.2);
      const savedHeight = Number(await settings.get('height', fallbackHeight));
      const heightCustomized = Boolean(await settings.get('height_customized', false));
      // Migrate the pre-device-aware tablet default (300vp) only when it was
      // never explicitly adjusted; user-selected 300vp remains untouched.
      const migratedHeight = fallbackHeight === 360 && !heightCustomized && savedHeight === 300
        ? fallbackHeight : savedHeight;
      const panelHeight = this.clamp(migratedHeight, 220, 420);
      const x = this.clamp(Number(await settings.get('x', 0.5)), 0, 1);
      const y = this.clamp(Number(await settings.get('y', 0.7)), 0, 1);
      if (this.panel !== panel) return;
      this.settings = settings;
      this.mode = saved === 'split' || saved === 'floating' || saved === 'onehand' || saved === 'voice'
        ? saved : 'standard';
      this.scale = scale;
      this.heightCustomized = heightCustomized || migratedHeight !== fallbackHeight;
      this.panelHeight = panelHeight;
      this.x = x;
      this.y = y;
    } catch (_) {
      if (this.panel !== panel) return;
      this.heightCustomized = false;
      this.panelHeight = fallbackHeight;
      console.warn('[OpenLess IME] layout preferences unavailable');
    }
    try { await this.apply(); }
    catch (_) {
      if (this.panel !== panel) return;
      this.mode = 'standard'; await this.apply();
    }
  }

  detach(): void { this.panel = undefined; }

  private resolveDefaultHeight(widthVp: number, heightVp: number): number {
    let deviceType = '';
    // Only the non-identifying device class is read; failures use dimensions.
    try { deviceType = deviceInfo.deviceType; } catch (_) {}
    return defaultPanelHeight(deviceType, widthVp, heightVp);
  }

  private clamp(value: number, min: number, max: number): number {
    return Number.isFinite(value) ? Math.max(min, Math.min(max, value)) : min;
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
      await panel.moveTo(Math.round(this.x * (screen.width - capWidth)),
        Math.round(this.y * (screen.height - capHeight)));
      if (this.panel !== panel) return;
      imeStorage.setOrCreate('keyboardLayout', 'voice');
      imeStorage.setOrCreate('keyboardBottomSafeInset', 0);
      imeStorage.setOrCreate('keyboardPanelDefaultHeight', this.resolveDefaultHeight(screen.width / density, screen.height / density));
      imeStorage.setOrCreate('keyboardPanelHeight', this.panelHeight);
      imeStorage.setOrCreate('keyboardPanelActualHeight', this.height / density);
      return;
    }
    const layout = resolveTypingLayout(this.mode, screen.width / density, screen.height / density);
    const floating = layout === 'floating';
    const geometry = screen.width + ':' + screen.height + ':' + density + ':' + this.mode + ':' + this.scale + ':' + this.panelHeight;
    // A resize can itself emit display/keyboard notifications. Do not resize
    // again unless the screen or requested layout actually changed.
    if (this.geometry === geometry) return;
    this.geometry = '';
    // Four typing rows, matching the iOS body and Android letter layout.
    // Digits remain on key hints and in the existing 123 layer; screen height
    // must not silently add a fifth row and change the keyboard's structure.
    const requestedHeight = floating ? Math.round(304 * this.scale) : this.panelHeight + BOTTOM_SAFE_INSET_VP;
    // Android header = 40 toolbar + 42 candidates + 1 separator = 83vp.
    // Keep the existing 18vp outer chrome and 21vp row gaps: 122 + 4*h.
    // 65% remains a preferred safety cap, not permission to compress the
    // encoding/candidate header. Preserve 12vp rows on very short screens,
    // but never ask the native panel to extend beyond the physical display.
    const minimumPanelVp = 122 + 4 * 12 + (floating ? 30 : 0);
    const maxPanelVp = Math.min(screen.height / density, requestedHeight,
      Math.max(minimumPanelVp, Math.floor(screen.height * 0.65 / density)));
    const showNumberRow = false;
    const rows = 4;
    this.width = floating ? Math.round(Math.min(screen.width * 0.9, 400 * this.scale * density)) : screen.width;
    const split = layout === 'split';
    const gap = 5;
    const columns = split ? 12 : 10;
    const gaps = split ? 10 : 9;
    // Width adaptation is independent of the user's fixed-panel height.
    // Rotating a wide tablet changes the effective split, not its saved height.
    const keyboardWidth = this.mode === 'onehand' ? Math.min(420, this.width / density * 0.72) - 12 : this.width / density - 12;
    const keyWidth = (keyboardWidth - gaps * gap) / columns;
    // 101vp chrome = 83vp full header + 6vp body gap + 12vp outer padding.
    // Do not cap fixed rows at 52vp or round each row down: the selected total
    // height must be used in full. Floating keeps its independent key-width cap.
    const availableKeyHeight = (maxPanelVp - 101 - (floating ? 30 : 0) - (rows - 1) * 7) / rows;
    const keyHeight = Math.max(12, floating ? Math.min(keyWidth, availableKeyHeight) : availableKeyHeight);
    const fittedHeight = rows * keyHeight + (rows - 1) * 7 + 101 + (floating ? 30 : 0);
    this.height = Math.round(Math.min(maxPanelVp, fittedHeight) * density);
    const flag = floating ? inputMethodEngine.PanelFlag.FLG_FLOATING : inputMethodEngine.PanelFlag.FLG_FIXED;
    if (flag !== this.flag) { panel.changeFlag(flag); this.flag = flag; }
    await panel.resize(this.width, this.height);
    if (this.panel !== panel) return;
    if (floating) await panel.moveTo(Math.round(this.x * (screen.width - this.width)),
      Math.round(this.y * (screen.height - this.height)));
    if (this.panel !== panel) return;
    this.geometry = geometry;
    // Publish the effective UI layout, but save() retains the requested mode.
    // Rotating back to portrait therefore restores the full keyboard.
    imeStorage.setOrCreate('keyboardLayout', layout);
    imeStorage.setOrCreate('keyboardBottomSafeInset', floating ? 0 : BOTTOM_SAFE_INSET_VP);
    imeStorage.setOrCreate('keyHeight', keyHeight);
    imeStorage.setOrCreate('keyWidth', keyWidth);
    imeStorage.setOrCreate('keyboardWidth', keyboardWidth);
    imeStorage.setOrCreate('showNumberRow', showNumberRow);
    imeStorage.setOrCreate('keyboardPanelDefaultHeight', this.resolveDefaultHeight(screen.width / density, screen.height / density));
    imeStorage.setOrCreate('keyboardPanelHeight', this.panelHeight);
    imeStorage.setOrCreate('keyboardPanelActualHeight', this.height / density);
    console.info('[OpenLess IME] layout=' + layout + ' requested=' + this.mode + ' width=' + this.width + ' height=' + this.height);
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
      this.mode = mode;
      try { await this.apply(); }
      catch (error) {
        console.error('[OpenLess IME] layout failed: ' + JSON.stringify(error));
        // A failure raised by an old panel after detach/attach belongs to that
        // old target: do not roll the new panel back or overwrite its status.
        if (this.panel !== panel) return;
        this.mode = previous; await this.apply(); throw new Error('layout failed');
      }
      // apply() can early-return after its owner checks; a stale select must not
      // save its mode into the new extension's settings.
      if (this.panel !== panel) return;
      await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '布局切换失败，请重试');
    });
  }

  // Fixed keyboard height matches Android's 300vp default / 220..420vp range.
  // Floating keeps resize(delta)'s independent scale and voice its small window.
  resizePanel(delta: number): void {
    if (!Number.isFinite(delta)) return;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!panel || this.panel !== panel || this.mode === 'floating' || this.mode === 'voice') return;
      const previous = this.panelHeight;
      const previousCustomized = this.heightCustomized;
      this.panelHeight = this.clamp(this.panelHeight + delta, 220, 420);
      this.heightCustomized = true;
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
      await this.apply();
      if (this.panel !== panel) return;
      await this.save();
    }).catch(() => {
      if (this.panel === panel) imeStorage.setOrCreate('status', '悬浮键盘调整失败');
    });
  }

  beginMove(): void { this.dragX = this.x; this.dragY = this.y; }

  drag(dx: number, dy: number): void {
    if (this.mode !== 'floating' || !this.panel) return;
    const screen = display.getDefaultDisplaySync();
    this.nextX = this.clamp(this.dragX + dx * screen.densityPixels / Math.max(1, screen.width - this.width), 0, 1);
    this.nextY = this.clamp(this.dragY + dy * screen.densityPixels / Math.max(1, screen.height - this.height), 0, 1);
    if (this.moving) return;
    this.moving = true;
    const panel = this.panel;
    this.queue = this.queue.then(async (): Promise<void> => {
      try {
        while (this.mode === 'floating' && this.panel === panel) {
          this.x = this.nextX; this.y = this.nextY;
          await panel.moveTo(Math.round(this.x * (screen.width - this.width)),
            Math.round(this.y * (screen.height - this.height)));
          if (this.panel !== panel || (this.x === this.nextX && this.y === this.nextY)) break;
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

  private async save(): Promise<void> {
    try {
      const settings = this.settings;
      const panel = this.panel;
      if (!settings || !panel) return;
      const mode = this.mode;
      const scale = this.scale;
      const panelHeight = this.panelHeight;
      const heightCustomized = this.heightCustomized;
      const x = this.x;
      const y = this.y;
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
      await settings.flush();
    } catch (_) { console.warn('[OpenLess IME] layout preferences not saved'); }
  }
}

export const panelLayout: PanelLayout = new PanelLayout();
