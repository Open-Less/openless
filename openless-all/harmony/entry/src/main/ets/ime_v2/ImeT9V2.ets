const GROUPS: string[] = ['空格', '分词', 'ABC', 'DEF', 'GHI', 'JKL', 'MNO', 'PQRS', 'TUV', 'WXYZ']
const MATRIX: number[][] = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]

@Component
export struct ImeT9V2 {
  @Prop split: boolean = false
  @Prop busy: boolean = false
  @Prop enterLabel: string = '回车'
  @State private swapped: boolean = false
  @State private recording: boolean = false
  @State private inset: number = 1.5

  onKey: (value: string, literal: boolean) => void = () => {}
  onBackspace: () => void = () => {}
  onEnter: () => void = () => {}
  onSpace: () => void = () => {}
  onSwitchMode: () => void = () => {}
  onOpenPanel: (panel: string) => void = () => {}
  onClearComposition: () => void = () => {}
  onVoice: (phase: string) => void = () => {}

  private tapCell(n: number, numeric: boolean): void {
    if (numeric) this.onKey(n.toString(), true)
    else if (n === 0) this.onSpace()
    else this.onKey(n === 1 ? "'" : n.toString(), false)
  }

  private finishVoice(phase: string): void {
    if (!this.recording) return
    this.recording = false
    this.onVoice(phase)
  }

  @Builder
  private cell(n: number, numeric: boolean) {
    Stack() {
      Column() {
        if (!numeric && (!this.split || n === 0)) {
          Text(n.toString()).fontSize(11).fontColor('#677384')
        }
        Text(numeric ? n.toString() : GROUPS[n])
          .fontSize(numeric ? 22 : this.split ? 13 : 18)
          .fontColor('#202631').maxLines(1)
      }
      .justifyContent(FlexAlign.Center).borderRadius(6)
      .width('100%').height('100%').backgroundColor('#FFFFFF')
    }
    .height('100%').layoutWeight(1).padding(this.split ? 1 : this.inset)
    .gesture(GestureGroup(GestureMode.Exclusive,
      PanGesture({ direction: PanDirection.Up, distance: 9 })
        .onActionStart(() => this.onKey(n.toString(), true)),
      LongPressGesture({ duration: 350, repeat: false })
        .onAction(() => {
          if (numeric || n !== 0) {
            this.onKey(n.toString(), true)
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
    switch (code) {
      case '符号': this.onOpenPanel('symbols'); break
      case '123': this.onOpenPanel('numbers'); break
      case '🌐': this.onOpenPanel('systemIme'); break
      case '表情': this.onOpenPanel('emoji'); break
      case '中/英': this.onSwitchMode(); break
      case '⌫': this.onBackspace(); break
      case '重输':
      case '清空': this.onClearComposition(); break
      case 'enter': this.onEnter(); break
      default: this.onKey(code, true)
    }
  }

  @Builder
  private actionKey(code: string, units: number = 1) {
    Stack() {
      Text(code === 'enter' ? this.enterLabel : code)
        .fontSize(this.split ? 13 : 16).maxLines(1)
        .fontColor(code === 'enter' ? '#FFFFFF' : '#202631')
        .width('100%').height('100%').textAlign(TextAlign.Center)
        .backgroundColor(code === 'enter' ? '#16865F' : '#D1D7DF').borderRadius(6)
    }
    .layoutWeight(units).width('100%').height('100%').padding(this.split ? 1 : this.inset)
    .gesture(GestureGroup(GestureMode.Exclusive,
      LongPressGesture({ duration: 350, repeat: false })
        .onAction(() => {
          if (code === '中/英') this.onOpenPanel('modes')
          else this.dispatch(code)
        }),
      PanGesture({ direction: PanDirection.Up, distance: 9 })
        .onActionStart(() => {
          if (code === '中/英') this.onOpenPanel('modes')
        }),
      TapGesture().onAction(() => this.dispatch(code))
    ))
  }

  @Builder
  private punctuationRail() {
    Column() {
      Stack() {
        Column() {
          ForEach(['，', '。', '？', '！'], (mark: string) => {
            Text(mark).fontSize(17).fontColor('#202631')
              .width('100%').layoutWeight(1).textAlign(TextAlign.Center)
              .onClick(() => this.onKey(mark, true))
          }, (mark: string) => mark)
        }.width('100%').height('100%').backgroundColor('#FFFFFF').borderRadius(6)
      }.width('100%').layoutWeight(3).padding(this.split ? 1 : this.inset)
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
          Text('⇄\n互换').fontSize(13).textAlign(TextAlign.Center)
            .width('100%').height('100%').borderRadius(6)
            .fontColor('#465465').backgroundColor('#D1D7DF')
        }
        .layoutWeight(0.95).height('100%').padding({ left: 2, right: 2, top: 1, bottom: 1 })
        .onClick(() => {
          if (!this.busy && !this.recording) this.swapped = !this.swapped
        })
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
    .width('100%').height('100%')
    .onAreaChange((_old: Area, area: Area) => {
      this.inset = Math.max(1.5, Number(area.width) / 300)
    })
  }
}
