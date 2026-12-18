import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeMetrics } from './ImeMetrics'
import {
  IME_MODES, IME_MODE_FULL_LABELS, IME_FORM_IDS, IME_FORM_LABELS,
  SystemImeEntry, loadSystemImes, switchToSystemIme, currentKeyboardModeId
} from '../../inputmethod/ImeKeyboardMode'
import { panelLayout } from '../../inputmethod/PanelLayout'
import { inputMethod } from '@kit.IMEKit'

/**
 * Self-drawn compact keyboard-mode float (小艺-style), shared by the dedicated
 * 键盘MODE key tap and the 中/英 long press. Layout, top to bottom:
 *  - a vertical list of this keyboard's own layouts (26键/九键/手写/中文五笔/笔画键盘, each independent);
 *  - the other enabled system input methods, loaded and switched through the
 *    HarmonyOS inputMethod APIs (no system picker sheet);
 *  - a dim horizontal strip of panel forms (普通/拇指/单手/悬浮), applied via
 *    PanelLayout so the native panel flag/geometry stays the one authority.
 * The current mode/form/IME is marked instead of re-styling the popup shell.
 */
@Component
export struct ImeModeSwitcher {
  @Prop currentKeyboard: string = '全键'
  onChooseMode: (id: string) => void = () => {}
  onClose: () => void = () => {}
  /** Opens the height/scale overlay instead of closing to typing. */
  onResize: () => void = () => {}
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @State systemImes: SystemImeEntry[] = []
  @State loading: boolean = true
  @State notice: string = ''

  aboutToAppear(): void {
    loadSystemImes().then((list: SystemImeEntry[]) => {
      this.systemImes = list
      this.loading = false
    }).catch(() => { this.loading = false })
  }

  private badge(id: string): string {
    if (id === '拼音二十六键') return '26'
    if (id === '拼音九键') return '9'
    if (id === '手写') return '手'
    if (id === '五笔键盘') return '五'
    return '笔'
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
      Text(this.badge(id)).width(28).textAlign(TextAlign.Center)
        .fontSize('12vp').fontColor(ImeTheme.secondary).maxLines(1)
      Text(IME_MODE_FULL_LABELS[i]).layoutWeight(1).fontSize('13vp')
        .fontColor(currentKeyboardModeId(this.currentKeyboard) === id ? ImeTheme.accent : ImeTheme.label)
        .fontWeight(currentKeyboardModeId(this.currentKeyboard) === id ? FontWeight.Medium : FontWeight.Normal)
        .maxLines(1)
      if (currentKeyboardModeId(this.currentKeyboard) === id) {
        Text('✓').fontSize('13vp').fontColor(ImeTheme.accent).width(20).textAlign(TextAlign.Center)
      }
    }
    .width('100%').height(30).padding({ left: 4, right: 6 })
    .borderRadius(8)
    .backgroundColor(currentKeyboardModeId(this.currentKeyboard) === id ? ImeTheme.selected : Color.Transparent)
    .onClick(() => this.onChooseMode(id))
  }

  @Builder systemRow(entry: SystemImeEntry) {
    Row() {
      Text(entry.current ? '●' : '○').width(28).textAlign(TextAlign.Center)
        .fontSize('10vp').fontColor(entry.current ? ImeTheme.accent : ImeTheme.secondary)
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
    .onClick(() => this.chooseSystem(entry))
  }

  @Builder formCell(id: string, i: number) {
    Column({ space: 2 }) {
      Text(IME_FORM_LABELS[i]).fontSize('11vp').maxLines(1)
        .minFontSize('9vp').maxFontSize('11vp')
        .fontColor(this.layout === id ? ImeTheme.accent : ImeTheme.secondary)
        .fontWeight(this.layout === id ? FontWeight.Medium : FontWeight.Normal)
      Row().width(12).height(2).borderRadius(1)
        .backgroundColor(this.layout === id ? ImeTheme.accent : Color.Transparent)
    }
    .layoutWeight(1).height(36).justifyContent(FlexAlign.Center)
    .borderRadius(8)
    .backgroundColor(this.layout === id ? ImeTheme.selected : Color.Transparent)
    .accessibilityText(IME_FORM_LABELS[i] + '键盘形态')
    .onClick(() => this.chooseForm(id))
  }

  build() {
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
      Row().width('100%').height(1).backgroundColor(ImeTheme.separator).margin({ top: 4, bottom: 4 })
      Row({ space: 2 }) {
        ForEach(IME_FORM_IDS, (id: string, i: number) => { this.formCell(id, i) }, (id: string) => id)
      }.width('100%')
      Row() {
        Text('键盘大小调节').fontSize('12vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(1)
        Text('›').fontSize('15vp').fontColor(ImeTheme.secondary)
      }.width('100%').height(32).padding({ left: 10, right: 10 })
        .borderRadius(8).backgroundColor(ImeTheme.key)
        .accessibilityText('打开键盘大小调节')
        .onClick(() => this.onResize())
    }
    .width('100%').padding({ left: 8, right: 8, top: 8, bottom: 8 })
    .accessibilityText('键盘模式')
  }
}
