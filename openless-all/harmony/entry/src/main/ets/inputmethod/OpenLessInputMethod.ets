import { InputMethodExtensionAbility, inputMethodEngine } from '@kit.IMEKit';
import { display } from '@kit.ArkUI';
import { AbilityConstant } from '@kit.AbilityKit';
import { prepareSharedOfflineModel } from '../common/BundledOfflineModel';
import { panelLayout } from './PanelLayout';
import { imeStorage, inputSession } from './InputSession';
import { IME_SECURITY_UNKNOWN } from './ImeSecurityPolicy';

// A creation lease survives each await, including retirement before the native
// createPanel promise resolves. The layout service is shared across abilities.
class PanelCreation {
  generation: number = 0;
  panel?: inputMethodEngine.Panel;
  retired: boolean = false;
  destroyStarted: boolean = false;
}
let currentPanelCreation: PanelCreation | undefined;
// Request order, not native completion order, decides which ability may claim
// the shared layout. A superseded native create may still resolve much later.
let latestPanelRequest: PanelCreation | undefined;
let currentInputAbility: OpenLessInputMethod | undefined;

export default class OpenLessInputMethod extends InputMethodExtensionAbility {
  private engine: inputMethodEngine.InputMethodAbility = inputMethodEngine.getInputMethodAbility();
  private delegate: inputMethodEngine.KeyboardDelegate = inputMethodEngine.getKeyboardDelegate();
  private onText = (text: string): void => { inputSession.observeText(text); };
  private onSelection = (_oldBegin: number, _oldEnd: number, begin: number, end: number): void => {
    inputSession.observeSelection(begin, end);
  };
  private panel?: inputMethodEngine.Panel;
  private ready?: Promise<void>;
  private creation?: PanelCreation;
  private panelGeneration: number = 0;
  private showGeneration: number = 0;
  private active: boolean = false;
  private visible: boolean = false;
  // Security-mode callback must be removed with the exact same function object.
  private securityCallback?: (mode: number) => void;
  // Bumped on create/destroy so a stale callback can never gate a newer run.
  private securityGeneration: number = 0;
  // HM-R4: a rotation emits a burst of display 'change' events (fold, split
  // resize, orientation). Each one queued a full native resize+move, so the
  // panel stuttered. Coalesce the burst into one refresh after it settles.
  private displayChangeTimer: number = -1;
  private flushDisplayChange = (): void => {
    this.displayChangeTimer = -1;
    if (this.active && this.panel && currentPanelCreation === this.creation) panelLayout.refresh();
  };
  private onDisplayChange = (): void => {
    if (!this.active || !this.panel || currentPanelCreation !== this.creation) return;
    if (this.displayChangeTimer >= 0) clearTimeout(this.displayChangeTimer);
    this.displayChangeTimer = setTimeout(this.flushDisplayChange, 120);
  };
  private cancelDisplayChange(): void {
    if (this.displayChangeTimer >= 0) {
      clearTimeout(this.displayChangeTimer);
      this.displayChangeTimer = -1;
    }
  }

  private onStart = (keyboard: inputMethodEngine.KeyboardController, client: inputMethodEngine.InputClient): void => {
    if (!this.active) return;
    currentInputAbility = this;
    inputSession.attach(this.context, keyboard, client);
    console.info('[OpenLess IME] inputStart');
  };
  private onStop = (): void => {
    this.detachInput();
    this.visible = false;
    this.showGeneration++;
    this.panel?.hide().catch(() => {});
    console.info('[OpenLess IME] inputStop');
  };
  private onShow = (): void => {
    if (!this.active) return;
    this.visible = true;
    inputSession.resumeActor();
    const request = ++this.showGeneration;
    const generation = this.panelGeneration;
    const ready = this.ensurePanel();
    const requestedCreation = this.creation;
    ready.then(() => {
      const panel = this.panel;
      const creation = this.creation;
      if (this.active && this.visible && request === this.showGeneration &&
        generation === this.panelGeneration && panel && creation && this.ownsCreation(creation) && currentPanelCreation === creation) {
        return inputSession.refreshVisibleUxSettings().then(() => this.reloadAppLayout()).then(() => panelLayout.refresh()).then(() => {
          if (this.active && this.visible && request === this.showGeneration &&
            generation === this.panelGeneration && this.panel === panel && this.ownsCreation(creation) && currentPanelCreation === creation) {
            return panel.show();
          }
          return undefined;
        });
      }
      return undefined;
    }).catch(() => {
      if (this.active && this.visible && request === this.showGeneration && generation === this.panelGeneration &&
        (!currentPanelCreation || currentPanelCreation === requestedCreation)) {
        imeStorage.setOrCreate('status', '键盘加载失败');
      }
    });
  };
  private async reloadAppLayout(): Promise<void> {
    const panel = this.panel;
    const creation = this.creation;
    if (!this.active || !this.visible || !panel || !creation || !this.ownsCreation(creation) ||
      currentPanelCreation !== creation) return;
    try {
      await panelLayout.attach(panel, this.context);
    } catch (_) { console.warn('[OpenLess IME] app layout reload unavailable'); }
  }

  private onHide = (): void => {
    inputSession.suspendActor();
    if (currentInputAbility === this) inputSession.cancelVoice();
    this.visible = false;
    this.showGeneration++;
    this.panel?.hide().catch(() => {});
  };

