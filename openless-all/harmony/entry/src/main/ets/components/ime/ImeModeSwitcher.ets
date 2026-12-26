import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeMetrics } from './ImeMetrics'
import {
  IME_MODES, IME_MODE_FULL_LABELS, IME_FORM_IDS, IME_FORM_LABELS,
  SystemImeEntry, loadSystemImes, switchToSystemIme, currentKeyboardModeId
} from '../../inputmethod/ImeKeyboardMode'
import { panelLayout } from '../../inputmethod/PanelLayout'
import { imeStorage } from '../../inputmethod/InputSession'
import { inputMethod } from '@kit.IMEKit'

/**
 * Self-drawn compact keyboard-mode float (小艺-style), shared by the dedicated
 * 键盘MODE key tap and the 中/英 long press. Layout, top to bottom:
 *  - a vertical list of this keyboard's own layouts (26键/九键/手写/中文五笔/笔画键盘, each independent);
 *  - the other enabled system input methods, loaded and switched through the
 *    HarmonyOS inputMethod APIs (no system picker sheet);
 *  - a horizontal strip of panel forms (普通/拇指/单手/悬浮), applied via
 *    PanelLayout so the native panel flag/geometry stays the one authority.
 * No keyboard-size entry is rendered here: size/position adjustment lives on
 * its own overlay, matching Android's ImeKeyboardModePopup (mode list + form
 * strip only).
 * The current mode/form/IME is marked instead of re-styling the popup shell.
 * No shadow is painted anywhere in this float, on any surface.
 */
@Component
export struct ImeModeSwitcher {
  @Prop currentKeyboard: string = '全键'
  onChooseMode: (id: string) => void = () => {}
  onClose: () => void = () => {}
  /** Kept only for source compatibility with callers that still pass it;
   *  the float no longer renders a size entry, so it is never invoked here. */
  onResize: () => void = () => {}
  @State layout: string = 'standard'
  @State systemImes: SystemImeEntry[] = []
  @State loading: boolean = true
  @State notice: string = ''

  aboutToAppear(): void {
    // The window-level OverlayManager float (ImeKey modeFloatOverlay) is not
    // under the page's LocalStorage tree, so @LocalStorageProp fell back to
    // its default 'standard' there and 普通 was always highlighted. Read the
    // real form PanelLayout publishes (standard/split/onehand/floating) from
    // the shared imeStorage; the float is re-created on every open, so this
    // snapshot is the live current form.
    this.layout = imeStorage.get<string>('keyboardLayout') || 'standard'
    loadSystemImes().then((list: SystemImeEntry[]) => {
      this.systemImes = list
      this.loading = false
    }).catch(() => { this.loading = false })
  }

  private modeIcon(id: string): ResourceStr {
    if (id === '拼音九键') return $r('app.media.ime_number')
    if (id === '手写') return $r('app.media.ime_handwrite')
    if (id === '五笔键盘') return $r('app.media.ime_font')
    if (id === '笔画键盘') return $r('app.media.ime_swipe')
    return $r('app.media.ime_keyboard')
  }

  private chooseSystem(entry: SystemImeEntry): void {
    if (entry.current) { this.onClose(); return }
    switchToSystemIme(entry).then((ok: boolean) => {
      if (ok) this.onClose()
      else this.notice = '切换输入法失败，请在系统设置中重试'
    }).catch(() => { this.notice = '切换输入法失败，请在系统设置中重试' })
  }

  private openSystemPicker(): void {
    try {
      const setting = inputMethod.getSetting()
      setting.displayOptionalInputMethod().then(() => this.onClose()).catch(() => {})
    } catch (_) {
      this.notice = '无法打开系统输入法选择'
    }
  }

  private chooseForm(id: string): void {
    panelLayout.select(id)
    this.onClose()
  }

  @Builder modeRow(id: string, i: number) {
    Row() {
      Image(this.modeIcon(id)).width(18).height(18).margin({ left: 5, right: 5 }).objectFit(ImageFit.Contain)
        .fillColor(currentKeyboardModeId(this.currentKeyboard) === id ? ImeTheme.accent : ImeTheme.secondary)
      Text(IME_MODE_FULL_LABELS[i]).layoutWeight(1).fontSize('13vp')
        .minFontSize('10vp').maxFontSize('13vp').maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .fontColor(currentKeyboardModeId(this.currentKeyboard) === id ? ImeTheme.accent : ImeTheme.label)
        .fontWeight(currentKeyboardModeId(this.currentKeyboard) === id ? FontWeight.Medium : FontWeight.Normal)
        .maxLines(1)
      if (currentKeyboardModeId(this.currentKeyboard) === id) {
        Text('✓').fontSize('13vp').fontColor(ImeTheme.accent).width(20).textAlign(TextAlign.Center)
      }
    }
    .width('100%').height(38).padding({ left: 4, right: 6 })
    .borderRadius(8)
    .border({ width: currentKeyboardModeId(this.currentKeyboard) === id ? 1 : 0,
      color: currentKeyboardModeId(this.currentKeyboard) === id ? ImeTheme.accent : Color.Transparent })
    .backgroundColor(currentKeyboardModeId(this.currentKeyboard) === id ? ImeTheme.selected : Color.Transparent)
    .accessibilityText(IME_MODE_FULL_LABELS[i] +
      (currentKeyboardModeId(this.currentKeyboard) === id ? '，已选中' : '，点击切换'))
    .onClick(() => this.onChooseMode(id))
  }

