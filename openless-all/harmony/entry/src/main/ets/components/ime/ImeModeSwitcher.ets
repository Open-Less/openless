import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeMetrics } from './ImeMetrics'
import {
  SystemImeEntry, loadSystemImes, switchToSystemIme, currentKeyboardModeId
} from '../../inputmethod/ImeKeyboardMode'
import { panelLayout } from '../../inputmethod/PanelLayout'
import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { inputMethod } from '@kit.IMEKit'
import { ImeToolIcon } from './ImeToolIcon'

/**
 * 小艺参考图 photo_2 工具面板：
 *  - 顶部左侧圆形收起按钮 + 居中分段栏（常用功能 | 输入方式 | 键盘模式）；
 *  - 主体 2 行 × 8 列 圆角白底图标网格（仅 244vp 窄浮框退化为 2 行 × 4 列）；
 *  - 底部轮播指示点（随页数动态生成）。
 * 原先分散的“键盘模式列表 / 其他输入法 / 底部形态条”统一收进三个分段：
 *  - 常用功能：常用动作与键盘形态（全部落到既有 session / panelLayout / 回调）；
 *  - 输入方式：其他已启用系统输入法（inputMethod API 直接切换）+ 系统选择；
 *  - 键盘模式：本键盘布局（26键/9键/手写/五笔/笔画）+ 形态（普通/拇指/单手/悬浮窗）。
 * 公开属性与回调（currentKeyboard / slideMode / slideForm / onChooseMode /
 * onSlide / onClose / onResize）保持不变，调用方无需改动。
 */

interface TileItem {
  id: string
  label: string
  glyph: string
  /** 非空表示形态瓷贴（走 formIcon 图片），值为 PanelLayout 形态 id。 */
  form: string
  /** 非空表示键盘模式瓷贴，值为 IME_MODES 的模式 id。 */
  modeId: string
  /** 非空表示系统输入法瓷贴，值为 SystemImeEntry.id。 */
  sysId: string
}

/** Path.commands is px while the authored chevron authored in vp. */
function scaleTileCommands(commands: string, scale: number): string {
  const tokens = commands.match(/[A-Za-z]|-?\d*\.?\d+/g)
  if (!tokens) return commands
  const out: string[] = []
  for (const token of tokens) {
    if (/^[A-Za-z]$/.test(token)) {
      out.push(token)
    } else {
      const rounded: number = Math.round(Number(token) * scale * 100) / 100
      out.push(String(rounded === 0 ? 0 : rounded))
    }
  }
  return out.join(' ')
}

const TABS: string[] = ['常用功能', '输入方式', '键盘模式']

const COMMON_TILES: TileItem[] = [
  { id: 'settings', label: '设置', glyph: 'settings', form: '', modeId: '', sysId: '' },
  { id: 'fontsize', label: '字体大小', glyph: 'language', form: '', modeId: '', sysId: '' },
  { id: 'sound', label: '按键音', glyph: 'sound', form: '', modeId: '', sysId: '' },
  { id: 'resize', label: '键盘大小', glyph: 'resize', form: '', modeId: '', sysId: '' },
  { id: 'language', label: '中英切换', glyph: 'modes', form: '', modeId: '', sysId: '' },
  { id: 'traditional', label: '繁体输入', glyph: 'translation', form: '', modeId: '', sysId: '' },
  { id: 'handwriting', label: '键盘手写', glyph: 'handwriting', form: '', modeId: '手写', sysId: '' },
  { id: 'system', label: '输入法选择', glyph: 'inputMethods', form: '', modeId: '', sysId: '' },
  { id: 'm26', label: '26键', glyph: 'layout', form: '', modeId: '拼音二十六键', sysId: '' },
  { id: 'm9', label: '9键', glyph: 'numbers', form: '', modeId: '拼音九键', sysId: '' },
  { id: 'wubi', label: '五笔', glyph: 'customize', form: '', modeId: '五笔键盘', sysId: '' },
  { id: 'stroke', label: '笔画', glyph: 'symbols', form: '', modeId: '笔画键盘', sysId: '' },
  { id: 'form-standard', label: '普通', glyph: '', form: 'standard', modeId: '', sysId: '' },
  { id: 'form-split', label: '拇指', glyph: '', form: 'split', modeId: '', sysId: '' },
  { id: 'form-onehand', label: '单手', glyph: '', form: 'onehand', modeId: '', sysId: '' },
  { id: 'form-floating', label: '悬浮窗', glyph: '', form: 'floating', modeId: '', sysId: '' },
]

