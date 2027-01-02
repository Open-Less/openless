import { Leading, Palette, Space, Type } from '../../common/Theme';
import { Surface, TextButton } from '../Kit';

/** A readable full-width document. Header actions may wrap rather than squeeze text. */
@Component
export struct HistoryTextCard {
  @Prop title: string = '';
  @Prop hint: string = '';
  @Prop text: string = '';
  @Prop primary: boolean = false;
  onCopy: () => void = () => {};

  build() {
    Surface({ inset: Space.md }) {
      Column({ space: Space.md }) {
        Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center, justifyContent: FlexAlign.SpaceBetween }) {
          Text(this.title).fontSize(this.primary ? Type.section : Type.label).fontWeight(FontWeight.Medium)
            .lineHeight(this.primary ? Leading.section : Leading.label).fontColor(Palette.text1())
          TextButton({ label: '复制', symbol: 'copy', onTap: () => this.onCopy() })
        }.width('100%')
        if (this.hint.length > 0) {
          Text(this.hint).fontSize(Type.caption).lineHeight(Leading.caption).fontColor(Palette.text3()).width('100%')
        }
        Text(this.text).fontSize(Type.body).lineHeight(30).fontColor(Palette.text1())
          .copyOption(CopyOptions.LocalDevice).width('100%').textAlign(TextAlign.Start)
      }.width('100%').alignItems(HorizontalAlign.Start)
    }
  }
}