  @Builder systemRow(entry: SystemImeEntry) {
    Row() {
      Image($r('app.media.ime_switch')).width(18).height(18).margin({ left: 5, right: 5 }).objectFit(ImageFit.Contain)
        .fillColor(entry.current ? ImeTheme.accent : ImeTheme.secondary)
      Text(entry.label).layoutWeight(1).fontSize('13vp').maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .fontColor(entry.current ? ImeTheme.accent : ImeTheme.label)
        .fontWeight(entry.current ? FontWeight.Medium : FontWeight.Normal)
      if (entry.current) {
        Text('当前').fontSize('11vp').fontColor(ImeTheme.secondary)
      }
    }
    .width('100%').height(30).padding({ left: 4, right: 10 })
    .borderRadius(8)
    .backgroundColor(entry.current ? ImeTheme.selected : Color.Transparent)
    .accessibilityText(entry.label + (entry.current ? '，当前输入法，已选中' : '，点击切换'))
    .onClick(() => this.chooseSystem(entry))
  }

  private formIcon(id: string): ResourceStr {
    if (id === 'split') return $r('app.media.ime_split')
    if (id === 'onehand') return $r('app.media.ime_onehand')
    if (id === 'floating') return $r('app.media.ime_floating')
    return $r('app.media.ime_standard')
  }

  @Builder formCell(id: string, i: number) {
    // HM-R2: iconled form button in the fixed bottom strip -- icon above
    // label, selected form on the accent fill with the accent foreground.
    Column({ space: 3 }) {
      Image(this.formIcon(id)).width(22).height(22).objectFit(ImageFit.Contain)
        .fillColor(this.layout === id ? ImeTheme.accent : ImeTheme.secondary)
      Text(IME_FORM_LABELS[i]).fontSize('12vp').maxLines(1)
        .minFontSize('10vp').maxFontSize('12vp')
        .fontColor(this.layout === id ? ImeTheme.accent : ImeTheme.secondary)
        .fontWeight(this.layout === id ? FontWeight.Medium : FontWeight.Normal)
    }
    .layoutWeight(1).height(56).justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
    .borderRadius(10)
    .border({ width: this.layout === id ? 1 : 0,
      color: this.layout === id ? ImeTheme.accent : Color.Transparent })
    .backgroundColor(this.layout === id ? ImeTheme.selected : Color.Transparent)
    .accessibilityText(IME_FORM_LABELS[i] + '键盘形态' + (this.layout === id ? '，已选中' : '，点击切换'))
    .onClick(() => this.chooseForm(id))
  }

  build() {
    // HM-R2: two stacked bands -- the upper band scrolls (own layouts +
    // other system IMEs), the lower band is the fixed
    // four-button form strip pinned to the float's bottom edge, outside
    // any scroll so it never scrolls away. The caller sizes this
    // component to the full float.
    Column({ space: 2 }) {
      Scroll() {
        Column({ space: 2 }) {
      ForEach(IME_MODES, (id: string, i: number) => { this.modeRow(id, i) }, (id: string) => id)
      Row().width('100%').height(1).backgroundColor(ImeTheme.separator).margin({ top: 4, bottom: 4 })
      Text('其他输入法').fontSize('10vp').fontColor(ImeTheme.secondary).padding({ left: 6 })
      if (this.loading) {
        Text('正在读取系统输入法…').fontSize('12vp').fontColor(ImeTheme.secondary)
          .height(30).padding({ left: 10 })
      } else if (this.systemImes.length === 0) {
        Row() {
          Text('未检测到其他已启用输入法').layoutWeight(1).fontSize('12vp').fontColor(ImeTheme.secondary).maxLines(1)
          Text('系统选择 ›').fontSize('12vp').fontColor(ImeTheme.accent)
        }.width('100%').height(30).padding({ left: 10, right: 10 })
        .onClick(() => this.openSystemPicker())
      } else {
        ForEach(this.systemImes.slice(0, 4), (entry: SystemImeEntry) => { this.systemRow(entry) },
          (entry: SystemImeEntry) => entry.id)
        if (this.systemImes.length > 4) {
          Text('更多输入法 ›').fontSize('12vp').fontColor(ImeTheme.secondary).height(26).padding({ left: 10 })
            .onClick(() => this.openSystemPicker())
        }
      }
      if (this.notice) {
        Text(this.notice).fontSize('11vp').fontColor(ImeTheme.secondary).maxLines(2).padding({ left: 10, right: 10 })
      }
        }
        .width('100%').padding({ left: 8, right: 8, top: 8, bottom: 4 })
      }.scrollable(ScrollDirection.Vertical).scrollBar(BarState.Off).layoutWeight(1).width('100%')
      Row().width('100%').height(1).backgroundColor(ImeTheme.separator).margin({ left: 8, right: 8, top: 2, bottom: 2 })
      Row({ space: 2 }) {
        ForEach(IME_FORM_IDS, (id: string, i: number) => { this.formCell(id, i) }, (id: string) => id)
      }.width('100%').padding({ left: 8, right: 8 }).margin({ bottom: 4 })
    }
    .width('100%').height('100%').padding({ left: 0, right: 0, top: 0, bottom: 8 })
    .shadow({ radius: 0, color: Color.Transparent, offsetX: 0, offsetY: 0 })
    // HM-S1: Default, NOT Block. HitTestMode.Block blocks this component's
    // own descendants from the touch test, which made every mode row and
    // form cell (all onClick) unreachable -- the float could be opened and
    // closed but never chose anything. Default lets the rows receive taps
    // while the card shell still keeps them away from the keyboard behind.
    .hitTestBehavior(HitTestMode.Default)
    .accessibilityText('键盘模式')
  }
}