const MODE_TILES: TileItem[] = [
  { id: 'mode-m26', label: '26键', glyph: 'layout', form: '', modeId: '拼音二十六键', sysId: '' },
  { id: 'mode-m9', label: '9键', glyph: 'numbers', form: '', modeId: '拼音九键', sysId: '' },
  { id: 'mode-hand', label: '手写', glyph: 'handwriting', form: '', modeId: '手写', sysId: '' },
  { id: 'mode-wubi', label: '五笔', glyph: 'customize', form: '', modeId: '五笔键盘', sysId: '' },
  { id: 'mode-stroke', label: '笔画', glyph: 'symbols', form: '', modeId: '笔画键盘', sysId: '' },
]

const FORM_TILES: TileItem[] = [
  { id: 'form2-standard', label: '普通', glyph: '', form: 'standard', modeId: '', sysId: '' },
  { id: 'form2-split', label: '拇指', glyph: '', form: 'split', modeId: '', sysId: '' },
  { id: 'form2-onehand', label: '单手', glyph: '', form: 'onehand', modeId: '', sysId: '' },
  { id: 'form2-floating', label: '悬浮窗', glyph: '', form: 'floating', modeId: '', sysId: '' },
]

@Component
export struct ImeModeSwitcher {
  @Prop currentKeyboard: string = '全键'
  // Slide-to-select highlight from the owning finger (see ImeKey.modeChoice).
  @Prop slideMode: string = ''
  @Prop slideForm: string = ''
  onChooseMode: (id: string) => void = () => {}
  onSlide: (mode: string, form: string) => void = (_m: string, _f: string) => {}
  onClose: () => void = () => {}
  onResize: () => void = () => {}
  @State layout: string = 'standard'
  @State systemImes: SystemImeEntry[] = []
  @State loading: boolean = true
  @State notice: string = ''
  // 当前分段（0 常用功能 / 1 输入方式 / 2 键盘模式）与轮播页码。
  @State private tab: number = 0
  @State private page: number = 0
  // 窄浮框宿主（ImeKey 的 244vp 卡片）退化为 4 列，宽面板（键盘页）保持 8 列。
  @State private compact: boolean = false
  private pager: SwiperController = new SwiperController()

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

  private chooseSystem(entry: SystemImeEntry): void {
    if (entry.current) { this.onClose(); return }
    switchToSystemIme(entry).then((ok: boolean) => {
      if (ok) this.onClose()
      else this.notice = '切换输入法失败，请在系统设置中重试'
    }).catch(() => { this.notice = '切换输入法失败，请在系统设置中重试' })
  }

