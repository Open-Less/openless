import { cardShadow, Leading, Palette, Space, Type } from '../../common/Theme';
import { activateOnKey, CardPressModifier } from '../Kit';
import { symbolOf } from '../Icons';

/** Stable-ID native list card; timestamp is time-only under the date group. */
@Component
export struct HistoryPreviewCard {
  @Prop timestamp: string = '';
  @Prop duration: string = '';
  @Prop text: string = '';
  @Prop status: string = '';
  @Prop appName: string = '';
  @Prop hasAudio: boolean = false;
  @Prop failed: boolean = false;
  @Prop selected: boolean = false;
  onSelect: () => void = () => {};

  build() {
    Column({ space: Space.sm }) {
      Row({ space: Space.xs }) {
        Text(this.timestamp).fontSize(Type.caption).fontColor(Palette.text2()).fontFeature('"tnum" 1')
        if (this.appName.length > 0) {
          Text(this.appName).fontSize(Type.caption).fontColor(Palette.text3()).layoutWeight(1)
            .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        } else {
          Blank()
        }
        SymbolGlyph(symbolOf('chevron')).fontSize(14).fontColor([Palette.text3()])
      }.width('100%')
      Text(this.text.length > 0 ? this.text : '尚未生成文字，查看录音与详情')
        .fontSize(Type.body).lineHeight(Leading.body + 4).fontColor(Palette.text1())
        .maxLines(3).textOverflow({ overflow: TextOverflow.Ellipsis }).width('100%').textAlign(TextAlign.Start)
      Row({ space: Space.xs }) {
        Text(this.status).fontSize(Type.caption2).fontColor(this.failed ? Palette.danger() : Palette.text3())
          .layoutWeight(1).maxLines(2).textOverflow({ overflow: TextOverflow.Ellipsis })
        if (this.hasAudio) {
          SymbolGlyph(symbolOf('mic')).fontSize(12).fontColor([Palette.text3()])
        }
        if (this.duration.length > 0) {
          Text(this.duration).fontSize(Type.caption2).fontColor(Palette.text3()).fontFeature('"tnum" 1')
        }
      }.width('100%')
    }.width('100%').padding(Space.md).alignItems(HorizontalAlign.Start)
      .backgroundColor(this.selected ? Palette.accentSoft() : Palette.card()).borderRadius(22)
      .shadow(cardShadow()).border({ width: 0.5, color: this.selected ? Palette.accent() : Palette.line() })
      .attributeModifier(new CardPressModifier()).hoverEffect(HoverEffect.Highlight).focusable(true)
      .onKeyEvent((event: KeyEvent) => activateOnKey(event, () => this.onSelect()))
      .onClick(() => this.onSelect()).accessibilityGroup(true)
      .accessibilityText(this.timestamp + '，' + this.text + '，' + this.status)
  }
}
