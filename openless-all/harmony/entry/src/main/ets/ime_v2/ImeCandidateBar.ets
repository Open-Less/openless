import { ImeThemeV2 as T } from './ImeThemeV2'
import { ImeToolIcon } from '../components/ime/ImeToolIcon'
import { IME_TOOLBAR_DEFAULT, IME_TOOLBAR_SLOTS, IME_TOOL_ORDER, imeToolLabel } from '../inputmethod/ImeTools'

export enum ImeMenuTab { Tools, Input, Form }

export interface ImeMenuChoice {
  id: string
  label: string
}

interface CandidateCell {
  index: number
  spanPx: number
}

export class CandidateLine {
  cells: CandidateCell[] = []
  edges: number[] = [0]
  used: number = 0
}

/** Pixel-domain packing: nominal columns are guides, not integer spans. */
export function packCandidates(measured: number[], available: number, padding: number): CandidateLine[] {
  const unit = Math.floor(available / 4)
  const frame = unit * 4
  const lines: CandidateLine[] = []
  if (unit < 1) return lines
  let line = new CandidateLine()
  for (let i = 0; i < measured.length; i++) {
    const span = T.clamp(Math.ceil(measured[i]) + padding, unit, frame)
    if (line.used > 0 && line.used + span > frame) line = new CandidateLine()
    if (!line.used) lines.push(line)
    line.cells.push({ index: i, spanPx: span })
    line.used += span
    line.edges.push(line.used)
  }
  for (const row of lines) {
    for (let x = unit; x < frame; x += unit) {
      if (x > row.used) row.edges.push(x)
    }
    if (row.used < available) row.edges.push(available)
  }
  return lines
}

@Component
export struct ImeCandidateBar {
  @Prop @Watch('refresh') candidates: string[] = []
  @Prop @Watch('reflow') fontFactor: number = 1
  @Prop @Watch('reflow') candidateLevel: number = 1
  @Prop bodyHeight: number = T.referenceHeight - T.headerHeight
  @Prop slots: string[] = IME_TOOLBAR_DEFAULT
  @Prop tools: string[] = IME_TOOL_ORDER
  @Prop inputs: ImeMenuChoice[] = [
    { id: 't9', label: '中文九键' }, { id: 'full', label: '中文26键' },
    { id: 'handwriting', label: '中文手写' }, { id: 'wubi', label: '五笔' },
    { id: 'double', label: '双拼' }, { id: 'stroke', label: '笔画' },
    { id: 'system', label: '切换其他输入法' }
  ]
  @Prop forms: ImeMenuChoice[] = [
    { id: 'standard', label: '普通' }, { id: 'split', label: '拇指' },
    { id: 'onehand', label: '单手' }, { id: 'floating', label: '悬浮' }
  ]
  @Prop activeInput: string = ''
  @Prop activeForm: string = ''
  @Prop @Watch('resetPanel') sessionEpoch: number = 0
  @Prop @Watch('openRequested') menuRequest: string = ''
  onMore?: () => void
  onChoose: (index: number, label: string) => void = (_index: number, _label: string) => {}
  onAction: (tab: ImeMenuTab, id: string) => void = (_tab: ImeMenuTab, _id: string) => {}
  onHide: () => void = () => {}
  onPanelChange?: (opened: boolean) => void
  @State private panelWidth: number = T.referenceWidth
  @State private expanded: boolean = false
  @State private menuOpen: boolean = false
  @State private tab: ImeMenuTab = ImeMenuTab.Tools
  @State private lines: CandidateLine[] = []
  private readonly tabs: string[] = ['常用功能', '输入方式', '键盘模式']
  private readonly positions: number[] = this.slotIndices()

  private slotIndices(): number[] {
    const indices: number[] = []
    for (let i = 0; i < IME_TOOLBAR_SLOTS; i++) indices.push(i)
    return indices
  }

  aboutToAppear(): void { this.openRequested() }

  private resetPanel(): void { this.showPanel(false) }

  private openMenu(tab: ImeMenuTab): void {
    this.menuOpen = true
    this.expanded = false
    this.tab = tab
    this.lines = []
    this.onPanelChange?.(true)
  }

  private openRequested(): void {
    if (this.menuRequest === '键盘' || this.menuRequest === '工具') {
      this.openMenu(this.menuRequest === '键盘' ? ImeMenuTab.Input : ImeMenuTab.Tools)
    }
  }