  private chooseSystemById(id: string): void {
    for (const entry of this.systemImes) {
      if (entry.id === id) { this.chooseSystem(entry); return }
    }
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

  private cycleFontSize(): void {
    const sizes: number[] = [20, 22, 24, 26]
    const current: number = Number(imeStorage.get<number>('keyFontSize') || 22)
    const index: number = sizes.indexOf(current) >= 0 ? sizes.indexOf(current) : 1
    session.setKeyFontSize(sizes[(index + 1) % sizes.length])
  }

  private formIcon(id: string): ResourceStr {
    if (id === 'split') return $r('app.media.ime_split')
    if (id === 'onehand') return $r('app.media.ime_onehand')
    if (id === 'floating') return $r('app.media.ime_floating')
    return $r('app.media.ime_standard')
  }

  private iconSize(): number { return this.compact ? 20 : 26 }
  private labelSize(): string { return this.compact ? '9vp' : '11vp' }
  private tileHeight(): number { return this.compact ? 54 : 68 }
  private tileGap(): number { return this.compact ? 6 : 8 }

  private systemTiles(): TileItem[] {
    const out: TileItem[] = []
    if (this.loading) {
      out.push({ id: '__loading__', label: '读取中', glyph: 'system', form: '', modeId: '', sysId: '' })
      return out
    }
    for (const entry of this.systemImes) {
      out.push({ id: 'sys-' + entry.id, label: entry.label, glyph: 'system', form: '', modeId: '', sysId: entry.id })
    }
    out.push({ id: '__picker__', label: '系统选择', glyph: 'inputMethods', form: '', modeId: '', sysId: '' })
    return out
  }

  private itemsForTab(): TileItem[] {
    if (this.tab === 0) return COMMON_TILES
    if (this.tab === 1) return this.systemTiles()
    return MODE_TILES.concat(FORM_TILES)
  }

  private columns(): number { return this.compact ? 4 : 8 }
  private pageSize(): number { return this.columns() * 2 }
  private pageCount(): number {
    const n: number = this.itemsForTab().length
    return Math.max(1, Math.ceil(n / this.pageSize()))
  }
  private pageStarts(): number[] {
    const out: number[] = []
    const count: number = this.pageCount()
    const size: number = this.pageSize()
    for (let i = 0; i < count; i++) out.push(i * size)
    return out
  }
  private pageItems(start: number): TileItem[] {
    return this.itemsForTab().slice(start, start + this.pageSize())
  }
  private gridTemplate(): string {
    const cols: string[] = []
    const n: number = this.columns()
    for (let i = 0; i < n; i++) cols.push('1fr')
    return cols.join(' ')
  }
  private selectTab(index: number): void {
    if (this.tab === index) return
    this.tab = index
    this.page = 0
    try { this.pager.changeIndex(0) } catch (_) {}
  }

  private tileSelected(item: TileItem): boolean {
    if (item.form) return this.layout === item.form || this.slideForm === item.form
    if (item.modeId) {
      return currentKeyboardModeId(this.currentKeyboard) === item.modeId || this.slideMode === item.modeId
    }
    if (item.sysId) {
      for (const entry of this.systemImes) {
        if (entry.id === item.sysId) return entry.current
      }
      return false
    }
    if (item.id === 'sound') return imeStorage.get<boolean>('keySound') === true
    return false
  }

  private onTile(item: TileItem): void {
    if (item.id === '__loading__') return
    if (item.id === '__picker__') { this.openSystemPicker(); return }
    if (item.form) { this.chooseForm(item.form); return }
    if (item.modeId) { this.onChooseMode(item.modeId); return }
    if (item.sysId) { this.chooseSystemById(item.sysId); return }
    switch (item.id) {
      case 'settings': session.settings(); break
      case 'fontsize': this.cycleFontSize(); break
      case 'sound': session.toggleKeyOption('keySound'); break
      case 'resize': this.onResize(); break
      case 'traditional': session.toggleActorProFlag('traditional'); break
      case 'language': session.toggleLanguage(); break
      case 'system': this.openSystemPicker(); break
      default: break
    }
  }

  @Builder collapseButton() {
    Stack({ alignContent: Alignment.Center }) {
      Path().width(16).height(16)
        .commands(scaleTileCommands('M3.5 10.2 L8 5.7 L12.5 10.2', this.getUIContext().vp2px(1)))
        .stroke(ImeTheme.label).strokeWidth(2)
        .strokeLineCap(LineCapStyle.Round).strokeLineJoin(LineJoinStyle.Round)
        .fill(Color.Transparent)
    }
    .width(this.compact ? 28 : 34).height(this.compact ? 28 : 34)
    .borderRadius(this.compact ? 14 : 17)
    .backgroundColor(ImeTheme.key)
    .border({ width: 0.5, color: ImeTheme.separator })
    .accessibilityText('收起面板')
    .onClick(() => this.onClose())
  }

  @Builder tabBar() {
    Row({ space: 2 }) {
      ForEach(TABS, (label: string, index: number) => {
        Text(label)
          .fontSize(this.compact ? '10vp' : '13vp')
          .fontColor(this.tab === index ? ImeTheme.label : ImeTheme.secondary)
          .fontWeight(this.tab === index ? FontWeight.Medium : FontWeight.Normal)
          .maxLines(1)
          .padding({
            left: this.compact ? 6 : 16, right: this.compact ? 6 : 16, top: 6, bottom: 6
          })
          .backgroundColor(this.tab === index ? ImeTheme.key : Color.Transparent)
          .borderRadius(12)
          .accessibilityText(label)
          .onClick(() => this.selectTab(index))
      }, (label: string) => label)
    }
    .padding(2)
    .backgroundColor(ImeTheme.separator)
    .borderRadius(14)
  }

  @Builder topBar() {
    Row() {
      Row() { this.collapseButton() }
        .width(this.compact ? 28 : 34).justifyContent(FlexAlign.Start)
      Row() { this.tabBar() }
        .layoutWeight(1).justifyContent(FlexAlign.Center)
      Row().width(this.compact ? 28 : 34)
    }
    .width('100%').height(this.compact ? 40 : 46).alignItems(VerticalAlign.Center)
  }

  @Builder tile(item: TileItem, selected: boolean) {
    Column({ space: this.compact ? 2 : 4 }) {
      if (item.form) {
        Image(this.formIcon(item.form)).width(this.iconSize()).height(this.iconSize())
          .objectFit(ImageFit.Contain)
          .fillColor(selected ? ImeTheme.accent : ImeTheme.secondary)
      } else {
        ImeToolIcon({ glyph: item.glyph, iconSize: this.iconSize(), accent: selected })
      }
      Text(item.label).fontSize(this.labelSize())
        .fontColor(selected ? ImeTheme.accent : ImeTheme.secondary)
        .maxLines(1).minFontSize('8vp').maxFontSize(this.labelSize())
        .textOverflow({ overflow: TextOverflow.Ellipsis }).textAlign(TextAlign.Center)
    }
    .width('100%').height('100%').justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
    .padding({ left: 2, right: 2 })
    .backgroundColor(ImeTheme.key)
    .borderRadius(this.compact ? 10 : 14)
    .accessibilityText(item.label)
    .onClick(() => this.onTile(item))
  }

  @Builder dotsRow() {
    Row() {
      ForEach(this.pageStarts(), (_start: number, index: number) => {
        Stack() {
          Text('').width(5).height(5).borderRadius(3)
            .backgroundColor(index === this.page ? ImeTheme.accent : ImeTheme.secondary)
            .opacity(index === this.page ? 1 : 0.35)
        }
        .width(20).height(20)
        .accessibilityText(`第 ${index + 1} 页，共 ${this.pageStarts().length} 页`)
        .onClick(() => {
          this.page = index
          try { this.pager.changeIndex(index) } catch (_) {}
        })
      }, (_start: number, index: number) => `dot:${this.tab}:${this.pageSize()}:${index}:${this.pageStarts().length}`)
    }
    .height(ImeMetrics.PAGE_DOT_BAR_HEIGHT).width('100%').justifyContent(FlexAlign.Center)
  }

  build() {
    Column() {
      this.topBar()
      Swiper(this.pager) {
        ForEach(this.pageStarts(), (start: number) => {
          Column() {
            Grid() {
              ForEach(this.pageItems(start), (item: TileItem) => {
                GridItem() { this.tile(item, this.tileSelected(item)) }
              }, (item: TileItem) => `${this.tab}:${this.pageSize()}:${this.systemImes.length}:${this.loading}:${item.id}`)
            }
            .columnsTemplate(this.gridTemplate())
            .rowsTemplate('1fr 1fr')
            .columnsGap(this.tileGap()).rowsGap(this.tileGap())
            .width('100%')
            .height(this.tileHeight() * 2 + this.tileGap())
            .constraintSize({ maxWidth: 520 })
          }
          .width('100%').height('100%')
          .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
        }, (start: number) => `${this.tab}:${this.pageSize()}:${this.systemImes.length}:${this.loading}:${start}`)
      }
      .loop(false).indicator(false).layoutWeight(1).width('100%')
      .onChange((index: number) => { this.page = index })
      if (this.notice) {
        Text(this.notice).fontSize('11vp').fontColor(ImeTheme.secondary).maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis }).padding({ left: 8, right: 8 })
      }
      this.dotsRow()
    }
    .width('100%').height('100%')
    .padding({ left: 8, right: 8, top: 4, bottom: 4 })
    .backgroundColor(ImeTheme.panel)
    .borderRadius(14)
    // Default, NOT Block: Block blocks descendants from the touch test (the
    // old float bug). Default lets every tile/tab/dot receive taps while the
    // panel shell still shields the keyboard behind it.
    .hitTestBehavior(HitTestMode.Default)
    .accessibilityText('键盘工具面板')
    // 窄宿主（ImeKey 244vp 浮框）自动收为 4 列；面板（≥300vp，含手机 360vp）
    // 保持 photo_2 的 2 行 × 8 列。
    .onAreaChange((_old: Area, area: Area) => {
      const w: number = Number(area.width)
      if (!Number.isFinite(w) || w <= 0) return
      const next: boolean = w < 300
      if (next !== this.compact) {
        this.compact = next
        this.page = 0
        try { this.pager.changeIndex(0) } catch (_) {}
      }
    })
  }
}
