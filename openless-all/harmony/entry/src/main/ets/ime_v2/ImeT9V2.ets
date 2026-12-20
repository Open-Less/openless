import { ImeThemeV2 } from './ImeThemeV2'

const GROUPS: string[] = ['空格', '分词', 'ABC', 'DEF', 'GHI', 'JKL', 'MNO', 'PQRS', 'TUV', 'WXYZ']
const MATRIX: number[][] = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]

@Component
export struct ImeT9V2 {
  @Prop split: boolean = false
  @Prop busy: boolean = false
  @Prop enterLabel: string = '回车'
  @State private swapped: boolean = false
  @State private recording: boolean = false
  @State private inset: number = 3
  @State private uiScale: number = 1
  @LocalStorageProp('keyFontSize') keyFont: number = 22
  @LocalStorageProp('holdDelay') hold: number = 350
  @LocalStorageProp('swipeDistance') distance: number = 26

  onKey: (value: string, literal: boolean) => void = () => {}
  onBackspace: () => void = () => {}
  onEnter: () => void = () => {}
  onSpace: () => void = () => {}
  onSwitchMode: () => void = () => {}
  onOpenPanel: (panel: string) => void = () => {}
  onClearComposition: () => void = () => {}
  onVoice: (phase: string) => void = () => {}
  onModeAnchor: (x: number, y: number, w: number) => void = () => {}

  private tapCell(n: number, numeric: boolean): void {
    if (this.busy || this.recording) return
    if (numeric) this.onKey(n.toString(), true)
    else if (n === 0) this.onSpace()
    else this.onKey(n === 1 ? "'" : n.toString(), false)
  }

  private finishVoice(phase: string): void {
    if (!this.recording) return
    this.recording = false
    this.onVoice(phase)
  }

  private cellSize(numeric: boolean): string {
    return ImeThemeV2.font(this.keyFont * (numeric ? 0.86 : this.split ? 0.56 : 0.74), this.uiScale)
  }

  @Builder
  private cell(n: number, numeric: boolean) {
    Stack() {
      Stack() {
        Text(numeric ? n.toString() : GROUPS[n])
          .fontSize(this.cellSize(numeric)).minFontSize('7vp').maxFontSize(this.cellSize(numeric))
          .fontColor(ImeThemeV2.label).maxLines(1)
          .offset({ y: !numeric && n !== 1 ? 2 * this.uiScale : 0 })
        if (!numeric && n !== 1) {
          Text(n.toString()).fontSize(ImeThemeV2.font(9.3, this.uiScale)).fontColor(ImeThemeV2.hintSecondary)
            .width('100%').textAlign(TextAlign.End).padding({ right: 3 }).position({ x: 0, y: 1 })
        }
      }
      .borderRadius(ImeThemeV2.keyRadius).width('100%').height('100%').backgroundColor(ImeThemeV2.key)
    }
    .height('100%').layoutWeight(1).padding(this.inset)
    .gesture(GestureGroup(GestureMode.Exclusive,
      PanGesture({ direction: PanDirection.Up, distance: this.distance })
        .onActionStart(() => this.tapCell(n, true)),
      LongPressGesture({ duration: this.hold, repeat: false })
        .onAction(() => {
          if (numeric || n !== 0) {
            this.tapCell(n, true)
          } else if (!this.busy && !this.recording) {
            this.recording = true
            this.onVoice('start')
          }
        })
        .onActionEnd(() => {
          if (!numeric && n === 0) this.finishVoice('end')
        })
        .onActionCancel(() => {
          if (!numeric && n === 0) this.finishVoice('cancel')
        }),
      TapGesture().onAction(() => this.tapCell(n, numeric))
    ))
  }

  private dispatch(code: string): void {
    if (this.busy || this.recording) return
    switch (code) {
      case 'modes': this.onOpenPanel('modes'); break
      case '符号': this.onOpenPanel('symbols'); break
      case '123': this.onOpenPanel('numbers'); break
      case '🌐': this.onOpenPanel('systemIme'); break
      case '表情': this.onOpenPanel('emoji'); break
      case '中/英': this.onSwitchMode(); break
      case '模式': this.onOpenPanel('modes'); break
      case '⌫': this.onBackspace(); break
      case '重输':
      case '清空': this.onClearComposition(); break
      case 'enter': this.onEnter(); break
      default: this.onKey(code, true)
    }
  }

  private actionSize(code: string): string {
    return ImeThemeV2.font(code === '123' ? 13 : code.length === 1 || code === '🌐' ? 20 :
      this.split ? 12 : 15, this.uiScale)
  }