  private refresh(): void {
    if ((this.menuOpen && this.candidates.length && !this.menuRequest) || (this.expanded && !this.candidates.length)) this.showPanel(false)
    else this.reflow()
  }

  private showPanel(open: boolean): void {
    this.menuOpen = open && !this.candidates.length
    this.expanded = open && this.candidates.length > 0
    this.tab = ImeMenuTab.Tools
    this.reflow()
    this.onPanelChange?.(open)
  }

  private reflow(): void {
    if (!this.expanded) {
      this.lines = []
      return
    }
    const ui = this.getUIContext()
    const size = T.candidateSize(this.candidateLevel, this.fontFactor)
    const widths = this.candidates.map((value: string) =>
      ui.getMeasureUtils().measureText({ textContent: value, fontSize: size }))
    this.lines = packCandidates(widths, Math.floor(ui.vp2px(this.panelWidth)), 2 * ui.vp2px(2))
  }

  private dispatch(tab: ImeMenuTab, id: string): void {
    if (id === 'modes') {
      this.openMenu(ImeMenuTab.Input)
      return
    }
    if (id === 'system') {
      if (this.menuOpen) this.showPanel(false)
      this.onAction(ImeMenuTab.Input, id)
      return
    }
    if (this.menuOpen) this.showPanel(false)
    this.onAction(tab, id)
  }

  private choose(index: number, label: string): void {
    if (!label || this.candidates[index] !== label) return
    if (this.expanded) this.showPanel(false)
    this.onChoose(index, label)
  }

  private pages(): number[] {
    const pages: number[] = []
    for (let i = 0; i < this.tools.length; i += 8) pages.push(i)
    return pages
  }

  @Builder
  private buildToolbar() {
    Row() {
        Image(this.menuOpen ? $r('app.media.ime_chevron_down') : $r('app.media.openless_icon')).width(32 * T.toolbarRatio(this.panelWidth))
          .height(32 * T.toolbarRatio(this.panelWidth)).objectFit(ImageFit.Contain)
          .borderRadius(8).accessibilityText(this.menuOpen ? '返回键盘' : 'OpenLess').onClick(() => {
            if (this.menuOpen) this.showPanel(false)
            else this.openMenu(ImeMenuTab.Tools)
          })
        if (!this.menuOpen) {
          ForEach(this.positions, (i: number) => {
            Row() {
              if (this.slots[i] !== undefined && this.slots[i].length > 0) {
                ImeToolIcon({ glyph: this.slots[i], iconSize: 30 * T.toolbarRatio(this.panelWidth) })
              }
            }.layoutWeight(1).height('100%').justifyContent(FlexAlign.Center)
              .enabled(!!this.slots[i]).accessibilityText(this.slots[i] ? imeToolLabel(this.slots[i]) : '')
              .onClick(() => this.dispatch(ImeMenuTab.Tools, this.slots[i]))
          })
        } else {
          Blank().layoutWeight(1)
        }
        if (!this.menuOpen) {
          Row() {
            Image($r('app.media.ime_chevron_down')).width(30 * T.toolbarRatio(this.panelWidth)).aspectRatio(1)
          }.width(44).height('100%').justifyContent(FlexAlign.Center)
            .accessibilityText('收起键盘').onClick(() => { this.showPanel(false); this.onHide() })
        }
      }.width('100%').height(T.headerHeight).padding({ left: 8, right: 8 })
  }

  @Builder
  private strip() {
    Row() {
      List({ space: 2 }) {
        ForEach(this.candidates, (value: string, i: number) => {
          ListItem() {
            Text(value).fontSize(T.candidateSize(this.candidateLevel, this.fontFactor))
              .fontColor(i === 0 ? T.accent : T.label).maxLines(1).constraintSize({ minWidth: 42 })
              .padding({ left: 12, right: 12 }).height(T.headerHeight).textAlign(TextAlign.Center)
              .onClick(() => this.choose(i, value))
          }
        }, (value: string, i: number) => `${i}:${value}`)
      }.listDirection(Axis.Horizontal).layoutWeight(1).scrollBar(BarState.Off).clip(true)
        .onReachEnd(() => { this.onMore?.() })
      Divider().vertical(true).height(24).strokeWidth(1).color(T.separator).hitTestBehavior(HitTestMode.None)
      Image(this.expanded ? $r('app.media.ime_chevron_up') : $r('app.media.ime_chevron_down'))
        .width(T.headerHeight).height(T.headerHeight).padding(9)
        .accessibilityText(this.expanded ? '收起候选' : '展开候选').onClick(() => this.showPanel(!this.expanded))
    }.width('100%').height(T.headerHeight)
  }