  onCreate(): void {
    this.panelGeneration++;
    this.showGeneration++;
    this.ready = undefined;
    this.visible = false;
    this.active = true;
    // Security mode first: register the change listener and read the current
    // value before dictionaries/prewarm or input handling can run. A failed
    // query stays UNKNOWN, which keeps every restricted capability disabled.
    this.securityGeneration++;
    const securityGeneration = this.securityGeneration;
    const onSecurityMode = (mode: number): void => {
      if (!this.active || securityGeneration !== this.securityGeneration) return;
      inputSession.setSecurityMode(mode);
      inputSession.privacyChanged();
    };
    try {
      this.engine.on('securityModeChange', onSecurityMode);
      this.securityCallback = onSecurityMode;
      inputSession.setSecurityMode(this.engine.getSecurityMode());
    } catch (_) {
      inputSession.setSecurityMode(IME_SECURITY_UNKNOWN);
    }
    this.delegate.on('textChange', this.onText);
    this.delegate.on('selectionChange', this.onSelection);
    this.engine.on('inputStart', this.onStart);
    this.engine.on('inputStop', this.onStop);
    this.engine.on('keyboardShow', this.onShow);
    this.engine.on('keyboardHide', this.onHide);
    display.on('change', this.onDisplayChange);
    // The extension can start before EntryAbility in its own sandbox.
    prepareSharedOfflineModel(this.context);
    console.info('[OpenLess IME] created');
  }

  private detachInput(): void {
    if (currentInputAbility !== this) return;
    currentInputAbility = undefined;
    inputSession.detach();
  }

  private ensurePanel(): Promise<void> {
    if (this.ready) return this.ready;
    const generation = this.panelGeneration;
    const ready = this.createPanel(generation).catch(() => {
      // Retirement may await native destruction while a same-generation retry
      // already owns a new promise. Only this exact request may clear itself.
      if (this.active && generation === this.panelGeneration && this.ready === ready) this.ready = undefined;
      console.error('[OpenLess IME] panel creation failed');
      throw new Error('panel creation failed');
    });
    this.ready = ready;
    return ready;
  }

  private ownsCreation(creation: PanelCreation): boolean {
    return this.active && !creation.retired && creation.generation === this.panelGeneration &&
      this.creation === creation && latestPanelRequest === creation;
  }

  private retireCreation(creation: PanelCreation): Promise<void> {
    creation.retired = true;
    if (this.creation === creation) {
      this.creation = undefined;
      this.panel = undefined;
      this.ready = undefined;
    }
    // A late old failure must not detach another ability's layout singleton.
    if (currentPanelCreation === creation) {
      currentPanelCreation = undefined;
      panelLayout.detach();
    }
    if (latestPanelRequest === creation) latestPanelRequest = undefined;
    const panel = creation.panel;
    if (!panel || creation.destroyStarted) return Promise.resolve();
    creation.destroyStarted = true;
    return this.engine.destroyPanel(panel).catch(() => {});
  }

  private async createPanel(generation: number): Promise<void> {
    const creation = new PanelCreation();
    creation.generation = generation;
    this.creation = creation;
    latestPanelRequest = creation;
    try {
      const panel = await this.engine.createPanel(this.context, {
        type: inputMethodEngine.PanelType.SOFT_KEYBOARD,
        flag: inputMethodEngine.PanelFlag.FLG_FIXED
      });
      creation.panel = panel;
      if (!this.ownsCreation(creation)) { await this.retireCreation(creation); return; }
      this.panel = panel;
      currentPanelCreation = creation;
      await panelLayout.attach(panel, this.context);
      if (!this.ownsCreation(creation) || currentPanelCreation !== creation) {
        await this.retireCreation(creation); return;
      }
      await panel.setUiContent('pages/InputMethodPanel', imeStorage);
      if (!this.ownsCreation(creation) || currentPanelCreation !== creation) {
        await this.retireCreation(creation); return;
      }
      console.info('[OpenLess IME] panel ready');
    } catch (_) {
      const owned = this.ownsCreation(creation) && (!creation.panel || currentPanelCreation === creation);
      await this.retireCreation(creation);
      if (owned) throw new Error('panel content failed');
    }
  }

  onMemoryLevel(_level: AbilityConstant.MemoryLevel): void {
    if (this.active && currentInputAbility === this) inputSession.trimFrontendMemory();
  }

  onDestroy(): void {
    this.active = false;
    this.panelGeneration++;
    this.showGeneration++;
    this.ready = undefined;
    this.securityGeneration++;
    this.cancelDisplayChange();
    const onSecurityMode = this.securityCallback;
    this.securityCallback = undefined;
    if (onSecurityMode) {
      try { this.engine.off('securityModeChange', onSecurityMode); } catch (_) {}
    }
    try { this.delegate.off('textChange', this.onText); } catch (_) {}
    try { this.delegate.off('selectionChange', this.onSelection); } catch (_) {}
    this.visible = false;
    try { this.engine.off('inputStart', this.onStart); } catch (_) {}
    try { this.engine.off('inputStop', this.onStop); } catch (_) {}
    try { this.engine.off('keyboardShow', this.onShow); } catch (_) {}
    try { this.engine.off('keyboardHide', this.onHide); } catch (_) {}
    try { display.off('change', this.onDisplayChange); } catch (_) {}
    this.detachInput();
    const creation = this.creation;
    if (creation) this.retireCreation(creation).catch(() => {});
    console.info('[OpenLess IME] destroyed');
  }
}
