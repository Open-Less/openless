import { inputMethod } from '@kit.IMEKit';
import { imeStorage, inputSession } from '../inputmethod/InputSession';
import { panelLayout } from '../inputmethod/PanelLayout';
import { SymbolGesture, letterSymbol, digitSymbol, symbolRows, localizedSymbol, liveSymbolHint } from '../inputmethod/SymbolGesture';
import { KeyHoldGesture } from '../inputmethod/KeyHoldGesture';
import { ClipboardEntry } from '../inputmethod/ClipboardHistory';

const BACKGROUND: Resource = $r('app.color.ime_panel_background');
const KEY: Resource = $r('app.color.ime_key_background');
const FUNCTION_KEY: Resource = $r('app.color.ime_function_background');
const INK: Resource = $r('app.color.ime_foreground');
const MUTED: Resource = $r('app.color.ime_secondary');
const ACCENT: Resource = $r('app.color.ime_accent');
const KEY_SHADOW: Resource = $r('app.color.ime_key_shadow');
const KEY_STROKE: Resource = $r('app.color.ime_key_stroke');
const ACTION_KEY: Resource = $r('app.color.ime_key_action');
const STATUS_READY: Resource = $r('app.color.ime_status_ready');
const STATUS_LOCAL: Resource = $r('app.color.ime_status_local');
const SEPARATOR: Resource = $r('app.color.ime_separator');
const VOICE_SURFACE: Resource = $r('app.color.ime_voice_surface');
const VOICE_PRIMARY: Resource = $r('app.color.ime_voice_primary');
const VOICE_ON_PRIMARY: Resource = $r('app.color.ime_voice_on_primary');
const VOICE_RECORDING: Resource = $r('app.color.ime_voice_recording');
const VOICE_WAVE: Resource = $r('app.color.ime_voice_wave');
const VOICE_TEAL: Resource = $r('app.color.ime_voice_teal');
const VOICE_BLUE: Resource = $r('app.color.ime_voice_blue');
const PANEL_SURFACE: Resource = $r('app.color.ime_panel_surface');
const PANEL_ELEVATED: Resource = $r('app.color.ime_panel_elevated');
const PANEL_SELECTED: Resource = $r('app.color.ime_panel_selected');

// ---------------------------------------------------------------------------
// 头部固定分区与字形尺寸（纯函数，无 ArkUI 依赖；app/scripts/harmony-ime-header-layout.test.mjs
// 直接抽取本标记块在 Node 中执行，确保测试验证的是真实 policy 而非复制品）。
// Android typing chrome: 40vp navigation/encoding + 42vp candidates + 1vp
// separator. Composition replaces navigation, never the candidate strip.
// ---------------------------------------------------------------------------
// @harmony-header-geometry begin
const HEADER_BODY_HEIGHT: number = 40;
const CANDIDATE_HEIGHT: number = 42;
const HEADER_SEPARATOR_HEIGHT: number = 1;
const HEADER_HEIGHT: number = HEADER_BODY_HEIGHT + CANDIDATE_HEIGHT + HEADER_SEPARATOR_HEIGHT;

export function headerPartition(): number[] {
  return [HEADER_HEIGHT, CANDIDATE_HEIGHT, HEADER_BODY_HEIGHT];
}

export function modeControlWidth(keyboardWidth: number): number {
  // Brand/tools and dismiss remain visible. The optional voice-polish entry
  // uses 112vp (104vp capsule + 8vp gap); narrow windows keep it in Tools.
  const sideButtons = keyboardWidth >= 360 ? 200 : keyboardWidth >= 300 ? 88 : 68;
  return Math.max(0, Math.min(144, keyboardWidth - sideButtons));
}

export function rawPreeditWidth(keyboardWidth: number): number {
  // The encoding owns the top row; only its 42vp clear action shares its width.
  return Math.max(0, keyboardWidth - 42);
}

/** 主标签字号：下限 12，上限 min(用户字号(+符号 2), 行高*0.46)。 */
export function glyphPrimarySize(configuredFontSize: number, keyHeight: number, symbol: boolean): number {
  const requested = symbol ? configuredFontSize + 2 : configuredFontSize;
  return Math.max(12, Math.min(requested, keyHeight * 0.46));
}

/** 右上角提示字号：min 8，上限 min(10, 行高*0.21)。 */
export function glyphSecondarySize(keyHeight: number): number {
  return Math.max(8, Math.min(10, keyHeight * 0.21));
}

/** Shift/Del/Enter 等功能文字：按行高封顶，上限 25。 */
export function glyphFunctionSize(keyHeight: number): number {
  return Math.max(11, Math.min(25, keyHeight * 0.48));
}
// @harmony-header-geometry end

// Pure UI policy, extracted from this source by harmony-ime-voice-ui.test.mjs.
// @harmony-voice-ui begin
export function modeThumbWidth(controlWidth: number): number {
  return Number.isFinite(controlWidth) ? Math.max(0, controlWidth - 6) / 3 : 0;
}

export function modeThumbOffset(controlWidth: number, selected: number): number {
  const index = Number.isFinite(selected) ? Math.max(0, Math.min(2, Math.trunc(selected))) : 0;
  return index * modeThumbWidth(controlWidth);
}

export function voiceStartAllowed(fullAccess: boolean, connected: boolean, editorVerified: boolean,
  password: boolean, pendingCommit: boolean, preedit: string, phase: string,
  writeInFlight: boolean, commitNeedsConfirmation: boolean): boolean {
  return fullAccess && connected && editorVerified && !password && !pendingCommit && !preedit &&
    phase === 'idle' && !writeInFlight && !commitNeedsConfirmation;
}

export function voiceEditAllowed(connected: boolean, editorVerified: boolean, password: boolean,
  pendingCommit: boolean, phase: string, holding: boolean, chinese: boolean, rimeReady: boolean,
  writeInFlight: boolean, commitNeedsConfirmation: boolean): boolean {
  // Local editor actions stay available in BASIC; recording never edits the host.
  return connected && editorVerified && !password && !pendingCommit && phase === 'idle' && !holding &&
    (!chinese || rimeReady) && !writeInFlight && !commitNeedsConfirmation;
}

export function voiceAmplitude(level: number, phase: string): number {
  return phase === 'recording' && Number.isFinite(level) ? Math.max(0, Math.min(1, level)) : 0;
}

export function voiceSamples(previous: number[], level: number, phase: string): number[] {
  const next: number[] = [];
  // Always return seven fresh finite samples; leaving recording clears history.
  for (let index = 0; index < 6; index++) {
    next.push(voiceAmplitude(previous[index + 1], phase));
  }
  next.push(voiceAmplitude(level, phase));
  return next;
}

export function voiceBarHeight(level: number, phase: string, index: number, count: number, maxHeight: number): number {
  const ceiling = Number.isFinite(maxHeight) ? Math.max(0, maxHeight) : 0;
  const base = Math.min(3, ceiling);
  const center = (count - 1) / 2;
  const profile = Math.max(0, 1 - Math.abs(index - center) / (center + 3));
  return base + (ceiling - base) * voiceAmplitude(level, phase) * profile;
}

export function voiceWaveHeight(bodyHeight: number, holding: boolean): number {
  if (!Number.isFinite(bodyHeight)) return 0;
  return holding ? Math.max(0, Math.min(32, bodyHeight - 44)) : voiceControlHeight(bodyHeight, true);
}

export function voiceWaveScale(bodyHeight: number, holding: boolean): number {
  return holding ? 1 : Math.min(1, voiceWaveHeight(bodyHeight, false) / 59);
}

export function voiceBodyHeight(panelHeight: number, safeInset: number, floating: boolean): number {
  // Same fixed chrome as build(): 83 header + 6 gap + 4 top + 8 bottom.
  // Floating additionally owns a 24vp handle and 6vp gap. No native resize.
  if (!Number.isFinite(panelHeight) || !Number.isFinite(safeInset)) return 0;
  return Math.max(0, panelHeight - 101 - Math.max(0, safeInset) - (floating ? 30 : 0));
}

export function voiceFooterHeight(bodyHeight: number): number {
  return Number.isFinite(bodyHeight) ? Math.max(0, Math.min(44, bodyHeight * 0.28)) : 0;
}

export function voiceControlHeight(bodyHeight: number, recording: boolean): number {
  if (!Number.isFinite(bodyHeight)) return 0;
  // Reserve the footer first, then an 18vp caption and 4vp gap when they fit.
  const main = Math.max(0, bodyHeight - voiceFooterHeight(bodyHeight));
  return Math.max(0, Math.min(recording ? 96 : 60, main - (main >= 44 ? 22 : 0)));
}
// @harmony-voice-ui end

// @harmony-panel-ui begin
export function panelTileSize(width: number): number {
  // Three tiles, each with 4vp side margins, always fit even a 160vp window.
  return Number.isFinite(width) ? Math.max(0, Math.min(88, width / 3 - 8)) : 0;
}

export function panelCellWidth(width: number, maximumColumns: number): number {
  if (!Number.isFinite(width) || !Number.isFinite(maximumColumns)) return 0;
  const inner = Math.max(0, width - 16);
  const columns = Math.max(1, Math.min(Math.trunc(maximumColumns), Math.floor(inner / 70)));
  return Math.max(0, inner / columns - 6);
}

export function panelTabWidth(width: number): number {
  return Number.isFinite(width) ? Math.max(0, Math.min(104, (width - 96) / 3)) : 0;
}

export function panelLocalEditAllowed(connected: boolean, pending: boolean, chinese: boolean, ready: boolean,
  phase: string, holding: boolean, writing: boolean, confirmation: boolean): boolean {
  // Same local typing gate as the keyboard, plus busy/recovery protection.
  // BASIC and unverified editors still support ordinary local backspace.
  return connected && !pending && (!chinese || ready) && phase === 'idle' && !holding && !writing && !confirmation;
}

export function capsuleControlHeight(panelHeight: number): number {
  return Number.isFinite(panelHeight) ? Math.max(0, Math.min(56, (panelHeight - 28) * 0.45)) : 0;
}

export function capsuleReviewHeight(panelHeight: number): number {
  return Math.min(32, capsuleControlHeight(panelHeight));
}

export function capsuleRowGap(panelHeight: number): number {
  return Math.min(8, capsuleControlHeight(panelHeight) * 0.15);
}
// @harmony-panel-ui end

@Entry(imeStorage)
@Component
struct InputMethodPanel {
  @LocalStorageLink('connected') @Watch('onKeyHoldContextChanged') connected: boolean = false;
  @LocalStorageLink('status') @Watch('onHeaderNoticeChanged') status: string = '等待输入框';
  @LocalStorageLink('enterLabel') enterLabel: string = '换行';
  @LocalStorageLink('chinese') @Watch('onKeyHoldContextChanged') chinese: boolean = true;
  @LocalStorageLink('preedit') @Watch('resetCandidateScroll') preedit: string = '';
  @LocalStorageLink('candidates') candidates: string[] = [];
  @LocalStorageLink('candidatesLoading') candidatesLoading: boolean = false;
  @LocalStorageLink('toolbarActions') toolbarActions: string[] = ['layout', 'emoji', 'voice', 'settings'];
  @LocalStorageLink('keyFontSize') keyFontSize: number = 22;
  @LocalStorageLink('keyboardPanelHeight') keyboardPanelHeight: number = 300;
  @LocalStorageLink('keyboardPanelDefaultHeight') keyboardPanelDefaultHeight: number = 300;
  @LocalStorageLink('keyboardPanelActualHeight') keyboardPanelActualHeight: number = 300;
  @LocalStorageLink('keyboardBottomSafeInset') keyboardBottomSafeInset: number = 24;
  @LocalStorageLink('swipeSymbols') swipeSymbols: boolean = true;
  @LocalStorageLink('keySound') keySound: boolean = false;
  @LocalStorageLink('clipboardItems') clipboardItems: ClipboardEntry[] = [];
  @LocalStorageLink('clipboardStatus') clipboardStatus: string = '';
  @LocalStorageLink('clipboardAutoRead') clipboardAutoRead: boolean = false;
  @LocalStorageLink('cloudEnabled') cloudEnabled: boolean = false;
  @LocalStorageLink('symbolFeedback') symbolFeedback: string = '';
  @LocalStorageLink('dictionaryStatus') dictionaryStatus: string = '公共词库：自动更新';
  @LocalStorageLink('dictionaryAuto') dictionaryAuto: boolean = true;
  @LocalStorageLink('rimeReady') rimeReady: boolean = false;
  @LocalStorageLink('page') page: number = 0;
  @LocalStorageLink('hasNext') hasNext: boolean = false;
  @LocalStorageLink('password') @Watch('onKeyHoldContextChanged') password: boolean = false;
  @LocalStorageLink('editorVerified') editorVerified: boolean = false;
  @LocalStorageLink('voicePhase') @Watch('onVoicePhaseChanged') voicePhase: string = 'idle';
  @LocalStorageLink('voiceHolding') voiceHolding: boolean = false;
  @LocalStorageLink('voiceText') voiceText: string = '';
  @LocalStorageLink('voiceLevel') @Watch('onVoiceLevelChanged') voiceLevel: number = 0;
  @LocalStorageLink('pendingCommit') pendingCommit: boolean = false;
  @LocalStorageLink('writeInFlight') writeInFlight: boolean = false;
  @LocalStorageLink('commitNeedsConfirmation') commitNeedsConfirmation: boolean = false;
  @LocalStorageLink('keyboardLayout') @Watch('onKeyHoldContextChanged') keyboardLayout: string = 'standard';
  @LocalStorageLink('keyHeight') @Watch('onKeyHoldContextChanged') keyHeight: number = 52;
  @LocalStorageLink('keyWidth') @Watch('onKeyHoldContextChanged') keyWidth: number = 52;
  @LocalStorageLink('keyboardWidth') @Watch('onKeyHoldContextChanged') keyboardWidth: number = 574;
  @LocalStorageLink('showNumberRow') @Watch('onKeyHoldContextChanged') showNumberRow: boolean = false;
  // IME Kit security mode is supplied by the extension; it never grants system permissions.
  @LocalStorageLink('securityMode') securityMode: number = -1;
  @LocalStorageLink('fullAccess') @Watch('onKeyHoldContextChanged') fullAccess: boolean = false;
  @LocalStorageLink('securityStatus') securityStatus: string = '安全模式确认中';
  @State voiceHistory: number[] = [0, 0, 0, 0, 0, 0, 0];
  @State dismissedHeaderNotice: string = '';
  @State uppercase: boolean = false;
  @State capsLock: boolean = false;
  @State @Watch('onKeyHoldContextChanged') layer: number = 0;
  @State utility: number = 0;
  @State toolTab: number = 0;
  @State toolPosition: number = 0;
  @State shortcutSlot: number = 0;
  @State expanded: boolean = false;
  @State symbolPage: number = 0;
  @State previewId: string = '';
  @State previewSymbol: string = '';
  @State previewArmed: boolean = false;
  private symbolGesture: SymbolGesture = new SymbolGesture();
  // 空格语音/退格连删的按住边界；纯策略，无计时器。
  private keyHold: KeyHoldGesture = new KeyHoldGesture();
  private toolSwiper: SwiperController = new SwiperController();
  private candidateScroller: Scroller = new Scroller();
  private expandedScroller: Scroller = new Scroller();