  @Builder
  private gridLines() {
    List() {
      ForEach(this.lines, (line: CandidateLine) => {
        ListItem() {
          Stack({ alignContent: Alignment.BottomStart }) {
            Row() {
              ForEach(line.cells, (cell: CandidateCell) => {
                Text(this.candidates[cell.index]).fontSize(T.candidateSize(this.candidateLevel, this.fontFactor))
                  .fontColor(T.label).textAlign(TextAlign.Center).maxLines(1).padding({ left: 2, right: 2 })
                  .width(`${cell.spanPx}px`).height(T.rowHeight).onClick(() => this.choose(cell.index, this.candidates[cell.index]))
              })
            }.width('100%')
            ForEach(line.edges, (edge: number) => {
              Row().width(1).height(T.rowHeight).backgroundColor(T.separator).hitTestBehavior(HitTestMode.None)
                .position({ x: T.clamp(this.getUIContext().px2vp(edge) - 0.5, 0, this.panelWidth - 1), y: 0 })
            })
            Row().width('100%').height(1).backgroundColor(T.separator).hitTestBehavior(HitTestMode.None)
          }.width('100%').height(T.rowHeight)
        }
      }, (line: CandidateLine) => line.cells.map((cell: CandidateCell) =>
        `${cell.index}:${cell.spanPx}:${this.candidates[cell.index]}`).join('|'))
    }.width('100%').height(this.bodyHeight).scrollBar(BarState.Off).onReachEnd(() => { this.onMore?.() })
  }

  @Builder
  private toolPages(_columns: number) {
    Swiper() {
      ForEach(this.pages(), (start: number) => {
        Grid() {
          ForEach(this.tools.slice(start, start + 8), (id: string) => {
            GridItem() {
              Column({ space: 5 }) {
                ImeToolIcon({ glyph: id, iconSize: 28 })
                Text(id === 'resize' ? '大小与位置' : id === 'customize' ? '工具栏' : imeToolLabel(id))
                  .fontSize(T.font(11)).fontColor(T.label).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
              }.width('100%').height('100%').justifyContent(FlexAlign.Center).borderRadius(14).backgroundColor(T.key)
                .accessibilityText(imeToolLabel(id)).onClick(() => this.dispatch(ImeMenuTab.Tools, id))
            }
          })
        }.columnsTemplate('1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr').columnsGap(10).rowsGap(10)
          .width('100%').height('100%').padding({ left: 12, right: 12, top: 8, bottom: 18 })
      })
    }.loop(false).indicator(this.pages().length > 1).layoutWeight(1).width('100%')
  }

  private choiceIcon(id: string): ResourceStr {
    if (id === 'onehand') return $r('app.media.ime_onehand')
    if (id === 'floating') return $r('app.media.ime_floating')
    if (id === 'split') return $r('app.media.ime_split')
    if (id === 'standard') return $r('app.media.ime_standard')
    if (id === 't9' || id === 'full') return $r('app.media.ime_keyboard')
    if (id === 'double') return $r('app.media.ime_switch')
    if (id === 'handwriting' || id === 'wubi' || id === 'stroke') return $r('app.media.ime_keyboard')
    return $r('app.media.ime_standard')
  }

  private menuChoices(): ImeMenuChoice[] {
    if (this.tab === ImeMenuTab.Input) return this.inputs
    return this.forms
  }

  private menuSwiper: SwiperController = new SwiperController()

  private pageForTab(tab: ImeMenuTab): number {
    const toolPages = Math.max(1, this.pages().length)
    if (tab === ImeMenuTab.Tools) return 0
    if (tab === ImeMenuTab.Input) return toolPages
    return toolPages + 1
  }

  private tabForPage(idx: number): ImeMenuTab {
    const toolPages = Math.max(1, this.pages().length)
    if (idx < toolPages) return ImeMenuTab.Tools
    if (idx === toolPages) return ImeMenuTab.Input
    return ImeMenuTab.Form
  }

