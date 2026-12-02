import { window } from '@kit.ArkUI';
import { deviceInfo } from '@kit.BasicServicesKit';
import { UserPreferences } from '../data/Types';
import { Store } from './Store';
import { Layout } from './Theme';

/** An app-owned subwindow, not a system overlay. The main ability owns its lifetime. */
export class FloatingCapsule {
  static readonly shared: FloatingCapsule = new FloatingCapsule();
  private stage?: window.WindowStage;
  private main?: window.Window;
  private child?: window.Window;
  private childStage?: window.WindowStage;
  private rectListener?: (options: window.RectChangeOptions) => void;
  private wanted: boolean = false;
  private failed: boolean = false;
  private running: boolean = false;
  private pending: boolean = false;
  private generation: number = 0;

  static supportedLayout(bp: string): boolean {
    return Layout.isWide(bp) || deviceInfo.deviceType === '2in1';
  }

  static publishPreferences(prefs: UserPreferences): void {
    const size: number = prefs.capsuleTranscriptFontSize ?? 14;
    Store.put<number>('capsuleTranscriptFontSize', Number.isFinite(size) ? Math.min(20, Math.max(12, size)) : 14);
    Store.put<boolean>('capsuleTranscriptEnabled', prefs.capsuleTranscriptEnabled !== false);
    Store.put<boolean>('showCapsule', prefs.showCapsule !== false);
  }

  attach(stage: window.WindowStage, main: window.Window): void {
    this.detach();
    this.stage = stage;
    this.main = main;
    const listener = (_options: window.RectChangeOptions): void => {
      if (this.main === main && this.rectListener === listener) this.reposition();
    };
    try {
      main.on('windowRectChange', listener);
      this.rectListener = listener;
    } catch (error) {
      console.warn('[OpenLess Capsule] window rectangle events unavailable');
    }
  }

  detach(): void {
    const main = this.main;
    const listener = this.rectListener;
    this.main = undefined;
    this.stage = undefined;
    this.rectListener = undefined;
    this.wanted = false;
    this.failed = false;
    this.generation++;
    if (main !== undefined && listener !== undefined) {
      try { main.off('windowRectChange', listener); } catch (error) {
        console.warn('[OpenLess Capsule] window rectangle listener detach failed');
      }
    }
    this.schedule();
  }

  setVisible(visible: boolean): void {
    if (this.wanted === visible) return;
    this.wanted = visible;
    this.failed = false;
    this.generation++;
    this.schedule();
  }

  reposition(): void {
    if (this.wanted && !this.failed) this.schedule();
  }

  private schedule(): void {
    // Serialize create/destroy and coalesce resize/move events. In particular,
    // a late create from the old stage cannot replace the current capsule.
    if (this.running) {
      this.pending = true;
      return;
    }
    this.running = true;
    this.reconcile().finally(() => {
      this.running = false;
      if (this.pending) {
        this.pending = false;
        this.schedule();
      }
    });
  }

  private async destroy(): Promise<void> {
    const child = this.child;
    this.child = undefined;
    this.childStage = undefined;
    if (child !== undefined) {
      try { await child.destroyWindow(); } catch (error) {
        // The stage may have already destroyed it.
        console.warn('[OpenLess Capsule] subwindow already unavailable');
      }
    }
  }

  private async reconcile(): Promise<void> {
    const stage = this.stage;
    const main = this.main;
    if (!this.wanted || stage === undefined || main === undefined) {
      await this.destroy();
      Store.put<string>('capsuleWindowStatus', 'hidden');
      return;
    }
    if (this.failed) return;
    const generation: number = this.generation;
    try {
      if (this.childStage !== stage) await this.destroy();
      if (generation !== this.generation) return;
      const opening: boolean = this.child === undefined;
      if (this.child === undefined) {
        const child: window.Window = await stage.createSubWindow('openless-dictation-capsule');
        this.child = child;
        this.childStage = stage;
        if (generation !== this.generation) { await this.destroy(); return; }
        await child.setUIContent('pages/FloatingCapsulePage');
        if (generation !== this.generation) { await this.destroy(); return; }
        // Unsupported decoration/opacity controls may safely fall back to the
        // platform chrome; the actual window operations still report failure.
        try { child.setWindowDecorVisible(false); } catch (error) {}
        try { child.setWindowBackgroundColor('#00000000'); } catch (error) {}
        await child.setWindowFocusable(false);
      }
      const child: window.Window = this.child;
      const fits: boolean = await this.position(child, main);
      if (!fits || generation !== this.generation) {
        await this.destroy();
        if (generation === this.generation) Store.put<string>('capsuleWindowStatus', 'hidden');
        return;
      }
      if (opening) await child.showWindow();
      if (generation !== this.generation) { await this.destroy(); return; }
      Store.put<string>('capsuleWindowStatus', 'visible');
    } catch (error) {
      await this.destroy();
      if (generation === this.generation) {
        this.failed = true;
        Store.put<string>('capsuleWindowStatus', 'unavailable');
        console.warn('[OpenLess Capsule] subwindows unavailable on this window');
      }
    }
  }

  private async position(child: window.Window, main: window.Window): Promise<boolean> {
    const context = main.getUIContext();
    const rect: window.Rect = main.getWindowProperties().windowRect;
    const gap: number = Math.round(context.vp2px(16));
    const bp: string = AppStorage.get<string>('bp') ?? Layout.SM;
    const navBarBottomVp: number = AppStorage.get<number>('navBarBottomVp') ?? 0;
    const bottomVp: number = Layout.isWide(bp) ? navBarBottomVp : Layout.dockClearance(navBarBottomVp, bp);
    const bottom: number = Math.round(context.vp2px(bottomVp));
    const availableHeight: number = rect.height - bottom - gap * 2;
    // Short freeform windows may not have room above the dock at all.
    if (availableHeight <= 0 || rect.width <= gap * 2) return false;
    const width: number = Math.min(rect.width - gap * 2, Math.round(context.vp2px(360)));
    const height: number = Math.min(availableHeight, Math.round(context.vp2px(120)));
    await child.resize(width, height);
    // moveWindowTo uses display coordinates in freeform mode and parent-local
    // coordinates otherwise. Stay inside the owning window in both cases.
    let freeform: boolean = deviceInfo.deviceType === '2in1';
    try { freeform = freeform || main.getWindowStatus() === window.WindowStatusType.FLOATING; } catch (error) {}
    const x: number = Math.max(0, rect.width - width - gap) + (freeform ? rect.left : 0);
    const y: number = rect.height - height - gap - bottom + (freeform ? rect.top : 0);
    await child.moveWindowTo(x, y);
    return true;
  }
}