  private resetCandidateScroll(): void {
    this.candidateScroller.scrollTo({ xOffset: 0, yOffset: 0 });
    this.expandedScroller.scrollTo({ xOffset: 0, yOffset: 0 });
  }

  @Styles
  keySurface() {
    // ArkUI border(BorderOptions) and shadow(ShadowOptions), API 7.
    .border({ width: 1, color: KEY_STROKE, radius: 6 })
    .shadow({ radius: 0.5, color: KEY_SHADOW, offsetX: 0, offsetY: 2 })
  }

  // Official SDK component/*.d.ts: Scroll/Flex/Grid/Swiper, margin and shadow
  // use API 7 forms; PasteButton remains its original API 10 security component.
  // accessibilitySelected is API 13; hitTestBehavior is API 9 (baseline API 23).
  // Shared utility surfaces use backgroundColor/borderRadius/padding/shadow
  // (API 7), never blur/material or post-23 attributes.
  @Styles
  panelCard() {
    .backgroundColor(PANEL_SURFACE).borderRadius(16).padding(8)
    .shadow({ radius: 0.5, color: KEY_SHADOW, offsetX: 0, offsetY: 1 })
  }

  @Styles
  panelAction() {
    .backgroundColor(PANEL_ELEVATED).borderRadius(22).padding({ left: 8, right: 8 })
  }

  private localPanelEditing(): boolean {
    return panelLocalEditAllowed(this.connected, this.pendingCommit, this.chinese, this.rimeReady,
      this.voicePhase, this.voiceHolding, this.writeInFlight, this.commitNeedsConfirmation);
  }

  @Styles
  pressMotion() {
    .stateStyles({
      normal: { .scale({ x: 1, y: 1 }).opacity(1) },
      pressed: { .scale({ x: 0.94, y: 0.94 }).opacity(0.78) }
    })
    .animation({ duration: 90, curve: Curve.EaseOut })
  }

  private row(index: number): string[] {
    if (this.layer === 2) {
      return symbolRows(this.symbolPage, this.chinese)[index];
    }
    const letters: string[] = this.keyboardLayout === 'split' ?
      ['qwertyuiop', 'asdfgghjkl', 'zxcvvbnm'] : ['qwertyuiop', 'asdfghjkl', 'zxcvbnm'];
    return (!this.chinese && this.uppercase ? letters[index].toUpperCase() : letters[index]).split('');
  }

  private hint(index: number, position: number): string {
    if (this.layer !== 0) return '';
    return letterSymbol(index, position, this.keyboardLayout === 'split', this.chinese);
  }

  private keyContext(): string {
    return inputSession.bindingVersion().toString() + ':' + this.chinese + ':' + this.layer + ':' + this.symbolPage + ':' + this.keyboardLayout + ':' + this.utility + ':' + this.liveSwipeEnabled();
  }

  private liveSwipeEnabled(): boolean { return imeStorage.get<boolean>('swipeSymbols') !== false; }

  private clearPreview(id: string): void {
    if (this.previewId === id) { this.previewId = ''; this.previewSymbol = ''; this.previewArmed = false; }
  }

  private armSymbol(id: string, symbol: string, mode: string): void {
    const current = liveSymbolHint(id, symbol, this.chinese);
    if (this.symbolGesture.arm(id, current, this.keyContext(), mode, this.liveSwipeEnabled())) {
      this.previewId = id; this.previewSymbol = current; this.previewArmed = true;
    }
  }

  private moveSymbol(id: string, event: GestureEvent): void {
    const armed = this.symbolGesture.move(id, event.offsetX, event.offsetY, this.swipeDistance());
    if (this.previewId === id) this.previewArmed = armed;
  }

  private swipeDistance(): number { return Math.max(22, Math.min(30, this.keyHeight * 0.48)); }

  private keyGap(): number { return 5; }

  private keyHoldContext(): string {
    // keyContext() 含 inputSession.bindingVersion()/generation/layer/语言/layout/utility/symbolPage，
    // 可挡住 A→B 连接切换但 connected 仍为 true 时旧触摸的迟到动作。
    // 几何字段单独纳入：分屏/floating/悬浮/大字设置可能只改尺寸、layout 名不变，
    // 旧 press 复制旧 bounds 会造成迟到重复/错误释放。
    return this.keyContext() + ':' + this.connected + ':' + this.fullAccess + ':' + this.password +
      ':' + this.keyHeight + ':' + this.keyWidth + ':' + this.keyboardWidth + ':' +
      (this.showNumberRow ? '1' : '0');
  }

  private syncKeyHoldContext(): void {
    if (this.keyHold.setContext(this.keyHoldContext())) inputSession.cancelVoiceHold();
  }

  private invalidateKeyHold(): void {
    if (this.keyHold.invalidate()) inputSession.cancelVoiceHold();
  }

  private onKeyHoldContextChanged(): void {
    this.invalidateKeyHold();
  }

  /** onAreaChange 的 Length 在 vp 上是 number；非数值/资源一律视为未知几何（fail-safe）。 */
  private areaSize(value: Length): number {
    if (typeof value === 'number') return value > 0 ? value : 0;
    if (typeof value === 'string') {
      const parsed = Number.parseFloat(value);
      return Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
    }
    return 0;
  }

  private applyHoldResult(keyId: string, result: string): void {
    if (result === 'release') inputSession.releaseVoiceHold();
    else if (result === 'cancel') inputSession.cancelVoiceHold();
  }

