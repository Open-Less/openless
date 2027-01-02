import { display, window } from '@kit.ArkUI';
import { usesFoldHalf, usesFoldRail } from './FoldNavigation';

/** Huawei recommended window-width boundaries (xs folds into compact sm).
 * https://developer.huawei.com/consumer/cn/doc/best-practices-V5/bpta-multi-device-bp-practice-V5
 * No device-type/orientation lock: split and floating windows share this path.
 */
export class Breakpoints {
  static readonly SM: string = 'sm';
  static readonly MD: string = 'md';
  static readonly LG: string = 'lg';
  static readonly XL: string = 'xl';

  static isCompact(bp: string): boolean {
    return bp === Breakpoints.SM;
  }

  static isWide(bp: string): boolean {
    return bp === Breakpoints.LG || bp === Breakpoints.XL;
  }

  static isExtraWide(bp: string): boolean {
    return bp === Breakpoints.XL;
  }

  static of(widthVp: number): string {
    if (widthVp < 600) return Breakpoints.SM;
    if (widthVp < 840) return Breakpoints.MD;
    if (widthVp < 1440) return Breakpoints.LG;
    return Breakpoints.XL;
  }
}

export class WindowWatcher {
  private win?: window.Window;
  private callback?: (bp: string, shortWindow: boolean, portrait: boolean) => void;
  private current: string = Breakpoints.SM;
  private shortWindow: boolean = false;
  private portrait: boolean = true;
  private initialized: boolean = false;
  private generation: number = 0;
  private sizeListener?: (size: window.Size) => void;
  private foldListener?: () => void;

  value(): string {
    return this.current;
  }

  start(target: window.Window, onChange: (bp: string, shortWindow: boolean, portrait: boolean) => void,
    onRail?: (rail: boolean, leftEdge: boolean, half?: boolean) => void): void {
    this.stop();
    this.win = target;
    this.callback = onChange;
    const generation: number = this.generation;
    if (onRail !== undefined) {
      let previous: boolean | undefined = undefined;
      let previousLeft = false;
      let previousHalf: boolean | undefined = undefined;
      const refresh = (): void => {
        if (generation !== this.generation || this.win !== target) return;
        let rail = false;
        let leftEdge = false;
        let half = false;
        try {
          if (display.isFoldable()) {
            const screen = display.getDefaultDisplaySync();
            const properties = target.getWindowProperties();
            if (properties.displayId === screen.id) {
              const mode = display.getFoldDisplayMode();
              const status = display.getFoldStatus();
              rail = usesFoldRail(true, mode, status, screen.width, screen.height);
              const rect = properties.windowRect;
              half = usesFoldHalf(true, mode, status, screen.width, screen.height, rect.width, rect.height);
              // Compare physical margins: unequal split panes need not be half a display.
              if (rail && rect.width > 0 && rect.left >= 0 && rect.left < screen.width - rect.left - rect.width) {
                try { leftEdge = target.getWindowStatus() === window.WindowStatusType.SPLIT_SCREEN; } catch (_) {}
              }
            }
          }
        } catch (_) { rail = false; }
        if (previous === rail && previousLeft === leftEdge && previousHalf === half) return;
        previous = rail;
        previousLeft = leftEdge;
        previousHalf = half;
        onRail(rail, leftEdge, half);
      };
      this.foldListener = refresh;
      try { target.on('windowRectChange', refresh); } catch (_) {}
      try { target.on('windowStatusChange', refresh); } catch (_) {}
      try { display.on('foldDisplayModeChange', refresh); } catch (_) {}
      try { display.on('foldStatusChange', refresh); } catch (_) {}
      try { display.on('change', refresh); } catch (_) {}
      refresh();
    }
    this.sizeListener = (size: window.Size): void => {
      // An already queued event from a destroyed/replaced window is obsolete.
      if (generation !== this.generation || this.win !== target) return;
      this.foldListener?.();
      this.apply(size.width, size.height);
    };
    try {
      const properties = target.getWindowProperties();
      this.apply(properties.windowRect.width, properties.windowRect.height);
      target.on('windowSizeChange', this.sizeListener);
    } catch (error) {
      console.error('[OpenLess Window] watcher failed: ' + JSON.stringify(error));
    }
  }

  stop(): void {
    this.generation++;
    if (this.foldListener !== undefined) {
      try { this.win?.off('windowRectChange', this.foldListener); } catch (_) {}
      try { this.win?.off('windowStatusChange', this.foldListener); } catch (_) {}
      try { display.off('foldDisplayModeChange', this.foldListener); } catch (_) {}
      try { display.off('foldStatusChange', this.foldListener); } catch (_) {}
      try { display.off('change', this.foldListener); } catch (_) {}
      this.foldListener = undefined;
    }
    if (this.win !== undefined && this.sizeListener !== undefined) {
      try {
        this.win.off('windowSizeChange', this.sizeListener);
      } catch (error) {
        console.warn('[OpenLess Window] detach failed');
      }
    }
    this.win = undefined;
    this.callback = undefined;
    this.sizeListener = undefined;
    this.initialized = false;
  }

  private apply(widthPx: number, heightPx: number): void {
    if (this.win === undefined || widthPx <= 0 || heightPx <= 0) return;
    // Bind conversion to this window's UIContext, not the default display density.
    // https://developer.huawei.com/consumer/cn/doc/harmonyos-faqs/faqs-arkui-753
    const context = this.win.getUIContext();
    const widthVp: number = context.px2vp(widthPx);
    const heightVp: number = context.px2vp(heightPx);
    const next: string = Breakpoints.of(widthVp);
    const short: boolean = heightVp < 480;
    // Portrait keeps the phone presentation on tablets (iOS demo layout).
    const portrait: boolean = heightVp >= widthVp;
    if (this.initialized && next === this.current && short === this.shortWindow &&
      portrait === this.portrait) return;
    this.initialized = true;
    this.current = next;
    this.shortWindow = short;
    this.portrait = portrait;
    if (this.callback !== undefined) this.callback(next, short, portrait);
  }
}