  @Builder
  private menu() {
    Column() {
      Row() {
        ForEach(this.tabs, (title: string, i: number) => {
          Text(title).layoutWeight(1).height(28).textAlign(TextAlign.Center).fontSize(T.font(Math.round(T.menuFont * 0.88)))
            .maxLines(1).minFontSize('9vp').textOverflow({ overflow: TextOverflow.Ellipsis })
            .borderRadius(13).backgroundColor(this.tab === i ? T.key : Color.Transparent).fontColor(T.label)
            .accessibilityText(title + (this.tab === i ? '，已选中' : '')).onClick(() => {
              this.tab = i
              this.menuSwiper.changeIndex(this.pageForTab(i), true)
            })
        })
      }.height(30).width('72%').alignSelf(ItemAlign.Center).borderRadius(16).backgroundColor(T.functionKey).padding({ left: 3, right: 3 })
      Swiper(this.menuSwiper) {
        ForEach(this.pages(), (start: number) => {
          Grid() {
            ForEach(this.tools.slice(start, start + 8), (id: string) => {
              GridItem() {
                Column({ space: 5 }) {
                  ImeToolIcon({ glyph: id, iconSize: 28 })
                  Text(id === 'resize' ? '大小与位置' : id === 'customize' ? '工具栏' : imeToolLabel(id))
                    .fontSize(T.font(11)).fontColor(T.label).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
                }.width('100%').height('100%').justifyContent(FlexAlign.Center).borderRadius(14).backgroundColor(T.key)
                  .accessibilityText(imeToolLabel(id)).onClick(() => this.dispatch(ImeMenuTab.Tools, id))
              }
            })
          }.columnsTemplate('1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr').columnsGap(10).rowsGap(10)
            .width('100%').height('100%').padding({ left: 12, right: 12, top: 8, bottom: 18 })
        })
        Grid() {
          ForEach(this.inputs.slice(0, 8), (item: ImeMenuChoice) => {
            GridItem() {
              Column({ space: 5 }) {
                Image(this.choiceIcon(item.id)).width(28).height(28).objectFit(ImageFit.Contain)
                Text(item.label).width('100%').textAlign(TextAlign.Center).fontColor(T.label)
                  .fontSize(T.font(11)).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
              }.width('100%').height('100%').justifyContent(FlexAlign.Center)
                .borderRadius(14)
                .backgroundColor(item.id === this.activeInput ? T.selected : T.key)
                .accessibilityText(item.label + (item.id === this.activeInput ? '，已选中' : '，点击切换'))
                .onClick(() => this.dispatch(ImeMenuTab.Input, item.id))
            }
          }, (item: ImeMenuChoice) => item.id)
        }.columnsTemplate('1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr').columnsGap(10).rowsGap(10)
          .width('100%').height('100%').padding({ left: 12, right: 12, top: 8, bottom: 12 })
        Grid() {
          ForEach(this.forms, (item: ImeMenuChoice) => {
            GridItem() {
              Column({ space: 5 }) {
                Image(this.choiceIcon(item.id)).width(28).height(28).objectFit(ImageFit.Contain)
                Text(item.label).width('100%').textAlign(TextAlign.Center).fontColor(T.label)
                  .fontSize(T.font(12)).maxLines(1)
              }.width('100%').height('100%').justifyContent(FlexAlign.Center)
                .borderRadius(14)
                .backgroundColor(item.id === this.activeForm ? T.selected : T.key)
                .accessibilityText(item.label + (item.id === this.activeForm ? '，已选中' : '，点击切换'))
                .onClick(() => this.dispatch(ImeMenuTab.Form, item.id))
            }
          })
        }.columnsTemplate('1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr').columnsGap(10).rowsGap(10)
          .width('100%').height('100%').padding({ left: 12, right: 12, top: 8, bottom: 12 })
      }.index(this.pageForTab(this.tab)).loop(false).indicator(false).layoutWeight(1).width('100%')
        .onChange((idx: number) => { this.tab = this.tabForPage(idx) })
    }.width('100%').height(this.bodyHeight)
  }

  build() {
    Column() {
      if (!this.menuOpen && this.candidates.length > 0) {
        this.strip()
        if (this.expanded) this.gridLines()
      } else {
        this.buildToolbar()
        if (this.menuOpen) this.menu()
      }
    }.width('100%').backgroundColor(T.keyboard)
      .onAreaChange((_old: Area, area: Area) => {
        if (this.panelWidth !== Number(area.width)) {
          this.panelWidth = Number(area.width)
          this.reflow()
        }
      })
  }
}
