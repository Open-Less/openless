import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'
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
      this.systemImes = list.filter((entry: SystemImeEntry): boolean => !entry.current)
      this.loading = false
    }).catch(() => { this.loading = false })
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

  @Builder selectionMark() {
    Polyline().width(20).height(16).points([[1, 8], [7, 14], [19, 2]])
      .fill(Color.Transparent).stroke(ImeTheme.label).strokeWidth(1.6)
      .strokeLineCap(LineCapStyle.Round).strokeLineJoin(LineJoinStyle.Round)
      .margin({ left: 6 })
  }

  @Builder modeRow(id: string, i: number) {
    Row() {
      Text(IME_MODE_FULL_LABELS[i]).layoutWeight(1).fontSize('16vp')
        .minFontSize('12vp').maxFontSize('16vp').maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis }).fontColor(ImeTheme.label)
      if (currentKeyboardModeId(this.currentKeyboard) === id) {
        this.selectionMark()
      }
    }
    .width('100%').height(44).padding({ left: 10, right: 10 })
    .border({ width: { bottom: 0.5 }, color: ImeTheme.separator })
    .accessibilityText(IME_MODE_FULL_LABELS[i] +
      (currentKeyboardModeId(this.currentKeyboard) === id ? '，已选中' : '，点击切换'))
    .onClick(() => this.onChooseMode(id))
  }

  @Builder systemRow(entry: SystemImeEntry) {
    Row() {
      Text(entry.label).layoutWeight(1).fontSize('15vp').maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .fontColor(ImeTheme.label)
    }
    .width('100%').height(44).padding({ left: 10, right: 10 })
    .borderRadius(8)
    .accessibilityText(entry.label + '，点击切换')
    .onClick(() => this.chooseSystem(entry))
  }

  @Builder formCell(id: string, i: number) {
    Stack({ alignContent: Alignment.Center }) {
      ImeToolIcon({ glyph: id, iconSize: 24,
        foreground: this.layout === id ? ImeTheme.candidatePrimary : ImeTheme.secondary })
        .opacity(this.layout === id ? 1 : 0.76)
    }
    .layoutWeight(1).height(48)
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
      Text('其他输入法').fontSize('11vp').fontColor(ImeTheme.secondary)
        .width('100%').padding({ left: 10, top: 4, bottom: 2 })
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
      Divider().strokeWidth(0.5).color(ImeTheme.separator).margin({ left: 16, right: 16, top: 2, bottom: 2 })
      Row({ space: 2 }) {
        ForEach(IME_FORM_IDS, (id: string, i: number) => { this.formCell(id, i) }, (id: string) => id)
      }.width('100%').padding({ left: 26, right: 26 }).margin({ bottom: 4 })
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
