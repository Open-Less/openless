import { Palette } from '../../common/Theme';
import { CardPressModifier } from '../Kit';
import { HistoryEntry } from '../../data/Types';

export const DATE_OPTIONS: string[] = ['全部时间', '今天', '近 7 天', '近 30 天', '自定义范围'];

function dayOffset(date: Date, days: number): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days);
}

@Component
export struct HistoryDateFilter {
  @Prop entries: HistoryEntry[] = [];
  initialMode: number = 0;
  initialStart: Date = new Date();
  initialEnd: Date = new Date();
  onClose: () => void = () => {};
  onApply: (mode: number, start: Date, end: Date) => void = () => {};
  @State private mode: number = 0;
  @State private start: Date = new Date();
  @State private end: Date = new Date();
  @StorageLink('reduceMotion') reduceMotion: boolean = false;

  aboutToAppear(): void {
    this.mode = this.initialMode;
    this.start = dayOffset(this.initialStart, 0);
    this.end = dayOffset(this.initialEnd, 0);
  }

  private invalid(): boolean {
    return this.mode === 4 && this.start.getTime() > this.end.getTime();
  }

  private rangeStart(today: Date): Date {
    return this.mode === 4 ? this.start : dayOffset(today, this.mode === 3 ? -29 : this.mode === 2 ? -6 : 0);
  }

  private count(): number {
    if (this.mode === 0) return this.entries.length;
    const today = new Date();
    const from = this.rangeStart(today).getTime();
    const until = dayOffset(this.mode === 4 ? this.end : today, 1).getTime();
    return this.entries.filter((entry: HistoryEntry) => {
      const time = new Date(entry.createdAt).getTime();
      return time >= from && time < until;
    }).length;
  }

  @Builder
  tile(index: number) {
    Button({ type: ButtonType.Normal }) {
      Row({ space: 8 }) {
        Text(DATE_OPTIONS[index]).fontSize(14.5).fontWeight(500).layoutWeight(1)
          .fontColor(this.mode === index ? Palette.accent() : Palette.text1())
        Stack() {
          if (this.mode === index) {
            Image($r('app.media.subpage_check')).width(13).height(13).fillColor(Color.White)
          }
        }.width(22).height(22).borderRadius(11).borderWidth(1.5)
          .borderColor(this.mode === index ? Palette.accent() : Palette.line())
          .backgroundColor(this.mode === index ? Palette.accent() : Color.Transparent)
      }.width('100%')
    }.layoutWeight(1).constraintSize({ minHeight: 54 }).padding({ left: 12, right: 12, top: 10, bottom: 10 })
      .borderRadius(16).borderWidth(1).borderColor(this.mode === index ? $r('app.color.subpage_edge') : Palette.line())
      .backgroundColor(this.mode === index ? $r('app.color.subpage_soft') : Palette.card())
      .stateEffect(false).attributeModifier(new CardPressModifier(1, false, 0.95, 0.95))
      .accessibilitySelected(this.mode === index)
      .onClick(() => {
        this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 240, curve: Curve.Friction }, () => {
          this.mode = index;
        });
      })
  }

  private label(date: Date): string {
    return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
  }

  @Builder
  dateRow(first: boolean) {
    Row() {
      Text(first ? '开始日期' : '结束日期').fontSize(14.5).fontColor(Palette.text1())
      Blank()
      Button(this.label(first ? this.start : this.end), { type: ButtonType.Normal })
        .fontSize(14).fontFamily('monospace').fontColor(Palette.text1()).height(36).borderRadius(10)
        .borderWidth(0.75).borderColor(Palette.line()).backgroundColor(Palette.bg())
        .onClick(() => {
          this.getUIContext().showDatePickerDialog({
            start: new Date(2000, 0, 1), end: new Date(2100, 11, 31), selected: first ? this.start : this.end,
            onDateAccept: (value: Date) => {
              if (first) this.start = dayOffset(value, 0);
              else this.end = dayOffset(value, 0);
            }
          });
        })
    }.width('100%')
  }

  build() {
    Column({ space: 14 }) {
      Row() {
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.subpage_close')).width(18).height(18).fillColor(Palette.text1())
        }.width(44).height(44).backgroundColor(Palette.card()).borderWidth(0.75).borderColor(Palette.surfaceEdge())
          .shadow({ radius: 10, offsetY: 2, color: '#140F172A' }).stateEffect(false)
          .attributeModifier(new CardPressModifier(1, false, 0.92, 0.92))
          .accessibilityText('关闭').onClick(() => this.onClose())
        Text('按日期筛选').layoutWeight(1).textAlign(TextAlign.Center).fontWeight(600).fontSize(17).fontColor(Palette.text1())
        Blank().width(44)
      }.width('100%')
      Column({ space: 10 }) {
        Row({ space: 10 }) { this.tile(0); this.tile(1) }.width('100%')
        Row({ space: 10 }) { this.tile(2); this.tile(3) }.width('100%')
        Row({ space: 10 }) { this.tile(4); Blank().layoutWeight(1) }.width('100%')
      }
      if (this.mode === 4) {
        Column({ space: 10 }) {
          this.dateRow(true)
          this.dateRow(false)
        }.padding({ left: 14, right: 14, top: 12, bottom: 12 }).borderRadius(16)
          .borderWidth(0.5).borderColor(Palette.line()).backgroundColor(Palette.card()).transition(TransitionEffect.OPACITY)
      }
      Text(this.invalid() ? '开始日期不能晚于结束日期' : `当前范围匹配 ${this.count()} 条记录`)
        .fontSize(12).fontWeight(this.invalid() ? 600 : 400).fontColor(this.invalid() ? Palette.danger() : Palette.text2())
      Row({ space: 10 }) {
        Button('重置', { type: ButtonType.Normal }).layoutWeight(1).height(46).borderRadius(14).fontSize(15).fontWeight(600)
          .borderWidth(0.75).borderColor(Palette.line()).backgroundColor(Color.Transparent).fontColor(Palette.text1())
          .onClick(() => this.onApply(0, new Date(), new Date()))
        Button('应用筛选', { type: ButtonType.Normal }).layoutWeight(1.5).height(46).borderRadius(14).fontSize(15).fontWeight(600)
          .backgroundColor(Palette.accent()).fontColor(Color.White).enabled(!this.invalid()).onClick(() => {
            const today = new Date();
            this.onApply(this.mode, this.rangeStart(today), this.mode === 4 ? this.end : today);
          })
      }.width('100%')
    }.width('100%')
  }
}