  /**
   * 无障碍单击的显式分发路径（onAccessibilityActionIntercept，API20+；兼容基线 23）。
   * 由可信无障碍操作触发，不读取会拦截迟到旧回调的 keyHold 失效状态；按当前 enabled 条件
   * 分发一次并 INTERCEPT 默认行为，避免默认 click 再补一次；不重置全局状态去复活旧键。
   * 官方文档：https://developer.huawei.com/consumer/cn/doc/doccenter-references/api/ts-universal-accessibility-event
   */
  private handleKeyAccessibilityAction(keyId: string, action: AccessibilityAction): AccessibilityActionInterceptResult {
    if (action !== AccessibilityAction.ACCESSIBILITY_CLICK) {
      return AccessibilityActionInterceptResult.ACTION_CONTINUE;
    }
    const editable = this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady);
    if (!editable) return AccessibilityActionInterceptResult.ACTION_CONTINUE;
    if (keyId === 'backspace:letters' || keyId === 'backspace:numpad') {
      inputSession.backspace();
      return AccessibilityActionInterceptResult.ACTION_INTERCEPT;
    }
    if (keyId === 'space:main' || keyId === 'space:left' || keyId === 'space:right') {
      if (this.voicePhase === 'idle') {
        inputSession.space();
        return AccessibilityActionInterceptResult.ACTION_INTERCEPT;
      }
    }
    return AccessibilityActionInterceptResult.ACTION_CONTINUE;
  }

  /** 仅观察触摸流，不 stopPropagation / 不消费事件，保证原有 tap 与无障碍点击不变。 */
  private handleKeyTouch(keyId: string, event: TouchEvent): void {
    this.syncKeyHoldContext();
    if (event.type === TouchType.Down) {
      // 任意第二指按下：统一 invalidate 全部键（split 右键新 Down 也必须取消左键 owned hold），
      // 并拒绝本事件的新 begin；两键的 late Up/tap 都由 keyHold 失效状态封住。
      if (event.touches.length > 1) {
        this.invalidateKeyHold();
        return;
      }
      if (event.changedTouches.length > 0) {
        const touch = event.changedTouches[0];
        this.keyHold.begin(keyId, touch.id, touch.x, touch.y);
      } else if (event.touches.length > 0) {
        const touch = event.touches[0];
        this.keyHold.begin(keyId, touch.id, touch.x, touch.y);
      }
      return;
    }
    const pointerId = this.keyHold.pointerId(keyId);
    if (pointerId < 0) return;
    if (event.type === TouchType.Move) {
      for (let index = 0; index < event.changedTouches.length; index++) {
        const touch = event.changedTouches[index];
        if (touch.id === pointerId) {
          if (this.keyHold.move(keyId, touch.id, touch.x, touch.y)) {
            // 出界即取消（InputSession 同步清 voiceHolding，UI 不会继续显示“松开输入”）；
            // 之后 Up/GestureEnd 由 policy 幂等返回 none，无需额外视觉状态。
            this.applyHoldResult(keyId, this.keyHold.cancelHeld(keyId));
          }
          return;
        }
      }
      return;
    }
    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      const cancelled = event.type === TouchType.Cancel;
      for (let index = 0; index < event.changedTouches.length; index++) {
        const touch = event.changedTouches[index];
        if (touch.id === pointerId) {
          this.applyHoldResult(keyId, this.keyHold.finishTouch(keyId, touch.id, cancelled));
          return;
        }
      }
      // TouchCancel 可能不带本触点：按 fail-safe 取消本键 hold。
      if (cancelled) this.applyHoldResult(keyId, this.keyHold.finishTouch(keyId, pointerId, true));
    }
  }

  private finishSymbol(id: string, mode: string): void {
    const symbol = this.symbolGesture.finish(id, this.keyContext(), mode, this.liveSwipeEnabled());
    this.clearPreview(id);
    if (symbol) this.insertSymbol(symbol);
  }

  private cancelSymbol(id: string, mode: string = ''): void {
    if (this.symbolGesture.cancel(id, mode)) this.clearPreview(id);
  }

  private insertSymbol(symbol: string): void {
    inputSession.insertSymbol(localizedSymbol(symbol, this.chinese));
    if (this.uppercase && !this.capsLock) this.uppercase = false;
  }

  private tapKey(id: string, key: string, letter: boolean): void {
    if (!this.symbolGesture.tap(id, this.keyContext())) return;
    this.clearPreview(id);
    if (letter) this.insert(key); else this.insertSymbol(key);
  }

  @Builder
  characterKey(key: string, hint: string, id: string, weight: number, letter: boolean, auxiliary: boolean = false) {
    Stack({ alignContent: Alignment.Top }) {
      Button({ type: ButtonType.Normal }) {
        Stack({ alignContent: Alignment.Center }) {
          Text(letter ? key : localizedSymbol(key, this.chinese))
            .fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, !letter))
            .fontColor(this.previewId === id && this.previewArmed ? '#FFFFFF' : INK)
            .translate({ y: hint && this.keyHeight >= 24 ? glyphSecondarySize(this.keyHeight) / 2 : 0 })
          if (hint && this.keyHeight >= 24) {
            Column() {
              Text(liveSymbolHint(id, hint, this.chinese)).fontSize(glyphSecondarySize(this.keyHeight)).fontColor(this.previewId === id && this.previewArmed ? '#FFFFFF' : MUTED)
                .height(glyphSecondarySize(this.keyHeight) + 2).width('100%').textAlign(TextAlign.Center)
            }.width('100%').height('100%').padding({ top: 1 })
              .hitTestBehavior(HitTestMode.None)
          }
        }.width('100%').height('100%')
      }.width('100%').height('100%').keySurface().padding(0)
        .backgroundColor(this.previewId === id && this.previewArmed ? ACCENT : (auxiliary ? FUNCTION_KEY : KEY))
        .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).pressMotion().focusable(false)
        .accessibilityText(hint ? localizedSymbol(key, this.chinese) + (this.swipeSymbols ? '，长按或上滑输入' : '，长按输入') + liveSymbolHint(id, hint, this.chinese) : localizedSymbol(key, this.chinese))
        .onTouch((event: TouchEvent) => {
          if (event.type === TouchType.Down && event.touches.length) this.symbolGesture.begin(id, this.keyContext(), event.touches[0].x, event.touches[0].y);
          else if (event.type === TouchType.Move && event.touches.length) {
            if (this.symbolGesture.moveTouch(id, event.touches[0].x, event.touches[0].y)) this.clearPreview(id);
          }
          else if (event.type === TouchType.Cancel) this.cancelSymbol(id);
        })
        .gesture(GestureGroup(GestureMode.Exclusive,
          PanGesture({ direction: PanDirection.Up, distance: this.swipeDistance() })
            .onActionStart((event: GestureEvent) => { this.armSymbol(id, hint, 'swipe'); this.moveSymbol(id, event); })
            .onActionUpdate((event: GestureEvent) => { this.moveSymbol(id, event); })
            .onActionEnd((event: GestureEvent) => { this.moveSymbol(id, event); this.finishSymbol(id, 'swipe'); })
            .onActionCancel(() => { this.cancelSymbol(id, 'swipe'); }),
          LongPressGesture({ duration: 350, repeat: false })
            .onAction(() => { this.armSymbol(id, hint || key, 'hold'); })
            .onActionEnd(() => { this.finishSymbol(id, 'hold'); })
            .onActionCancel(() => { this.cancelSymbol(id, 'hold'); }),
          TapGesture().onAction(() => { this.tapKey(id, key, letter); })
        ))
      if (this.previewId === id && this.previewSymbol) {
        Column({ space: 1 }) {
          Text(this.previewSymbol).fontSize(27).fontColor(this.previewArmed ? ACCENT : MUTED)
          Text(this.previewArmed ? '松开输入' : '松开取消').fontSize(10).fontColor(MUTED)
        }.height(50).constraintSize({ minWidth: 60 }).padding({ left: 8, right: 8 })
          .justifyContent(FlexAlign.Center).backgroundColor(KEY).borderRadius(9)
          .shadow({ radius: 8, color: '#33000000', offsetY: 2 }).translate({ y: -50 })
          .hitTestBehavior(HitTestMode.None)
      }
    }.height(this.keyHeight).width(this.keyWidth * weight).zIndex(this.previewId === id ? 10 : 0)
  }

  private insert(text: string): void {
    inputSession.insert(text);
    if (this.uppercase && !this.capsLock) this.uppercase = false;
  }

  private language(): void {
    this.invalidateKeyHold();
    inputSession.toggleLanguage();
    this.uppercase = false;
    this.capsLock = false;
  }

  private shift(): void {
    if (this.layer === 2) { this.symbolPage = this.symbolPage === 0 ? 1 : 0; return; }
    if (this.chinese) inputSession.toggleLanguage();
    this.uppercase = !this.uppercase;
    this.capsLock = false;
  }

  private inputMethods(): void {
    inputMethod.getSetting().showOptionalInputMethods().catch(() => {
      this.status = '请在系统输入法菜单切换';
    });
  }

  private voice(): void {
    if (!this.voiceCanStart()) return;
    this.utility = 0;
    this.expanded = false;
    inputSession.startVoice();
  }

  private voiceCanStart(): boolean {
    return voiceStartAllowed(this.fullAccess, this.connected, this.editorVerified, this.password,
      this.pendingCommit, this.preedit, this.voicePhase, this.writeInFlight, this.commitNeedsConfirmation);
  }

  private voiceCanEdit(): boolean {
    return voiceEditAllowed(this.connected, this.editorVerified, this.password, this.pendingCommit,
      this.voicePhase, this.voiceHolding, this.chinese, this.rimeReady, this.writeInFlight, this.commitNeedsConfirmation);
  }

  private voiceBody(): number {
    return voiceBodyHeight(this.keyboardPanelActualHeight, this.keyboardBottomSafeInset, this.keyboardLayout === 'floating');
  }

  private onVoicePhaseChanged(): void {
    // A new recording cannot reuse the previous session's samples.
    this.voiceHistory = voiceSamples([], 0, 'idle');
  }

  private onVoiceLevelChanged(): void {
    this.voiceHistory = voiceSamples(this.voiceHistory, this.voiceLevel, this.voicePhase);
  }

  // ArkUI API 7: fixed-size Row shapes, dimensions, radius and property animation.
  // HitTestMode.None / hitTestBehavior: API 9. Decoration never owns input.
  @Builder
  voiceWaveform(holding: boolean) {
    Row({ space: 4 * voiceWaveScale(this.voiceBody(), holding) }) {
      ForEach(holding ? [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18] : [0, 1, 2, 3, 4, 5, 6], (index: number) => {
        Row() {}.width((holding ? 3 : 5) * voiceWaveScale(this.voiceBody(), holding))
          .height(voiceBarHeight(holding ? this.voiceLevel : this.voiceHistory[index], this.voicePhase,
            index, holding ? 19 : 7, Math.min(holding ? 29 : 49, voiceWaveHeight(this.voiceBody(), holding) * 0.52)))
          .borderRadius(2).backgroundColor(holding ? (index < 10 ? VOICE_TEAL : VOICE_BLUE) : VOICE_WAVE)
          .animation({ duration: holding ? 90 : 80, curve: Curve.EaseOut })
      }, (index: number) => index.toString())
    }.height(voiceWaveHeight(this.voiceBody(), holding)).justifyContent(FlexAlign.Center)
      .alignItems(VerticalAlign.Center).hitTestBehavior(HitTestMode.None)
  }

  @Builder
  voiceEditButtons() {
    Button('⌫', { type: ButtonType.Normal }).layoutWeight(1).height(voiceFooterHeight(this.voiceBody()))
      .padding(0).fontSize(Math.min(18, voiceFooterHeight(this.voiceBody()) * 0.6)).fontColor('#FFFFFF').backgroundColor(ACTION_KEY).borderRadius(22)
      .focusable(false).enabled(this.voiceCanEdit()).accessibilityText('删除光标前的文字')
      .onClick(() => { if (this.voiceCanEdit()) inputSession.backspace(); })
    Button(this.enterLabel, { type: ButtonType.Normal }).layoutWeight(1).height(voiceFooterHeight(this.voiceBody()))
      .padding(0).fontSize(Math.min(14, voiceFooterHeight(this.voiceBody()) * 0.6)).fontColor('#FFFFFF').backgroundColor(ACTION_KEY).borderRadius(22)
      .focusable(false).enabled(this.voiceCanEdit()).accessibilityText(this.enterLabel)
      .onClick(() => { if (this.voiceCanEdit()) inputSession.enter(); })
  }

  private selectVoicePage(): void {
    // Navigation alone must not start the microphone or clear typed composition.
    this.invalidateKeyHold();
    this.utility = 9;
    this.expanded = false;
  }

  @Builder
  voiceStartPanel() {
    Column({ space: 0 }) {
      Column({ space: 4 }) {
        if (this.voiceBody() - voiceFooterHeight(this.voiceBody()) >= 44) {
          Text(this.preedit ? '请先确认当前拼音编码，再开始录音' : '点击说话')
            .height(18).fontSize(12).fontColor(MUTED).maxLines(1)
        }
        Button({ type: ButtonType.Normal }) {
          Text('开始说话').fontSize(Math.min(16, voiceControlHeight(this.voiceBody(), false) * 0.5)).fontColor(VOICE_ON_PRIMARY).maxLines(1)
        }.height(voiceControlHeight(this.voiceBody(), false)).width(Math.min(147, this.keyboardWidth))
          .padding(0).backgroundColor(VOICE_PRIMARY).borderRadius(30)
          .focusable(false).enabled(this.voiceCanStart())
          .accessibilityText('开始录音').onClick(() => { this.voice(); })
      }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center)
      Row({ space: 6 }) {
        this.voiceEditButtons()
        Button('返回键盘').layoutWeight(1).height(voiceFooterHeight(this.voiceBody()))
          .padding(0).fontSize(Math.min(13, (this.keyboardWidth - 12) / 12, voiceFooterHeight(this.voiceBody()) * 0.6))
          .fontColor(INK).backgroundColor(VOICE_SURFACE).borderRadius(22).focusable(false)
          .onClick(() => { this.utility = 0; })
      }.width('100%').height(voiceFooterHeight(this.voiceBody()))
    }.width('100%').layoutWeight(1)
  }

  private openTools(tab: number): void {
    if (this.utility === 1 && this.toolTab === tab) this.utility = 0;
    else { this.toolTab = tab; this.toolPosition = tab; this.utility = 1; this.expanded = false; }
  }

  private inputMode(chinese: boolean): void {
    this.invalidateKeyHold();
    if (this.chinese !== chinese) this.language();
    this.layer = 0; this.utility = 0; this.expanded = false;
  }

  @Builder
  toolbarButton(icon: Resource, description: string, action: () => void) {
    Button({ type: ButtonType.Normal }) {
      Image(icon).width(25).height(25).objectFit(ImageFit.Contain)
    }.height(HEADER_BODY_HEIGHT).layoutWeight(1)
      .backgroundColor(Color.Transparent).borderRadius(12).padding(0).pressMotion().focusable(false)
      .accessibilityText(description).onClick(() => { action(); })
  }

  private typingModeSelected(mode: number): boolean {
    if (this.utility === 9 || this.voicePhase !== 'idle' || this.voiceHolding) return mode === 0;
    return mode === (this.chinese ? 2 : 1);
  }

  private toolbarBrandWidth(): number {
    if (this.keyboardWidth < 300) return 34;
    const trailing = this.keyboardWidth >= 360 ? 44 + 104 + 8 : 44;
    return Math.min(88, this.keyboardWidth - modeControlWidth(this.keyboardWidth) - trailing);
  }

  // Android-style brand/status beside the existing Harmony mode selector.
  // User-customized shortcuts remain available in the tools page below.
  @Builder
  keyboardToolbar() {
    Row({ space: 0 }) {
      Button({ type: ButtonType.Normal }) {
        Row({ space: 3 }) {
          if (this.keyboardWidth < 300) {
            Image($r('app.media.openless_icon')).width(23).height(23).objectFit(ImageFit.Contain)
          } else {
            Text('OpenLess').fontSize(this.toolbarBrandWidth() < 68 ? 11 : 14)
              .fontWeight(FontWeight.Bold).fontColor(INK).maxLines(1)
          }
          Row() {}.width(6).height(6).borderRadius(3)
            .backgroundColor(this.fullAccess && this.connected ? STATUS_READY : STATUS_LOCAL)
            .hitTestBehavior(HitTestMode.None)
        }.width('100%').justifyContent(FlexAlign.Start).alignItems(VerticalAlign.Center)
      }.width(this.toolbarBrandWidth()).height(HEADER_BODY_HEIGHT).padding(0).borderRadius(10)
        .backgroundColor(Color.Transparent).pressMotion().focusable(false)
        .accessibilityText('OpenLess 工具与设置，' +
          (this.fullAccess && this.connected ? '完整体验，已连接' : !this.fullAccess ? this.securityStatus : '等待输入框'))
        .onClick(() => { this.openTools(0); })
      Blank().layoutWeight(1)
      if (this.keyboardWidth >= 360) {
        Button({ type: ButtonType.Normal }) {
          Row({ space: 4 }) {
            Text(this.fullAccess ? '语音润色' : '基础模式').fontSize(13).fontColor(INK)
            Image($r('app.media.ime_chevron_down')).width(12).height(12)
          }.justifyContent(FlexAlign.Center)
        }.width(104).height(34).padding(0).borderRadius(999).backgroundColor(KEY)
          .pressMotion().focusable(false).accessibilityText(this.fullAccess ? '选择语音输入的润色模式' : this.securityStatus)
          .onClick(() => {
            if (this.fullAccess) { this.utility = 6; this.expanded = false; }
            else this.openTools(0);
          })
        Blank().width(8)
      }
      // API 7 Stack/translate/animation; API 9 hitTestBehavior. One stable thumb.
      Stack({ alignContent: Alignment.Start }) {
        Row() {}.width(modeThumbWidth(modeControlWidth(this.keyboardWidth))).height(HEADER_BODY_HEIGHT - 6)
          .borderRadius(999).backgroundColor(FUNCTION_KEY)
          .translate({ x: modeThumbOffset(modeControlWidth(this.keyboardWidth), this.typingModeSelected(0) ? 0 : this.chinese ? 2 : 1) })
          .animation({ duration: 200, curve: Curve.EaseOut }).hitTestBehavior(HitTestMode.None)
        Row({ space: 0 }) {
        ForEach([0, 1, 2], (mode: number) => {
          Button({ type: ButtonType.Normal }) {
            if (mode === 0) {
              if (this.fullAccess) { Image($r('app.media.ime_microphone')).width(20).height(20) }
              else { Text('基础').fontSize(10).fontColor(MUTED) }
            } else {
              Text(mode === 1 ? 'EN' : '拼').fontSize(15)
                .fontWeight(this.typingModeSelected(mode) ? FontWeight.Bold : FontWeight.Medium)
                .fontColor(this.typingModeSelected(mode) ? INK : MUTED)
            }
          }.height(HEADER_BODY_HEIGHT - 6).layoutWeight(1).padding(0).borderRadius(999)
            .backgroundColor(Color.Transparent)
            .pressMotion().focusable(false)
            .accessibilityText(mode === 0 ? (this.fullAccess ? '语音输入页面' : this.securityStatus + '，语音不可用') : mode === 1 ? '英文输入' : '拼音输入')
            .accessibilitySelected(this.typingModeSelected(mode))
            .enabled(mode === 0 ?
              (this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && this.voicePhase === 'idle') :
              (this.connected && !this.pendingCommit && this.voicePhase === 'idle' && (mode === 1 || !this.password)))
            .onClick(() => {
              if (mode === 0) this.selectVoicePage();
              else this.inputMode(mode === 2);
            })
        }, (mode: number) => mode.toString())
        }.width('100%').height(HEADER_BODY_HEIGHT - 6)
      }.width(modeControlWidth(this.keyboardWidth)).height(HEADER_BODY_HEIGHT)
        .padding(3).borderRadius(999).backgroundColor(KEY)
      Blank().layoutWeight(1)
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(23).height(23)
      }.width(this.keyboardWidth >= 300 ? 44 : 34).height(HEADER_BODY_HEIGHT).padding(0).borderRadius(999)
        .backgroundColor(Color.Transparent).pressMotion().focusable(false)
        .accessibilityText('收起键盘').onClick(() => { inputSession.hide(); })
    }.width('100%').height(HEADER_BODY_HEIGHT)
  }

  @Builder
  toolbarShortcuts() {
    Row({ space: 4 }) {
      ForEach([0, 1, 2, 3], (slot: number) => {
        Button({ type: ButtonType.Normal }) {
          Image(this.shortcutIcon(this.toolbarActions[slot])).width(25).height(25).objectFit(ImageFit.Contain)
        }.height(HEADER_BODY_HEIGHT).layoutWeight(1).borderRadius(20).padding(0).backgroundColor(PANEL_ELEVATED)
          .pressMotion().focusable(false).accessibilityText(this.shortcutLabel(this.toolbarActions[slot]) + '，长按编辑')
          .enabled((this.toolbarActions[slot] !== 'voice' ||
            (this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && this.voicePhase === 'idle')) &&
            (this.toolbarActions[slot] !== 'settings' || this.fullAccess))
          .gesture(GestureGroup(GestureMode.Exclusive,
            LongPressGesture({ duration: 450 }).onAction(() => { this.shortcutSlot = slot; this.utility = 3; }),
            TapGesture().onAction(() => { this.runShortcut(this.toolbarActions[slot]); })))
      }, (slot: number) => slot.toString())
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(25).height(25)
      }.width(40).height(HEADER_BODY_HEIGHT).padding(0).borderRadius(20).backgroundColor(PANEL_ELEVATED)
        .pressMotion().focusable(false).accessibilityText('收起键盘').onClick(() => { inputSession.hide(); })
    }.width('100%').height(HEADER_BODY_HEIGHT).backgroundColor(PANEL_SURFACE).borderRadius(20)
  }

  private shortcutIcon(action: string): Resource {
    switch (action) {
      case 'emoji': return $r('app.media.ime_emoji');
      case 'voice': return $r('app.media.ime_microphone');
      case 'settings': return $r('app.media.ime_settings');
      case 'symbols': return $r('app.media.ime_symbols');
      case 'numbers': return $r('app.media.ime_number');
      case 'language': return $r('app.media.ime_language');
      case 'inputMethods': return $r('app.media.ime_switch');
      default: return $r('app.media.ime_keyboard');
    }
  }

  private shortcutLabel(action: string): string {
    switch (action) {
      case 'emoji': return '表情';
      case 'voice': return '语音输入';
      case 'settings': return '应用设置';
      case 'symbols': return '符号键盘';
      case 'numbers': return '数字键盘';
      case 'language': return '中英切换';
      case 'inputMethods': return '切换输入法';
      default: return '键盘模式';
    }
  }

  private runShortcut(action: string): void {
    switch (action) {
      case 'emoji': this.utility = 2; break;
      case 'voice': this.voice(); break;
      case 'settings': inputSession.settings(); break;
      case 'symbols': this.layer = 2; this.symbolPage = 0; this.utility = 0; break;
      case 'numbers': this.layer = 1; this.utility = 0; break;
      case 'language': this.language(); break;
      case 'inputMethods': this.inputMethods(); break;
      default: this.openTools(2); break;
    }
  }

  @Builder
  shortcutEditor() {
    Scroll() {
      Column({ space: 8 }) {
        Text('选择快捷位置').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          ForEach([0, 1, 2, 3], (slot: number) => {
            Button({ type: ButtonType.Normal }) {
              Column({ space: 4 }) {
                Image(this.shortcutIcon(this.toolbarActions[slot])).width(25).height(25)
                Text('位置 ' + (slot + 1).toString()).fontSize(12).fontColor(INK)
              }
            }.width(panelCellWidth(this.keyboardWidth, 4)).height(64).margin(3).panelAction()
              .backgroundColor(this.shortcutSlot === slot ? PANEL_SELECTED : PANEL_ELEVATED)
              .accessibilitySelected(this.shortcutSlot === slot)
              .pressMotion().focusable(false).onClick(() => { this.shortcutSlot = slot; })
          }, (slot: number) => slot.toString())
        }.width('100%').panelCard()
        Text('选择要放到第 ' + (this.shortcutSlot + 1).toString() + ' 个位置的功能').fontSize(12).fontColor(MUTED)
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          ForEach(['layout', 'emoji', 'voice', 'settings', 'symbols', 'numbers', 'language', 'inputMethods'], (action: string) => {
            this.menuTile(this.shortcutIcon(action), this.shortcutLabel(action), () => {
              inputSession.setToolbarAction(this.shortcutSlot, action); this.utility = 0;
            })
          }, (action: string) => action)
        }.width('100%')
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  shortcutEditorHeader() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(22).height(22).rotate({ angle: 90 })
      }.width(40).height(HEADER_BODY_HEIGHT).padding(0).borderRadius(20).backgroundColor(PANEL_ELEVATED).pressMotion().focusable(false)
        .accessibilityText('返回键盘').onClick(() => { this.utility = 0; })
      Text(this.utilityTitle()).layoutWeight(1).textAlign(TextAlign.Center).fontSize(14).fontWeight(FontWeight.Medium).fontColor(INK)
      Blank().width(40)
    }.width('100%').height(HEADER_BODY_HEIGHT)
  }

  private utilityTitle(): string {
    switch (this.utility) {
      case 4: return '词库与云候选';
      case 5: return '剪贴板';
      case 6: return '润色模式';
      case 7: return '字号与高度';
      case 8: return '常用语';
      case 10: return '编辑';
      default: return '编辑快捷入口';
    }
  }

  @Builder
  keyboardSettings() {
    Scroll() {
      Column({ space: 8 }) {
        Column({ space: 6 }) {
          Text('访问与隐私').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
          Text(this.securityStatus).fontSize(12).fontColor(MUTED)
          if (!this.fullAccess) {
            Text('本地输入可用。语音、系统剪贴板、联网和按键音需在系统设置中选择完整体验模式；应用不会代你开启。')
              .fontSize(12).fontColor(MUTED)
          }
          Button('打开应用设置').width('100%').height(44).panelAction().fontColor(INK)
            .pressMotion().focusable(false).enabled(this.fullAccess).onClick(() => { inputSession.settings(); })
        }.width('100%').panelCard()
        Column({ space: 8 }) {
          Text('云候选').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
          Button(this.cloudEnabled ? '云候选：开（Google）' : '云候选：关').width('100%').height(44).panelAction().fontColor(INK)
            .backgroundColor(this.cloudEnabled ? PANEL_SELECTED : PANEL_ELEVATED).accessibilitySelected(this.cloudEnabled)
            .pressMotion().focusable(false).enabled(this.fullAccess).onClick(() => { inputSession.toggleCloudCandidates(); })
          Text('开启后将当前拼音发送给 Google，密码框不查询').fontSize(12).fontColor(MUTED)
        }.width('100%').panelCard()
        Column({ space: 8 }) {
          Text('公共词库').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
          Button(this.dictionaryAuto ? '公共词库自动更新：开' : '公共词库自动更新：关').width('100%').height(44).panelAction().fontColor(INK)
            .backgroundColor(this.dictionaryAuto ? PANEL_SELECTED : PANEL_ELEVATED).accessibilitySelected(this.dictionaryAuto)
            .pressMotion().focusable(false).enabled(this.fullAccess).onClick(() => { inputSession.togglePublicDictionaryUpdates(); })
          Button(this.dictionaryStatus).width('100%').height(44).panelAction().fontColor(INK)
            .pressMotion().focusable(false).enabled(this.fullAccess).onClick(() => { inputSession.checkPublicDictionary(); })
          Text('公共词库每周检查；学习词仅保存在本机。按键音跟随媒体音量。').fontSize(12).fontColor(MUTED)
        }.width('100%').panelCard()
        Button('切换系统输入法').width('100%').height(44).panelAction().fontColor(INK)
          .pressMotion().focusable(false).onClick(() => { this.inputMethods(); })
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  private clipboardEditorAllowed(): boolean {
    return this.connected && this.editorVerified && !this.password && !this.pendingCommit &&
      !this.commitNeedsConfirmation && !this.writeInFlight && this.voicePhase === 'idle' && !this.voiceHolding;
  }

  @Builder
  clipboardEditorShortcuts() {
    Row({ space: 4 }) {
      Button('全选', { type: ButtonType.Normal }).height(36).layoutWeight(1).padding(0).fontSize(12).fontColor(INK)
        .backgroundColor(KEY).keySurface().pressMotion().focusable(false).enabled(this.clipboardEditorAllowed())
        .onClick(() => { if (this.clipboardEditorAllowed()) inputSession.selectAll(); })
      Button('复制', { type: ButtonType.Normal }).height(36).layoutWeight(1).padding(0).fontSize(12).fontColor(INK)
        .backgroundColor(KEY).keySurface().pressMotion().focusable(false).enabled(this.fullAccess && this.clipboardEditorAllowed())
        .onClick(() => { if (this.fullAccess && this.clipboardEditorAllowed()) inputSession.copySelection(); })
      Button('剪切', { type: ButtonType.Normal }).height(36).layoutWeight(1).padding(0).fontSize(12).fontColor(INK)
        .backgroundColor(KEY).keySurface().pressMotion().focusable(false).enabled(this.fullAccess && this.clipboardEditorAllowed())
        .onClick(() => { if (this.fullAccess && this.clipboardEditorAllowed()) inputSession.cutSelection(); })
      Button('光标编辑', { type: ButtonType.Normal }).height(36).layoutWeight(1.6).padding(0).fontSize(11).fontColor(INK)
        .backgroundColor(FUNCTION_KEY).keySurface().pressMotion().focusable(false).enabled(this.clipboardEditorAllowed())
        .onClick(() => { if (this.clipboardEditorAllowed()) this.utility = 10; })
    }.width('100%').height(36)
  }

  @Builder
  clipboardPanel() {
    // One scroller includes actions and empty state: no fixed toolbar can push
    // records outside the compact panel. The security component is unstyled.
    Scroll() {
      Column({ space: 8 }) {
        this.clipboardEditorShortcuts()
        Column({ space: 8 }) {
          Text('系统剪贴板').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
          if (!this.fullAccess) {
            Text(this.securityStatus + '：系统剪贴板不可用').fontSize(12).fontColor(MUTED)
          } else if (this.clipboardAutoRead) {
            Button('粘贴当前内容').width('100%').height(44).fontSize(14).fontColor(INK).panelAction().pressMotion().focusable(false)
              .enabled(this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
              .onClick(() => {
                if (this.fullAccess && this.clipboardAutoRead && this.connected && !this.pendingCommit &&
                  !this.commitNeedsConfirmation && !this.writeInFlight) inputSession.pasteClipboard();
              })
            Row({ space: 6 }) {
              Button('刷新').layoutWeight(1).height(44).fontSize(13).fontColor(INK).panelAction().pressMotion().focusable(false)
                .onClick(() => { inputSession.refreshClipboard(); })
              Button('剪贴板授权').layoutWeight(1).height(44).fontSize(Math.min(13, (this.keyboardWidth - 60) / 10)).fontColor(INK).panelAction().pressMotion().focusable(false)
                .onClick(() => { inputSession.authorizeClipboard(); })
            }.width('100%')
          } else {
            PasteButton({ icon: PasteIconStyle.LINES, text: PasteDescription.PASTE }).width(140).height(40)
              .enabled(this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
              .onClick((_event: ClickEvent, result: PasteButtonOnClickResult) => {
                if (result === PasteButtonOnClickResult.SUCCESS && this.fullAccess && !this.clipboardAutoRead &&
                  this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight) {
                  inputSession.pasteClipboard();
                }
              })
          }
          Text(this.clipboardStatus || '自动读取复制的文字，仅存本机；点击记录粘贴，私密输入不记录。')
            .fontSize(12).fontColor(MUTED).width('100%')
        }.width('100%').panelCard()
        Row({ space: 6 }) {
          Text('本地记录 ' + this.clipboardItems.length.toString() + '/30').layoutWeight(1).fontSize(12).fontColor(MUTED)
          Button('清空').height(40).fontSize(13).fontColor(INK).panelAction().pressMotion().focusable(false)
            .enabled(this.clipboardItems.length > 0).accessibilityText('清空本地剪贴板记录')
            .onClick(() => { inputSession.clearClipboardHistory(); })
        }.width('100%')
        if (this.clipboardItems.length === 0) {
          Column({ space: 8 }) {
            Text('暂无记录').fontSize(15).fontColor(INK)
            Text(this.clipboardAutoRead ? '复制文字后自动显示在这里；首次使用请授权读取剪贴板' : '暂无本地记录，自动收录待权限开放')
              .fontSize(12).fontColor(MUTED)
          }.width('100%').panelCard()
        } else {
          ForEach(this.clipboardItems, (item: ClipboardEntry) => {
            Column({ space: 6 }) {
              Button({ type: ButtonType.Normal }) {
                Text(item.text).fontSize(15).fontColor(INK).maxLines(3).textAlign(TextAlign.Start)
                  .textOverflow({ overflow: TextOverflow.Ellipsis }).width('100%')
              }.width('100%').height(76).padding(8).backgroundColor(Color.Transparent).pressMotion().focusable(false)
                .enabled(this.fullAccess && this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
                .onClick(() => {
                  if (this.fullAccess && this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight) {
                    inputSession.pasteClipboardItem(item.id);
                  }
                })
              Row({ space: 6 }) {
                this.clipboardAction($r('app.media.ime_pin'), item.pinned ? '取消固定' : '固定记录',
                  () => { inputSession.pinClipboardItem(item.id); }, item.pinned)
                this.clipboardAction($r('app.media.ime_clipboard'), '复制记录', () => { inputSession.copyClipboardItem(item.id); }, false, this.fullAccess)
                this.clipboardAction($r('app.media.ime_trash'), '删除记录', () => { inputSession.deleteClipboardItem(item.id); })
              }.width('100%').justifyContent(FlexAlign.End)
            }.width('100%').panelCard()
          }, (item: ClipboardEntry) => item.id + ':' + item.pinned + ':' + item.usedAt)
        }
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto).onAppear(() => { inputSession.refreshClipboard(); })
  }

  @Builder
  clipboardAction(icon: Resource, label: string, action: () => void, active: boolean = false, available: boolean = true) {
    Button({ type: ButtonType.Normal }) { Image(icon).width(20).height(20) }
      .width(40).height(40).padding(0).borderRadius(20).backgroundColor(active ? PANEL_SELECTED : PANEL_ELEVATED)
      .accessibilitySelected(active).pressMotion().focusable(false).enabled(available).accessibilityText(label).onClick(() => { action(); })
  }

  @Builder
  polishPanel() {
    Scroll() {
      Column({ space: 8 }) {
        Text('选择语音输入使用的润色模式').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
        Text('点击应用并返回键盘；当前模式以语音配置为准。').fontSize(12).fontColor(MUTED)
        Column({ space: 8 }) {
          this.polishOption('raw', '保留原文', '忠实保留说话内容')
          this.polishOption('light', '轻度润色', '改善标点与语句流畅度')
          this.polishOption('structured', '结构整理', '整理段落与表达层次')
          this.polishOption('formal', '正式表达', '适合工作与正式场合')
        }.width('100%').panelCard()
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  polishOption(mode: string, title: string, detail: string) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 4 }) {
        Text(title).fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
        Text(detail).fontSize(12).fontColor(MUTED).maxLines(1)
      }.width('100%').justifyContent(FlexAlign.Center)
    }.width('100%').height(64).panelAction().pressMotion().focusable(false)
      .accessibilityText(title + '，' + detail)
      .onClick(() => { inputSession.setPolishMode(mode); this.utility = 0; })
  }

  @Builder
  editorPanel() {
    Scroll() {
      Column({ space: 8 }) {
        Text('编辑当前输入框').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
        Text(this.fullAccess ? '光标、选区和剪贴板动作会发送给当前输入框。' : '基础模式可移动光标和选择文本；系统剪贴板动作需要完整体验模式。')
          .fontSize(12).fontColor(MUTED)
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          ForEach([
            ['↑', 1], ['↓', 2], ['←', 3], ['→', 4]
          ], (item: (string | number)[]) => {
            Button(item[0] as string).width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontSize(18).fontColor(INK)
              .pressMotion().focusable(false).enabled(this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
              .accessibilityText('向' + (item[0] as string) + '移动光标')
              .onClick(() => { inputSession.moveCursor(item[1] as number); })
          }, (item: (string | number)[]) => item[0] as string)
        }.width('100%').panelCard()
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          Button('全选').width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontColor(INK).pressMotion().focusable(false)
            .enabled(this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight).onClick(() => { inputSession.selectAll(); })
          Button('复制').width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontColor(INK).pressMotion().focusable(false)
            .enabled(this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight).onClick(() => { inputSession.copySelection(); })
          Button('剪切').width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontColor(INK).pressMotion().focusable(false)
            .enabled(this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight).onClick(() => { inputSession.cutSelection(); })
          Button('粘贴').width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontColor(INK).pressMotion().focusable(false)
            .enabled(this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight).onClick(() => { inputSession.pasteSelection(); })
        }.width('100%').panelCard()
        Text('扩展选区').fontSize(12).fontColor(MUTED)
        Row({ space: 6 }) {
          ForEach([
            ['扩展←', 3], ['扩展→', 4]
          ], (item: (string | number)[]) => {
            Button(item[0] as string).layoutWeight(1).height(44).panelAction().fontColor(INK)
              .pressMotion().focusable(false).enabled(this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
              .onClick(() => { inputSession.selectByMovement(item[1] as number); })
          }, (item: (string | number)[]) => item[0] as string)
        }.width('100%').panelCard()
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  fontPanel() {
    Scroll() {
      Column({ space: 8 }) {
        Column({ space: 8 }) {
          Text('字号预览').fontSize(12).fontColor(MUTED)
          Text('中英文 Aa').fontSize(this.keyFontSize).fontColor(INK)
          Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
            ForEach([20, 22, 24, 26], (size: number, index: number) => {
              Button(['小', '标准', '大', '特大'][index]).width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction()
                .fontColor(INK).backgroundColor(this.keyFontSize === size ? PANEL_SELECTED : PANEL_ELEVATED)
                .accessibilitySelected(this.keyFontSize === size).pressMotion().focusable(false)
                .onClick(() => { inputSession.setKeyFontSize(size); })
            }, (size: number) => size.toString())
          }.width('100%')
        }.width('100%').panelCard()
        Column({ space: 8 }) {
          Text('键盘高度 ' + this.keyboardPanelHeight.toString() + '（220–420）').fontSize(14).fontWeight(FontWeight.Medium).fontColor(INK)
          Row({ space: 6 }) {
            Button('−20').height(44).layoutWeight(1).fontColor(INK).panelAction()
              .focusable(false).pressMotion().enabled(this.keyboardPanelHeight > 220 && this.keyboardLayout !== 'floating' && this.keyboardLayout !== 'voice')
              .onClick(() => { panelLayout.resizePanel(-20); })
            Button('+20').height(44).layoutWeight(1).fontColor(INK).panelAction()
              .focusable(false).pressMotion().enabled(this.keyboardPanelHeight < 420 && this.keyboardLayout !== 'floating' && this.keyboardLayout !== 'voice')
              .onClick(() => { panelLayout.resizePanel(20); })
          }.width('100%')
          Button('恢复 ' + this.keyboardPanelDefaultHeight.toString()).height(44).width('100%').fontColor(INK).panelAction()
            .focusable(false).pressMotion().enabled(this.keyboardLayout !== 'floating' && this.keyboardLayout !== 'voice')
            .onClick(() => { panelLayout.resizePanel(this.keyboardPanelDefaultHeight - this.keyboardPanelHeight); })
          if (this.keyboardLayout === 'floating' || this.keyboardLayout === 'voice') {
            Text('固定键盘高度在普通、分离和单手布局中生效；悬浮布局保留独立尺寸。').fontSize(12).fontColor(MUTED)
          } else if (Math.abs(this.keyboardPanelActualHeight - this.keyboardPanelHeight) > 1) {
            Text('受当前屏幕空间限制，实际高度 ' + Math.round(this.keyboardPanelActualHeight).toString()).fontSize(12).fontColor(MUTED)
          }
        }.width('100%').panelCard()
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  phrasePanel() {
    Scroll() {
      Column({ space: 8 }) {
        Text('常用表达').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
        Text('点击写入当前输入框').fontSize(12).fontColor(MUTED)
        Column({ space: 8 }) {
          ForEach(['你好！', '谢谢！', '好的，收到。', '请稍等一下。', '稍后回复你。', '辛苦了！'], (phrase: string) => {
            Button(phrase).width('100%').height(44).fontColor(INK).panelAction().pressMotion().focusable(false)
              .enabled(this.connected && !this.pendingCommit).onClick(() => { inputSession.insert(phrase); this.utility = 0; })
          }, (phrase: string) => phrase)
        }.width('100%').panelCard()
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  pendingBar() {
    Row({ space: 8 }) {
      Button('已写入', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(Math.min(14, (this.keyboardWidth - 16) / 12))
        .fontColor(ACCENT).backgroundColor(PANEL_ELEVATED).borderRadius(20).padding(0).pressMotion().focusable(false)
        .accessibilityText('文字已出现在输入框，确认并继续输入，不重复写入')
        .onClick(() => { inputSession.acknowledgePendingCommit(); })
      Button('重试写入', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(Math.min(14, (this.keyboardWidth - 16) / 12))
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(20).padding(0).pressMotion().focusable(false)
        .enabled(!this.writeInFlight)
        .onClick(() => { inputSession.retryCommit(); })
      Button('取消待提交', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(Math.min(14, (this.keyboardWidth - 16) / 15))
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(20).padding(0).pressMotion().focusable(false)
        .onClick(() => { inputSession.cancelPendingCommit(); })
    }.height(HEADER_BODY_HEIGHT).width('100%')
  }

  private preeditActionsEnabled(): boolean {
    return this.connected && this.chinese && this.rimeReady && !this.password &&
      !!this.preedit && !this.pendingCommit && !this.commitNeedsConfirmation &&
      !this.writeInFlight && this.voicePhase === 'idle';
  }

  @Builder
  rawPreeditButton() {
    Button({ type: ButtonType.Normal }) {
      Text(this.preedit).fontSize(15).fontWeight(FontWeight.Bold).fontColor(ACCENT).maxLines(1)
        .width('100%').textAlign(TextAlign.Start).textOverflow({ overflow: TextOverflow.Ellipsis })
    }.width(rawPreeditWidth(this.keyboardWidth)).height(HEADER_BODY_HEIGHT)
      .padding({ left: 12, right: 12, top: 0, bottom: 0 }).backgroundColor(Color.Transparent)
      .pressMotion().focusable(false).enabled(this.preeditActionsEnabled())
      .accessibilityText('原样提交当前拼音编码：' + this.preedit)
      .onClick(() => { inputSession.commitRawPreedit(this.preedit); this.expanded = false; })
  }

  @Builder
  preeditBar() {
    Row({ space: 0 }) {
      this.rawPreeditButton()
      Button('×', { type: ButtonType.Normal }).width(42).height(HEADER_BODY_HEIGHT)
        .fontSize(14).fontColor(MUTED).padding(0).backgroundColor(Color.Transparent)
        .pressMotion().focusable(false).enabled(this.preeditActionsEnabled())
        .accessibilityText('清除当前拼音编码')
        .onClick(() => { inputSession.clearPreedit(this.preedit); this.expanded = false; })
    }.width('100%').height(HEADER_BODY_HEIGHT)
  }

  @Builder
  candidateBar() {
    Row({ space: 0 }) {
      Scroll(this.candidateScroller) {
        Row({ space: 2 }) {
          if (this.candidates.length === 0) {
            Text(this.fullAccess && !this.password ? '按住空格说话' : '本地输入')
              .fontSize(14).fontColor(MUTED).padding({ left: 12, right: 12 })
          }
          ForEach(this.candidates, (candidate: string, index: number) => {
            Button(candidate, { type: ButtonType.Normal }).height(CANDIDATE_HEIGHT).fontSize(21)
              .fontWeight(index === 0 ? FontWeight.Medium : FontWeight.Regular)
              .fontColor(index === 0 ? ACCENT : INK).backgroundColor(Color.Transparent)
              .padding({ left: 12, right: 12, top: 0, bottom: 0 }).pressMotion().focusable(false)
              .enabled(this.connected && !this.pendingCommit && !this.candidatesLoading && this.voicePhase === 'idle' && !this.voiceHolding && (!this.chinese || this.rimeReady))
              .onClick(() => { inputSession.selectCandidate(index, candidate); this.expanded = false; this.utility = 0; })
          }, (candidate: string, index: number) => index.toString() + ':' + candidate)
        }.justifyContent(FlexAlign.Start).height(CANDIDATE_HEIGHT)
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).layoutWeight(1).height(CANDIDATE_HEIGHT)
        .align(Alignment.Start).onReachEnd(() => { inputSession.loadMoreCandidates(); })
        .onScrollStop(() => { if (this.candidateScroller.isAtEnd()) inputSession.loadMoreCandidates(); })
      Button({ type: ButtonType.Normal }) {
        Image(this.expanded ? $r('app.media.ime_chevron_up') : $r('app.media.ime_chevron_down')).width(25).height(25)
      }.width(44).height(CANDIDATE_HEIGHT).padding(0).borderRadius(12)
        .backgroundColor(Color.Transparent).pressMotion().focusable(false)
        .enabled(this.candidates.length > 0 && this.voicePhase === 'idle' && !this.voiceHolding)
        .accessibilityText(this.expanded ? '收起候选词' : '展开候选词')
        .onClick(() => {
          this.expanded = !this.expanded; this.utility = 0;
          if (this.expanded) inputSession.loadMoreCandidates();
        })
    }.width('100%').height(CANDIDATE_HEIGHT)
  }

  @Builder
  keyRow(index: number) {
    Row({ space: this.keyGap() }) {
      if (index === 1 && this.layer === 0 && this.keyboardLayout !== 'split') { Blank().layoutWeight(0.5) }
      if (index === 2) {
        Button(this.layer === 2 ? (this.symbolPage === 0 ? '更多' : '常用') : this.capsLock ? '⇪' : '⇧', { type: ButtonType.Normal })
          .height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1 : 1.5).fontSize(Math.min(this.layer > 0 ? 15 : glyphFunctionSize(this.keyHeight), glyphFunctionSize(this.keyHeight)))
          .fontColor(this.uppercase && this.layer === 0 ? ACCENT : INK)
          .backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false).enabled(this.connected)
          .accessibilityText(this.layer > 0 ? '切换符号页' : '切换大写')
          .onClick(() => { this.shift(); })
          .gesture(LongPressGesture().onAction(() => {
            if (this.layer === 0) {
              if (this.chinese) inputSession.toggleLanguage();
              this.uppercase = true; this.capsLock = true;
            }
          }))
      }
      ForEach(this.row(index), (key: string, position: number) => {
        if (this.keyboardLayout === 'split' && position === (index === 2 ? 4 : 5)) { Blank().layoutWeight(2) }
        this.characterKey(key, this.hint(index, position), 'letter:' + index + ':' + position + ':' + key, 1, this.layer === 0)
      }, (key: string, position: number) => position.toString() + ':' + key)
      if (index === 1 && this.layer === 0 && this.keyboardLayout !== 'split') { Blank().layoutWeight(0.5) }
      if (index === 2) {
        Button('⌫', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1 : 1.5).fontSize(glyphFunctionSize(this.keyHeight))
          .fontColor('#FFFFFF').backgroundColor(ACTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).accessibilityText('删除光标前的文字')
          .onAreaChange((_oldValue: Area, newValue: Area) => {
            this.keyHold.setBounds('backspace:letters', this.areaSize(newValue.width), this.areaSize(newValue.height));
          })
          .onTouch((event: TouchEvent) => { this.handleKeyTouch('backspace:letters', event); })
          .onAccessibilityActionIntercept((action: AccessibilityAction) =>
            this.handleKeyAccessibilityAction('backspace:letters', action))
          .onClick(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.tapAllowed('backspace:letters')) inputSession.backspace();
          })
          .gesture(LongPressGesture({ repeat: true }).onAction(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.repeatAllowed('backspace:letters')) inputSession.backspace();
          }))
      }
    }.width('100%').height(this.keyHeight).justifyContent(FlexAlign.Center)
  }

  @Builder
  bottomKey(label: string, weight: number, action: () => void) {
    Button(label, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(weight)
      .fontSize(15).fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
      .onClick(() => { action(); })
  }

  @Builder
  punctuation(comma: boolean) {
    this.characterKey(comma ? (this.chinese ? '，' : ',') : (this.chinese ? '。' : '.'),
      comma ? (this.chinese ? '！' : '!') : (this.chinese ? '？' : '?'),
      comma ? 'comma' : 'period', this.keyboardLayout === 'split' ? 0.85 : 0.9, false, true)
  }

  @Builder
  spaceKey(weight: number, keyId: string) {
    Button({ type: ButtonType.Normal }) {
      if (this.keyboardLayout === 'split') {
        Column({ space: 0 }) {
          Text(this.voiceHolding ? '松开输入' : (this.fullAccess ? '语音' : '空格')).fontSize(10).fontColor(MUTED)
          Text('⎵').fontSize(28).fontColor(INK)
        }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      } else {
        Text(this.voiceHolding ? '松开输入' : (this.chinese ? '空格' : 'space'))
          .fontSize(Math.min(16, glyphFunctionSize(this.keyHeight))).fontWeight(FontWeight.Medium).fontColor(INK)
          .width('100%').height('100%').textAlign(TextAlign.Center)
      }
    }.height(this.keyHeight).layoutWeight(weight).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
      .accessibilityText(this.fullAccess && !this.password ? '空格，长按语音输入' : '空格')
      .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady))
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        this.keyHold.setBounds(keyId, this.areaSize(newValue.width), this.areaSize(newValue.height));
      })
      .onTouch((event: TouchEvent) => { this.handleKeyTouch(keyId, event); })
      .onAccessibilityActionIntercept((action: AccessibilityAction) =>
        this.handleKeyAccessibilityAction(keyId, action))
      .gesture(GestureGroup(GestureMode.Exclusive,
        LongPressGesture({ duration: 450, repeat: false })
          .onAction(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.isCancelled(keyId)) return;
            // 只有真正认领到本键 hold owner 才允许启动；认领失败则仅标记长按以拦补发 tap。
            if (!this.keyHold.claimHoldVoice(keyId)) {
              this.keyHold.markLongPress(keyId);
              return;
            }
            if (this.fullAccess && !this.password && this.voicePhase === 'idle') inputSession.startVoice(true);
            else this.keyHold.cancelHeld(keyId); // BASIC/密码/非空闲：释放 claim，不启动语音
          })
          .onActionEnd(() => {
            this.syncKeyHoldContext();
            this.applyHoldResult(keyId, this.keyHold.finishGesture(keyId));
          })
          .onActionCancel(() => {
            this.syncKeyHoldContext();
            this.applyHoldResult(keyId, this.keyHold.cancelGesture(keyId));
          }),
        TapGesture().onAction(() => {
          this.syncKeyHoldContext();
          if (this.keyHold.tapAllowed(keyId) && this.voicePhase === 'idle') inputSession.space();
        })
      ))
  }

  @Builder
  bottomRow() {
    Row({ space: this.keyGap() }) {
      if (this.keyboardLayout === 'split') {
        this.bottomKey(this.layer > 0 ? '返回' : '符号', 1.2,
          () => { this.layer = this.layer > 0 ? 0 : 2; this.symbolPage = 0; })
      } else {
        this.bottomKey(this.layer > 0 ? 'ABC' : '123', 1.3,
          () => { this.layer = this.layer > 0 ? 0 : 1; })
      }
      Button(this.chinese ? '中' : 'EN', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 0.95 : 1.1)
        .fontSize(14).fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
        .accessibilityText(this.chinese ? '当前中文，点击切换英文，长按切换输入法' : '当前英文，点击切换中文，长按切换输入法')
        .enabled(this.connected && !this.password && !this.pendingCommit).onClick(() => { this.language(); })
        .gesture(LongPressGesture().onAction(() => { this.inputMethods(); }))
      if (this.keyboardLayout === 'split') { this.bottomKey('◎', 0.8, () => { this.inputMethods(); }) }
      this.punctuation(true)
      if (this.keyboardLayout === 'split') {
        this.spaceKey(1.2, 'space:left')
        Blank().layoutWeight(2)
        this.spaceKey(1.2, 'space:right')
      } else { this.spaceKey(3.5, 'space:main') }
      this.punctuation(false)
      if (this.keyboardLayout === 'split') {
        this.bottomKey('☺', 0.8, () => { this.utility = this.utility === 2 ? 0 : 2; })
        this.bottomKey('123', 0.9, () => { this.layer = this.layer === 1 ? 0 : 1; })
      }
      Button(this.enterLabel, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1.25 : 1.8)
        .fontSize(Math.min(16, glyphFunctionSize(this.keyHeight))).fontColor('#FFFFFF')
        .backgroundColor(ACTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
        .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { inputSession.enter(); })
    }.width('100%').height(this.keyHeight)
  }

  @Builder
  digitRow() {
    Row({ space: this.keyGap() }) {
      ForEach(['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'], (digit: string, index: number) => {
        if (this.keyboardLayout === 'split' && index === 5) { Blank().layoutWeight(2) }
        this.characterKey(digit, digitSymbol(digit, this.chinese), 'digit:' + digit, 1, false)
      }, (digit: string) => digit)
    }.height(this.keyHeight).width('100%')
  }

  @Builder
  layoutOptions() {
    Column({ space: 0 }) {
      Row() {
        ForEach([0, 1, 2, 3, 4].slice(0, this.menuSplit(5)), (index: number) => { this.layoutTool(index) }, (index: number) => index.toString())
      }
      if (this.menuSplit(5) < 5) {
        Row() { ForEach([0, 1, 2, 3, 4].slice(this.menuSplit(5)), (index: number) => { this.layoutTool(index) }, (index: number) => index.toString()) }
      }
    }.width('100%').padding({ top: 4, bottom: 4 }).backgroundColor(PANEL_SURFACE).borderRadius(16)
  }

  @Builder
  layoutTool(index: number) {
    if (index === 0) { this.menuTile($r('app.media.ime_split'), '拇指模式', () => { this.selectLayout('split'); }) }
    else if (index === 1) { this.menuTile($r('app.media.ime_standard'), '自动适配', () => { this.selectLayout('standard'); }) }
    else if (index === 2) { this.menuTile($r('app.media.ime_floating'), '悬浮模式', () => { this.selectLayout('floating'); }) }
    else if (index === 3) { this.menuTile($r('app.media.ime_onehand'), '单手模式', () => { this.selectLayout('onehand'); }) }
    else {
      // Keep the explicit FULL gate, and disable its surface for every unsafe start state.
      Column() {
        this.menuTile($r('app.media.ime_microphone'), '悬浮语音', () => { this.floatingVoice(); }, this.fullAccess)
      }.enabled(this.voiceCanStart())
    }
  }

  private menuSplit(count: number): number {
    return count * (this.menuTileSize() + 8) <= this.keyboardWidth ? count : Math.ceil(count / 2);
  }

  /** 悬浮语音键盘：缩成小窗并直接开麦，说完自动回关注入。 */
  private floatingVoice(): void {
    if (!this.voiceCanStart()) return;
    this.layer = 0;
    this.expanded = false;
    this.utility = 0;
    panelLayout.select('voice');
    inputSession.startVoice();
  }

  private selectLayout(mode: string): void {
    this.invalidateKeyHold();
    this.layer = 0; this.expanded = false; this.utility = 0; panelLayout.select(mode);
  }

  private menuTileSize(): number {
    return panelTileSize(this.keyboardWidth);
  }

  private menuTileSelected(label: string): boolean {
    return (label === '拇指模式' && this.keyboardLayout === 'split') ||
      (label === '自动适配' && this.keyboardLayout === 'standard') ||
      (label === '悬浮模式' && this.keyboardLayout === 'floating') ||
      (label === '单手模式' && this.keyboardLayout === 'onehand') ||
      (label === '悬浮语音' && this.keyboardLayout === 'voice') ||
      (label === '按键音' && this.keySound) || (label === '上滑输入' && this.swipeSymbols);
  }

  @Builder
  menuTile(icon: Resource, label: string, action: () => void, available: boolean = true, note: string = '') {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 2 }) {
        Image(icon).width(Math.min(25, this.menuTileSize() * 0.32)).height(Math.min(25, this.menuTileSize() * 0.32)).objectFit(ImageFit.Contain)
        Text(label).fontSize(Math.min(13, (this.menuTileSize() - 8) / label.length)).fontColor(INK).maxLines(1)
        if (note) {
          Text(label === '上滑输入' ? (this.swipeSymbols ? '已开启' : '已关闭') :
            label === '按键音' ? (this.keySound ? '已开启' : '已关闭') : note).fontSize(Math.min(10, this.menuTileSize() * 0.18)).fontColor(MUTED).maxLines(1)
        }
      }.width('100%').height('100%').justifyContent(FlexAlign.Center)
    }.width(this.menuTileSize()).height(this.menuTileSize()).margin(4).padding(4)
      .backgroundColor(this.menuTileSelected(label) ? PANEL_SELECTED : PANEL_ELEVATED).borderRadius(16)
      .pressMotion().focusable(false).enabled(available).accessibilitySelected(this.menuTileSelected(label))
      .shadow({ radius: 0.5, color: KEY_SHADOW, offsetX: 0, offsetY: 1 })
      .accessibilityText(label).onClick(() => { action(); })
  }

  @Builder
  commonTool(index: number) {
    if (index === 0) { this.menuTile($r('app.media.ime_settings'), '设置', () => { inputSession.settings(); }, this.fullAccess) }
    else if (index === 1) { this.menuTile($r('app.media.ime_clipboard'), '剪贴板', () => { this.utility = 5; }) }
    else if (index === 2) { this.menuTile($r('app.media.ime_polish'), '润色模式', () => { this.utility = 6; }) }
    else if (index === 3) { this.menuTile($r('app.media.ime_font'), '字号与高度', () => { this.utility = 7; }) }
    else if (index === 4) { this.menuTile($r('app.media.ime_sound'), '按键音', () => { inputSession.toggleKeyOption('keySound'); }, this.fullAccess, '状态') }
    else if (index === 5) { this.menuTile($r('app.media.ime_tools'), '定制工具栏', () => { this.shortcutSlot = 0; this.utility = 3; }) }
    else if (index === 6) { this.menuTile($r('app.media.ime_phrase'), '常用语', () => { this.utility = 8; }) }
    else if (index === 7) { this.menuTile($r('app.media.ime_emoji'), '表情', () => { this.utility = 2; }) }
    else if (index === 8) { this.menuTile($r('app.media.ime_swipe'), '上滑输入', () => { inputSession.toggleKeyOption('swipeSymbols'); }, true, '状态') }
    else { this.menuTile($r('app.media.ime_tools'), '编辑', () => { this.utility = 10; }, this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation) }
  }

  @Builder
  commonTools() {
    // Natural-height wrapping grid; toolPage owns the single vertical scroller.
    Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
      ForEach([0, 1, 2, 3, 4, 5, 6, 7, 8, 9], (index: number) => { this.commonTool(index) }, (index: number) => index.toString())
    }.width('100%').backgroundColor(PANEL_SURFACE).borderRadius(16)
  }

  @Builder
  inputTool(index: number) {
    if (index === 0) { this.menuTile($r('app.media.ime_keyboard'), '26键拼音', () => { this.inputMode(true); }, this.connected && !this.password && !this.pendingCommit) }
    else if (index === 1) { this.menuTile($r('app.media.ime_language'), '英文输入', () => { this.inputMode(false); }, this.connected && !this.pendingCommit) }
    else if (index === 2) { this.menuTile($r('app.media.ime_microphone'), '语音输入', () => { this.selectVoicePage(); }, this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && this.voicePhase === 'idle') }
    else if (index === 3) { this.menuTile($r('app.media.ime_symbols'), '符号键盘', () => { this.layer = 2; this.symbolPage = 0; this.utility = 0; }) }
    else { this.menuTile($r('app.media.ime_number'), '数字键盘', () => { this.layer = 1; this.utility = 0; }) }
  }

  @Builder
  floatingHandle() {
    Row({ space: 4 }) {
      Button('−').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(12).accessibilityText('缩小悬浮键盘')
        .onClick(() => { panelLayout.resize(-0.1); })
      Row() { Text('━━━━').fontSize(16).fontColor(MUTED) }
        .height(24).layoutWeight(5).justifyContent(FlexAlign.Center).backgroundColor(PANEL_SURFACE).borderRadius(12).accessibilityText('拖动悬浮键盘')
        .gesture(PanGesture().onActionStart(() => { panelLayout.beginMove(); })
          .onActionUpdate((event: GestureEvent) => { panelLayout.drag(event.offsetX, event.offsetY); })
          .onActionEnd(() => { panelLayout.endMove(); })
          .onActionCancel(() => { panelLayout.endMove(); }))
      Button('+').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(12).accessibilityText('放大悬浮键盘')
        .onClick(() => { panelLayout.resize(0.1); })
      Button('↙').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(12).accessibilityText('恢复固定键盘')
        .onClick(() => { panelLayout.select('standard'); })
    }.height(24).width('100%').backgroundColor(PANEL_SURFACE).borderRadius(12)
  }

  @Builder
  numberPad() {
    Row({ space: 6 }) {
      Column({ space: 6 }) {
        ForEach(['+', '-', '×', '÷'], (value: string) => {
          Button(value, { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
            .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert(value); })
        }, (value: string) => value)
      }.layoutWeight(1)
      Column({ space: 6 }) {
        ForEach([['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9']], (row: string[], index: number) => {
          Row({ space: 6 }) {
            ForEach(row, (value: string) => {
              Button(value, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
                .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
                .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert(value); })
            }, (value: string) => value)
          }.width('100%').height(this.keyHeight)
        }, (row: string[], index: number) => index.toString())
        Row({ space: 6 }) {
          Button('返回', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(14)
            .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
            .onClick(() => { this.layer = 0; })
          Button('0', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
            .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert('0'); })
          Button('00', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
            .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert('00'); })
        }.height(this.keyHeight).width('100%')
      }.layoutWeight(3.6)
      Column({ space: 6 }) {
        Button('⌫', { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(glyphFunctionSize(this.keyHeight))
          .fontColor('#FFFFFF').backgroundColor(ACTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).accessibilityText('删除光标前的文字')
          .onAreaChange((_oldValue: Area, newValue: Area) => {
            this.keyHold.setBounds('backspace:numpad', this.areaSize(newValue.width), this.areaSize(newValue.height));
          })
          .onTouch((event: TouchEvent) => { this.handleKeyTouch('backspace:numpad', event); })
          .onAccessibilityActionIntercept((action: AccessibilityAction) =>
            this.handleKeyAccessibilityAction('backspace:numpad', action))
          .onClick(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.tapAllowed('backspace:numpad')) inputSession.backspace();
          })
          .gesture(LongPressGesture({ repeat: true }).onAction(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.repeatAllowed('backspace:numpad')) inputSession.backspace();
          }))
        Button('.', { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
          .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert('.'); })
        Button(this.enterLabel, { type: ButtonType.Normal }).height(this.keyHeight * 2 + 6).width('100%').fontSize(Math.min(17, glyphFunctionSize(this.keyHeight)))
          .fontColor('#FFFFFF').backgroundColor(ACTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { inputSession.enter(); })
      }.layoutWeight(1.2)
    }.width('100%').layoutWeight(1).alignItems(VerticalAlign.Center)
  }

  @Builder
  expandedCandidates() {
    Column({ space: 8 }) {
      Grid(this.expandedScroller) {
        ForEach(this.candidates, (candidate: string, index: number) => {
          GridItem() {
            Button({ type: ButtonType.Normal }) {
              Text(candidate).fontSize(20).fontColor(INK)
                .fontWeight(index === 0 ? FontWeight.Medium : FontWeight.Regular).maxLines(2)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }.height(54).width('100%').backgroundColor(index === 0 ? PANEL_SELECTED : PANEL_ELEVATED).borderRadius(16)
              .shadow({ radius: 0.5, color: KEY_SHADOW, offsetX: 0, offsetY: 1 })
              .padding({ left: 8, right: 8 }).pressMotion().focusable(false).accessibilityText(candidate)
              .enabled(this.connected && !this.pendingCommit && !this.candidatesLoading && this.voicePhase === 'idle' && !this.voiceHolding && (!this.chinese || this.rimeReady))
              .onClick(() => { inputSession.selectCandidate(index, candidate); this.expanded = false; this.utility = 0; })
          }
        }, (candidate: string, index: number) => index.toString() + ':' + candidate)
      }.columnsTemplate('1fr '.repeat(Math.max(2, Math.min(6, Math.floor(this.keyboardWidth / 152)))).trim())
        .columnsGap(6).rowsGap(6).width('100%').layoutWeight(1).scrollBar(BarState.Auto)
        .onReachEnd(() => { inputSession.loadMoreCandidates(); })
        .onScrollStop(() => { if (this.expandedScroller.isAtEnd()) inputSession.loadMoreCandidates(); })
      Text(this.candidatesLoading ? '正在加载候选…' : this.hasNext ? '向上滑动查看更多候选' : '全部候选已显示')
        .fontSize(12).fontColor(MUTED).height(18)
    }.width('100%').layoutWeight(1).backgroundColor(PANEL_SURFACE).borderRadius(16)
  }

  @Builder
  toolTabs() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(22).height(22).rotate({ angle: 90 })
      }.width(40).height(HEADER_BODY_HEIGHT).borderRadius(20).padding(0)
        .backgroundColor(PANEL_ELEVATED).pressMotion().focusable(false).accessibilityText('返回键盘')
        .onClick(() => { this.utility = 0; })
      Blank().layoutWeight(1)
      Stack({ alignContent: Alignment.Start }) {
        Row() {}.width(this.toolTabWidth()).height(34).backgroundColor(PANEL_SELECTED).borderRadius(20)
          .translate({ x: this.toolPosition * this.toolTabWidth() }).hitTestBehavior(HitTestMode.None)
        Row({ space: 0 }) {
          ForEach(this.keyboardWidth < 300 ? ['常用', '输入', '布局'] : ['常用功能', '输入方式', '键盘模式'], (label: string, index: number) => {
            Button(label, { type: ButtonType.Normal }).height(34).width(this.toolTabWidth())
              .fontSize(Math.min(14, this.toolTabWidth() / label.length))
              .fontWeight(this.toolTab === index ? FontWeight.Medium : FontWeight.Regular)
              .fontColor(this.toolTab === index ? INK : MUTED).backgroundColor(Color.Transparent)
              .borderRadius(20).padding(0).pressMotion().focusable(false).accessibilitySelected(this.toolTab === index)
              .accessibilityText(['常用功能', '输入方式', '键盘模式'][index]).onClick(() => { this.toolSwiper.changeIndex(index, true); })
          }, (label: string) => label)
        }
      }.width(this.toolTabWidth() * 3 + 16).height(HEADER_BODY_HEIGHT).padding({ left: 8, right: 8 })
        .backgroundColor(PANEL_SURFACE).borderRadius(22)
      Blank().layoutWeight(1)
      Blank().width(40)
    }.width('100%').height(HEADER_BODY_HEIGHT)
  }

  private toolTabWidth(): number {
    return panelTabWidth(this.keyboardWidth);
  }

  @Builder
  toolPage(tab: number) {
    Column({ space: 8 }) {
      Scroll() {
        Column({ space: 10 }) {
          if (tab === 0) {
            this.toolbarShortcuts()
            this.commonTools()
          } else if (tab === 1) {
            Column({ space: 0 }) {
              Row() {
                ForEach([0, 1, 2, 3, 4].slice(0, this.menuSplit(5)), (index: number) => { this.inputTool(index) }, (index: number) => index.toString())
              }
              if (this.menuSplit(5) < 5) {
                Row() { ForEach([0, 1, 2, 3, 4].slice(this.menuSplit(5)), (index: number) => { this.inputTool(index) }, (index: number) => index.toString()) }
              }
              Button('词库与云候选').width('100%').height(44).panelAction().fontColor(INK)
                .pressMotion().focusable(false).onClick(() => { this.utility = 4; })
            }.width('100%')
          } else {
            this.layoutOptions()
          }
        }.width('100%').padding({ top: 4, bottom: 8 })
      }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
        .backgroundColor(PANEL_SURFACE).borderRadius(16)
    }.width('100%').layoutWeight(1)
  }

  @Builder
  tools() {
    Swiper(this.toolSwiper) {
      this.toolPage(0)
      this.toolPage(1)
      this.toolPage(2)
    }.width('100%').layoutWeight(1).backgroundColor(PANEL_SURFACE).borderRadius(16)
      .index(this.toolTab).indicator(false).loop(false)
      .duration(220).curve(Curve.EaseOut).onChange((index: number) => { this.toolTab = index; })
      .onContentDidScroll((_selected: number, index: number, position: number, _length: number) => {
        this.toolPosition = Math.max(0, Math.min(2, index - position));
      })
      .onAnimationEnd((index: number) => { this.toolPosition = index; })
  }

  @Builder
  emoji() {
    Column({ space: 0 }) {
      Scroll() {
        Column({ space: 8 }) {
          Text('表情').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
          Text('点击表情写入当前输入框').fontSize(12).fontColor(MUTED)
          Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
            ForEach(['😀', '😄', '😊', '🥰', '😍', '😎', '🤔', '😂', '🥹', '😭', '😅', '😴', '👍', '👏', '🙏', '💪', '❤️', '🎉', '🌹', '✨', '✅', '💡', '☀️', '🎂'], (value: string) => {
              Button(value, { type: ButtonType.Normal }).width(panelCellWidth(this.keyboardWidth, 6)).height(48).margin(3).fontSize(27)
                .panelAction().pressMotion().focusable(false).enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady))
                .onClick(() => { inputSession.insert(value); })
            }, (value: string) => value)
          }.width('100%').panelCard()
        }.width('100%').padding({ top: 4, bottom: 8 })
      }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
      Row({ space: 6 }) {
        Button('⌫').layoutWeight(1).height(voiceFooterHeight(this.voiceBody())).padding(0)
          .fontSize(Math.min(18, voiceFooterHeight(this.voiceBody()) * 0.6)).fontColor('#FFFFFF').backgroundColor(ACTION_KEY).borderRadius(22)
          .focusable(false).enabled(this.localPanelEditing()).accessibilityText('删除光标前的文字')
          .onClick(() => { if (this.localPanelEditing()) inputSession.backspace(); })
        Button(this.enterLabel, { type: ButtonType.Normal }).layoutWeight(1).height(voiceFooterHeight(this.voiceBody())).padding(0)
          .fontSize(Math.min(13, voiceFooterHeight(this.voiceBody()) * 0.6)).fontColor('#FFFFFF').backgroundColor(ACTION_KEY).borderRadius(22)
          .focusable(false).enabled(this.localPanelEditing()).accessibilityText(this.enterLabel)
          .onClick(() => { if (this.localPanelEditing()) inputSession.enter(); })
        Button('返回键盘').layoutWeight(1.6).height(voiceFooterHeight(this.voiceBody())).padding(0)
          .fontSize(Math.min(14, (this.keyboardWidth - 12) / 10, voiceFooterHeight(this.voiceBody()) * 0.6)).fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(22)
          .focusable(false).onClick(() => { this.utility = 0; })
      }.width('100%').height(voiceFooterHeight(this.voiceBody()))
    }.width('100%').layoutWeight(1)
  }

  @Builder
  voicePanel() {
    Column({ space: 0 }) {
      if (this.voicePhase === 'review' || this.voicePhase === 'inserting') {
        Scroll() { Text(this.voiceText).fontSize(22).fontColor(INK).width('100%') }
          .width('100%').layoutWeight(1)
        Row({ space: 6 }) {
          Button('重新输入').layoutWeight(1).height(voiceFooterHeight(this.voiceBody())).padding(0)
            .focusable(false).enabled(this.voicePhase === 'review').fontSize(Math.min(14, voiceFooterHeight(this.voiceBody()) * 0.6))
            .fontColor(INK).backgroundColor(VOICE_SURFACE).onClick(() => { inputSession.cancelVoice(); })
          // Preserve FULL/review, with additional editor/write guards on its parent.
          Column() {
            Button(this.voicePhase === 'inserting' ? '正在写入' : '确认写入').width('100%')
              .height(voiceFooterHeight(this.voiceBody())).padding(0).focusable(false)
              .fontSize(Math.min(14, voiceFooterHeight(this.voiceBody()) * 0.6))
              .enabled(this.fullAccess && this.voicePhase === 'review').fontColor('#FFFFFF').backgroundColor(ACCENT)
              .onClick(() => { if (this.voiceCanConfirm()) inputSession.confirmVoice(); })
          }.layoutWeight(1).enabled(this.voiceCanConfirm())
        }.width('100%').height(voiceFooterHeight(this.voiceBody()))
      } else {
        Column({ space: 4 }) {
          if (this.voiceBody() - voiceFooterHeight(this.voiceBody()) >= 44) {
            Text(this.voicePhase === 'recording' ? '正在听你说，再次点击结束' : this.voicePhase === 'processing' ? '正在识别…' : '正在准备…')
              .height(18).fontSize(12).fontColor(MUTED).maxLines(1)
          }
          if (this.voicePhase === 'recording') {
            Stack({ alignContent: Alignment.Center }) {
              // Keep the accessible stop action; decoration draws over its legend.
              Button('说完了').width(voiceControlHeight(this.voiceBody(), true)).height(voiceControlHeight(this.voiceBody(), true))
                .padding(0).focusable(false).fontColor(Color.Transparent).backgroundColor(VOICE_RECORDING).borderRadius(48)
                .accessibilityText('说完了，结束录音').onClick(() => { inputSession.stopVoice(); })
              this.voiceWaveform(false)
            }.width(voiceControlHeight(this.voiceBody(), true)).height(voiceControlHeight(this.voiceBody(), true))
          } else {
            Column() {
              Text(this.voicePhase === 'processing' ? '正在识别…' : '正在准备…')
                .fontSize(Math.min(13, voiceControlHeight(this.voiceBody(), false) * 0.5)).fontColor(VOICE_ON_PRIMARY).maxLines(1)
            }.width(Math.min(147, this.keyboardWidth)).height(voiceControlHeight(this.voiceBody(), false))
              .justifyContent(FlexAlign.Center).backgroundColor(VOICE_PRIMARY).borderRadius(30)
          }
        }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center)
      }
      Row({ space: 6 }) {
        this.voiceEditButtons()
        Button('返回键盘').layoutWeight(1).height(voiceFooterHeight(this.voiceBody())).padding(0)
          .focusable(false).fontSize(Math.min(13, (this.keyboardWidth - 12) / 12, voiceFooterHeight(this.voiceBody()) * 0.6))
          .fontColor(INK).backgroundColor(VOICE_SURFACE).borderRadius(22)
          .onClick(() => { inputSession.cancelVoice(); this.utility = 0; })
      }.width('100%').height(voiceFooterHeight(this.voiceBody()))
    }.width('100%').layoutWeight(1)
  }

  private voiceCanConfirm(): boolean {
    return this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit &&
      !this.writeInFlight && !this.commitNeedsConfirmation && !this.preedit && this.voicePhase === 'review';
  }

  @Builder
  spaceVoiceFeedback() {
    // Visual only: no handlers, owner changes, or selectable action areas.
    // The original keyboard subtree stays mounted underneath until terminal Up.
    Column({ space: 4 }) {
      if (this.voicePhase === 'recording' && this.voiceBody() >= 44) { this.voiceWaveform(true) }
      if (this.voiceBody() >= 40) {
        Text(this.voicePhase === 'recording' ? '正在听你说' : '正在准备麦克风…')
          .height(18).fontSize(15).fontColor(INK).maxLines(1)
      }
      Text('松开输入，移出空格取消').height(Math.min(18, this.voiceBody()))
        .fontSize(Math.min(13, this.voiceBody() * 0.6)).fontColor(MUTED).maxLines(1)
    }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      .backgroundColor(VOICE_SURFACE).hitTestBehavior(HitTestMode.None)
  }

  private onHeaderNoticeChanged(): void { this.dismissedHeaderNotice = ''; }

  private headerNoticeIdentity(): string {
    return inputSession.bindingVersion().toString() + ':' + this.status + ':' + this.symbolFeedback +
      ':' + this.rimeReady + ':' + this.securityMode + ':' + this.preedit;
  }

  private headerHintVisible(): boolean {
    if (this.previewId !== '') return true;
    if (this.dismissedHeaderNotice === this.headerNoticeIdentity()) return false;
    return this.symbolFeedback !== '' ||
      (this.voicePhase === 'idle' && this.status !== '可输入' && this.status !== 'Rime 拼音' && this.status !== '等待输入框') ||
      (this.connected && this.chinese && !this.rimeReady);
  }

  private headerHint(): string {
    if (this.previewId) return (this.previewArmed ? '松开输入「' : '松开取消「') + this.previewSymbol + '」';
    if (this.symbolFeedback) return this.symbolFeedback;
    if (this.status !== '可输入' && this.status !== 'Rime 拼音' && this.status !== '等待输入框') return this.status;
    if (this.preedit) return this.preedit;
    // 安全模式提示只在正常状态出现：不覆盖 pinyin preedit/preview/符号反馈，也不掩盖错误 status。
    if (!this.fullAccess && (this.status === '可输入' || this.status === 'Rime 拼音' || this.status === '等待输入框')) {
      return this.securityStatus;
    }
    if (this.connected && this.chinese && !this.rimeReady && this.status === '可输入') return '正在准备中文输入…';
    // Idle chrome stays quiet; symbol hints are already shown on the keys.
    if (this.status === '可输入' || this.status === 'Rime 拼音') return '';
    return this.status;
  }

  @Builder
  headerNotice() {
    Row({ space: 4 }) {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_tools')).width(22).height(22)
      }.width(40).height(HEADER_BODY_HEIGHT).padding(0).backgroundColor(PANEL_ELEVATED).borderRadius(20)
        .pressMotion().focusable(false).accessibilityText('输入法工具')
        .onClick(() => { this.openTools(0); })
      Text(this.headerHint()).fontSize(12).fontColor(MUTED).maxLines(2)
        .textOverflow({ overflow: TextOverflow.Ellipsis }).layoutWeight(1)
      if (!this.previewId) {
        Button('×', { type: ButtonType.Normal }).width(40).height(HEADER_BODY_HEIGHT)
          .fontSize(22).fontColor(MUTED).padding(0).backgroundColor(PANEL_ELEVATED).borderRadius(20)
          .pressMotion().focusable(false).accessibilityText('关闭提示，返回键盘工具栏')
          .onClick(() => { this.dismissedHeaderNotice = this.headerNoticeIdentity(); })
      }
    }.height(HEADER_BODY_HEIGHT).width('100%')
  }

  /** Capsule shown in the floating voice layout: mic, level, live text, back to keyboard. */
  @Builder
  voiceCapsule() {
    Column({ space: capsuleRowGap(this.keyboardPanelActualHeight) }) {
      Row({ space: 6 }) {
        Stack({ alignContent: Alignment.Center }) {
          Button(this.voicePhase === 'recording' ? '结束' : '说话', { type: ButtonType.Normal })
            .width(capsuleControlHeight(this.keyboardPanelActualHeight)).height(capsuleControlHeight(this.keyboardPanelActualHeight))
            .padding(0).borderRadius(28).fontSize(Math.min(12, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4))
            .fontColor(this.voicePhase === 'recording' ? Color.Transparent : VOICE_ON_PRIMARY)
            .backgroundColor(this.voicePhase === 'recording' ? VOICE_RECORDING : VOICE_PRIMARY)
            .focusable(false).enabled(this.fullAccess)
            .accessibilityText(this.voicePhase === 'recording' ? '结束录音' : '开始录音')
            .onClick(() => {
              if (!this.fullAccess) return;
              if (this.voicePhase === 'idle' && this.voiceCanStart()) inputSession.startVoice();
              else if (this.voicePhase === 'recording') inputSession.stopVoice();
            })
          if (this.voicePhase === 'recording') { this.capsuleWaveform() }
        }.width(capsuleControlHeight(this.keyboardPanelActualHeight)).height(capsuleControlHeight(this.keyboardPanelActualHeight))
        Column({ space: Math.min(4, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.1) }) {
          Text(this.voicePhase === 'recording' ? '正在听你说' :
            this.voicePhase === 'processing' ? '正在识别…' :
              this.voicePhase === 'review' ? '确认写入' : this.voicePhase === 'starting' ? '正在准备…' : '点击说话')
            .height(capsuleControlHeight(this.keyboardPanelActualHeight) * 0.45)
            .fontSize(Math.min(14, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.35)).fontColor(INK).maxLines(1)
          Text(this.voiceText.length > 0 ? this.voiceText : (this.voicePhase === 'recording' ? '再次点击结束' : '悬浮语音'))
            .height(capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4)
            .fontSize(Math.min(12, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.28)).fontColor(MUTED).maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }.height(capsuleControlHeight(this.keyboardPanelActualHeight)).justifyContent(FlexAlign.Center)
          .alignItems(HorizontalAlign.Start).layoutWeight(1)
        Button('键盘').focusable(false).width(48).height(Math.min(40, capsuleControlHeight(this.keyboardPanelActualHeight)))
          .fontSize(Math.min(12, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4)).fontColor(INK).panelAction()
          .onClick(() => { this.selectLayout('standard'); })
      }.width('100%')
      if (this.voicePhase === 'review' || this.voicePhase === 'inserting') {
        Row({ space: 6 }) {
          Button('重新输入').focusable(false).layoutWeight(1).height(capsuleReviewHeight(this.keyboardPanelActualHeight))
            .fontSize(Math.min(13, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4)).fontColor(INK).panelAction().enabled(this.voicePhase === 'review')
            .onClick(() => { inputSession.cancelVoice(); })
          Column() {
            Button('写入').focusable(false).width('100%').height(capsuleReviewHeight(this.keyboardPanelActualHeight))
              .fontSize(Math.min(13, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4)).fontColor('#FFFFFF').panelAction().backgroundColor(ACCENT)
              .enabled(this.fullAccess && this.voicePhase === 'review')
              .onClick(() => { if (this.voiceCanConfirm()) inputSession.confirmVoice(); })
          }.layoutWeight(1).enabled(this.voiceCanConfirm())
        }.width('100%')
      }
    }.width('100%').height('100%').justifyContent(FlexAlign.Center).padding(8)
      .backgroundColor(PANEL_SURFACE).borderRadius(16).clip(true)
  }

  @Builder
  capsuleWaveform() {
    Row({ space: 4 * Math.min(1, capsuleControlHeight(this.keyboardPanelActualHeight) / 59) }) {
      ForEach([0, 1, 2, 3, 4, 5, 6], (index: number) => {
        Row() {}.width(5 * Math.min(1, capsuleControlHeight(this.keyboardPanelActualHeight) / 59))
          .height(voiceBarHeight(this.voiceLevel, this.voicePhase, index, 7, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.52))
          .backgroundColor(VOICE_WAVE).borderRadius(2).animation({ duration: 80, curve: Curve.EaseOut })
      }, (index: number) => index.toString())
    }.height(capsuleControlHeight(this.keyboardPanelActualHeight)).alignItems(VerticalAlign.Center)
      .hitTestBehavior(HitTestMode.None)
  }

  aboutToDisappear(): void {
    this.invalidateKeyHold();
  }

  build() {
    Column({ space: 6 }) {
      if (this.keyboardLayout === 'voice') {
        this.voiceCapsule()
      } else {
      if (this.keyboardLayout === 'floating') { this.floatingHandle() }
      Column({ space: 6 }) {
      Column({ space: 0 }) {
        // Android keeps encoding/navigation above an independent candidate row.
        // Recovery remains highest priority; switching to composition never
        // steals candidate width or changes the total 83vp chrome height.
        Column({ space: 0 }) {
          if (this.commitNeedsConfirmation) { this.pendingBar() }
          else if (this.utility >= 3 && this.utility !== 9) { this.shortcutEditorHeader() }
          else if (this.utility === 1) { this.toolTabs() }
          else if (this.headerHintVisible()) { this.headerNotice() }
          else if (this.utility === 9) { this.keyboardToolbar() }
          else if (this.preedit.length > 0 && this.voicePhase === 'idle') { this.preeditBar() }
          else { this.keyboardToolbar() }
        }.height(HEADER_BODY_HEIGHT).width('100%')
        this.candidateBar()
        Row() {}.width('100%').height(HEADER_SEPARATOR_HEIGHT).backgroundColor(SEPARATOR)
      }.height(HEADER_HEIGHT).width(this.keyboardWidth)
        .justifyContent(FlexAlign.End)
      if (this.voicePhase !== 'idle' && !this.voiceHolding) { this.voicePanel() }
      else if (this.utility === 9) { this.voiceStartPanel() }
      else if (this.utility === 3) { this.shortcutEditor() }
      else if (this.utility === 4) { this.keyboardSettings() }
      else if (this.utility === 5) { this.clipboardPanel() }
      else if (this.utility === 6) { this.polishPanel() }
      else if (this.utility === 7) { this.fontPanel() }
      else if (this.utility === 8) { this.phrasePanel() }
      else if (this.utility === 10) { this.editorPanel() }
       else if (this.utility === 1) { this.tools() }
      else if (this.utility === 2) { this.emoji() }
      else if (this.expanded && this.candidates.length > 0) { this.expandedCandidates() }
      else if (this.layer === 1) { this.numberPad() }
      else {
        // Stable Stack (API 7): hold only adds a non-hit-test visual sibling.
        // Never replace/hide the key receiving Down/Move/Up/Cancel.
        Stack({ alignContent: Alignment.Center }) {
          Column({ space: 7 }) {
            if (this.showNumberRow) { this.digitRow() }
            this.keyRow(0)
            this.keyRow(1)
            this.keyRow(2)
            this.bottomRow()
          }.width(this.keyboardWidth).height('100%').justifyContent(FlexAlign.End)
          if (this.voiceHolding) { this.spaceVoiceFeedback() }
        }.width(this.keyboardWidth).layoutWeight(1)
      }
      }.width(this.keyboardWidth).layoutWeight(1)
      }
    }.width('100%').height('100%').padding({ left: 6, right: 6, top: 4, bottom: 8 + Math.max(0, this.keyboardBottomSafeInset) }).backgroundColor(BACKGROUND)
      .alignItems(this.keyboardLayout === 'onehand' ? HorizontalAlign.End : HorizontalAlign.Center)
      .borderRadius(this.keyboardLayout === 'floating' ? 12 : 0).clip(true)
  }
}
