import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeMetrics } from './ImeMetrics'
import {
  IME_MODES, IME_MODE_FULL_LABELS, IME_FORM_IDS, IME_FORM_LABELS,
  SystemImeEntry, loadSystemImes, switchToSystemIme, currentKeyboardModeId
} from '../../inputmethod/ImeKeyboardMode'
import { panelLayout } from '../../inputmethod/PanelLayout'
import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { inputMethod } from '@kit.IMEKit'
import { ImeToolIcon } from './ImeToolIcon'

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
  // Slide-to-select highlight from the owning finger (see ImeKey.modeChoice).
  @Prop slideMode: string = ''
  @Prop slideForm: string = ''
  onChooseMode: (id: string) => void = () => {}
  onSlide: (mode: string, form: string) => void = (_m: string, _f: string) => {}
  onClose: () => void = () => {}
  /** Kept only for source compatibility with callers that still pass it;
   *  the float no longer renders a size entry, so it is never invoked here. */
  onResize: () => void = () => {}
  @State layout: string = 'standard'
  @State systemImes: SystemImeEntry[] = []
  @State loading: boolean = true
  @State notice: string = ''
  // Top-left OpenLess icon expansion (panel='键盘' + brandToolPanel flag):
  // Android ImeToolPager photo_2 three-segment panel (常用功能|输入方式|键盘模式).
  // Bottom 中/英 long press and 键盘 key keep the original compact mode float.
  @State private toolPanel: boolean = false

  aboutToAppear(): void {
    this.toolPanel = imeStorage.get<boolean>('brandToolPanel') === true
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

  aboutToDisappear(): void {
    if (this.toolPanel) imeStorage.setOrCreate('brandToolPanel', false)
  }

  private clearBrandToolPanel(): void {
    if (imeStorage.get<boolean>('brandToolPanel') === true) imeStorage.setOrCreate('brandToolPanel', false)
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
        .fontSize('12vp').fontColor(this.slideMode === id ? ImeTheme.accent : ImeTheme.secondary).maxLines(1)
      Text(IME_MODE_FULL_LABELS[i]).layoutWeight(1).fontSize('13vp')
        .fontColor((this.slideMode === id || currentKeyboardModeId(this.currentKeyboard) === id) ? ImeTheme.accent : ImeTheme.label)
        .fontWeight((this.slideMode === id || currentKeyboardModeId(this.currentKeyboard) === id) ? FontWeight.Medium : FontWeight.Normal)
        .maxLines(1)
      if (this.slideMode === id || currentKeyboardModeId(this.currentKeyboard) === id) {
        Text('✓').fontSize('13vp').fontColor(ImeTheme.accent).width(20).textAlign(TextAlign.Center)
      }
    }
    .width('100%').height(30).padding({ left: 4, right: 6 })
    .borderRadius(8)
    .backgroundColor(this.slideMode === id ? ImeTheme.accent : (currentKeyboardModeId(this.currentKeyboard) === id ? ImeTheme.selected : Color.Transparent))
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
        .fillColor((this.layout === id || this.slideForm === id) ? '#FFFFFF' : ImeTheme.secondary)
      Text(IME_FORM_LABELS[i]).fontSize('12vp').maxLines(1)
        .minFontSize('10vp').maxFontSize('12vp')
        .fontColor((this.layout === id || this.slideForm === id) ? '#FFFFFF' : ImeTheme.secondary)
        .fontWeight(this.layout === id ? FontWeight.Medium : FontWeight.Normal)
    }
    .layoutWeight(1).height(52).justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
    .borderRadius(10)
    .backgroundColor(this.slideForm === id ? ImeTheme.accent : (this.layout === id ? ImeTheme.selected : Color.Transparent))
    .accessibilityText(IME_FORM_LABELS[i] + '键盘形态')
    .onClick(() => this.chooseForm(id))
  }

  build() {
    if (this.toolPanel) {
      // Android ImeToolPager (photo_2): the top-left OpenLess icon expansion.
      ImeToolPanelView({
        currentKeyboard: this.currentKeyboard,
        onChooseMode: (id: string) => this.onChooseMode(id),
        onClose: () => { this.clearBrandToolPanel(); this.onClose() },
        onResize: () => { this.clearBrandToolPanel(); this.onResize() }
      })
    } else {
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
}

/* ------------------------------------------------------------------------- *
 * Android ImeToolPager photo_2 three-segment tool panel (top-left OpenLess
 * icon expansion): 常用功能 | 输入方式 | 键盘模式, 2 rows x 8 columns tile grid
 * (compact 4 columns), carousel dots. Header row is 36dp (Android latest
 * IME_TOOLBAR_ROW_DP) and the collapse control is the main toolbar brand
 * chevron (Android removed ImeToolPager's own circular collapse button).
 * ------------------------------------------------------------------------- */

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
struct ImeToolPanelView {
  @Prop currentKeyboard: string = '全键'
  onChooseMode: (id: string) => void = () => {}
  onClose: () => void = () => {}
  onResize: () => void = () => {}
  @State private layout: string = 'standard'
  @State private systemImes: SystemImeEntry[] = []
  @State private loading: boolean = true
  @State private notice: string = ''
  // 当前分段（0 常用功能 / 1 输入方式 / 2 键盘模式）与轮播页码。
  @State private tab: number = 0
  @State private page: number = 0
  // 窄浮框宿主（ImeKey 的 244vp 卡片）退化为 4 列，宽面板（键盘页）保持 8 列。
  @State private compact: boolean = false
  private pager: SwiperController = new SwiperController()

  aboutToAppear(): void {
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
  private tileHeight(): number { return this.compact ? 54 : 62 }
  private tileGap(): number { return this.compact ? 6 : 12 }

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
    if (item.form) return this.layout === item.form
    if (item.modeId) {
      return currentKeyboardModeId(this.currentKeyboard) === item.modeId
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

  @Builder tabBar() {
    Row({ space: 0 }) {
      ForEach(TABS, (label: string, index: number) => {
        Text(label)
          .fontSize(this.compact ? '10vp' : '12vp')
          .fontColor(this.tab === index ? ImeTheme.label : ImeTheme.secondary)
          .fontWeight(this.tab === index ? FontWeight.Medium : FontWeight.Normal)
          .maxLines(1)
          .minFontSize('9vp').maxFontSize(this.compact ? '10vp' : '12vp')
          .height(30)
          .padding({ left: 8, right: 8 })
          .backgroundColor(this.tab === index ? ImeTheme.key : Color.Transparent)
          .borderRadius(13)
          .accessibilityText(label)
          .onClick(() => this.selectTab(index))
      }, (label: string) => label)
    }
    .padding(3)
    .backgroundColor(ImeTheme.separator)
    .borderRadius(16)
  }

  @Builder topBar() {
    // Android bd47091ca: ImeToolPager header row 44dp -> 36dp, collapse
    // circle removed (main header brand icon becomes the collapse chevron).
    Row() {
      this.tabBar()
    }
    .width('100%').height(this.compact ? 32 : 36).justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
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
    .padding({ left: 10, right: 10, top: 4, bottom: 4 })
    .backgroundColor(ImeTheme.panel)
    .borderRadius(14)
    // Default, NOT Block: Block blocks descendants from the touch test.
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