  @Builder
  private actionLabel(code: string) {
    Text(code === 'enter' ? this.enterLabel : code)
      .fontSize(this.actionSize(code)).minFontSize('7vp').maxFontSize(this.actionSize(code)).maxLines(1)
      .fontColor(code === 'enter' ? ImeThemeV2.onAccent : ImeThemeV2.label)
      .width('100%').height('100%').textAlign(TextAlign.Center)
      .backgroundColor(code === 'enter' ? ImeThemeV2.accent :
        code === '。' ? ImeThemeV2.key : ImeThemeV2.functionKey).borderRadius(ImeThemeV2.keyRadius)
      .hitTestBehavior(HitTestMode.None)
  }

  @Builder
  private actionKey(code: string, units: number = 1) {
    if (code === '中/英') {
      Stack() {
        this.actionLabel(code)
      }
      .layoutWeight(units).width('100%').height('100%').padding(this.inset)
      .onAreaChange((_old: Area, area: Area) => {
        this.onModeAnchor(Number(area.globalPosition.x), Number(area.globalPosition.y), Number(area.width))
      })
      .hitTestBehavior(HitTestMode.Block)
      .gesture(GestureGroup(GestureMode.Exclusive,
        LongPressGesture({ duration: this.hold, repeat: false })
          .onAction(() => this.dispatch('modes')),
        PanGesture({ direction: PanDirection.Up, distance: this.distance })
          .onActionStart(() => this.dispatch('modes')),
        TapGesture().onAction(() => this.dispatch(code))
      ))
    } else {
      Stack() {
        this.actionLabel(code)
      }
      .layoutWeight(units).width('100%').height('100%').padding(this.inset)
      .hitTestBehavior(HitTestMode.Block)
      .onClick(() => this.dispatch(code))
    }
  }

  @Builder
  private punctuationRail() {
    Column() {
      Column() {
        ForEach(['，', '。', '？', '！'], (mark: string, idx: number) => {
          Stack() {
            Text(mark)
              .fontSize(this.actionSize(mark)).minFontSize('7vp').maxFontSize(this.actionSize(mark)).maxLines(1)
              .fontColor(ImeThemeV2.label).width('100%').height('100%').textAlign(TextAlign.Center)
          }
          .layoutWeight(1).width('100%')
          .border(idx > 0 ? { width: { top: 0.5 }, color: ImeThemeV2.separator } : { width: 0 })
          .onClick(() => this.dispatch(mark))
        }, (mark: string) => mark)
      }
      .width('100%').layoutWeight(3).margin(this.inset)
      .backgroundColor(ImeThemeV2.functionKey).borderRadius(ImeThemeV2.keyRadius).clip(true)
      this.actionKey('符号')
    }.height('100%').layoutWeight(this.split ? 0.85 : 1.05)
  }

  @Builder
  private gridRows(numeric: boolean) {
    ForEach(MATRIX, (digits: number[]) => {
      Row() {
        ForEach(digits, (n: number) => {
          this.cell(n, numeric)
        }, (n: number) => n.toString())
      }.width('100%').layoutWeight(1)
    }, (digits: number[]) => digits[0].toString())
  }

  @Builder
  private thumb(leftSide: boolean) {
    Column() {
      if (leftSide !== this.swapped) {
        this.gridRows(true)
      } else {
        this.gridRows(false)
      }
      Row() {
        if (leftSide) {
          this.actionKey('中/英')
          this.actionKey('🌐')
        }
        if (leftSide !== this.swapped) {
          this.cell(0, true)
        } else {
          this.cell(0, false)
        }
        if (!leftSide) {
          this.actionKey('。')
          this.actionKey('表情')
          this.actionKey('123')
        }
      }.width('100%').layoutWeight(1)
    }.height('100%').layoutWeight(2.4)
  }

  build() {
    Row() {
      this.punctuationRail()
      if (this.split) {
        this.thumb(true)
        Stack() {
          Text('⇄\n互换').fontSize(ImeThemeV2.font(13, this.uiScale)).textAlign(TextAlign.Center)
            .width('100%').maxLines(2).fontColor(ImeThemeV2.secondary)
        }
        .layoutWeight(0.95).height('100%').padding({ left: 2, right: 2, top: 1, bottom: 1 })
        .hitTestBehavior(HitTestMode.Block)
        .gesture(TapGesture().onAction(() => {
          if (!this.busy && !this.recording) this.swapped = !this.swapped
        }))
        this.thumb(false)
      } else {
        Column() {
          this.gridRows(false)
          Row() {
            this.actionKey('中/英')
            this.cell(0, false)
            this.actionKey('123')
          }.width('100%').layoutWeight(1)
        }.height('100%').layoutWeight(2.9)
      }
      Column() {
        this.actionKey('⌫')
        this.actionKey(this.split ? '清空' : '重输')
        this.actionKey('enter', 2)
      }.height('100%').layoutWeight(this.split ? 1 : 1.05)
    }
    .width('100%').height('100%').backgroundColor(ImeThemeV2.surface)
    .onAreaChange((_old: Area, area: Area) => {
      this.uiScale = ImeThemeV2.bodyScale(Number(area.width), Number(area.height))
      this.inset = 3
    })
  }
}
