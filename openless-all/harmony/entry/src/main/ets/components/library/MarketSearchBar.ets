import { cardShadow, Palette, Size, Space, Type } from '../../common/Theme';

/** mobile nav2-bottom-search-wrap: in-field clear and independent circular close.
 * Close is visible whenever focused/expanded, including when the query is empty.
 */
@Component
export struct MarketSearchBar {
  @Prop value: string = '';
  @Prop placeholder: string = '搜索风格市场…';
  @Prop expanded: boolean = false;
  onInput: (value: string) => void = () => {};
  onExpand: () => void = () => {};
  onClose: () => void = () => {};

  build() {
    Row({ space: Space.xs }) {
      Row({ space: Space.xs }) {
        Image($r('app.media.market_search')).width(18).height(18).objectFit(ImageFit.Contain).accessibilityLevel('no')
        TextInput({ text: this.value, placeholder: this.placeholder })
          .id('market-search-input').layoutWeight(1).height(48).fontSize(Type.label)
          .fontColor(Palette.text1()).backgroundColor(Color.Transparent).padding(0)
          .onFocus(() => this.onExpand()).onChange((text: string) => this.onInput(text))
        if (this.value.length > 0) {
          Button({ type: ButtonType.Circle }) {
            Image($r('app.media.market_close')).width(12).height(12).objectFit(ImageFit.Contain)
          }.width(32).height(32).backgroundColor(Color.Transparent).accessibilityText('清除搜索内容')
            .onClick(() => this.onInput(''))
        }
      }.layoutWeight(1).height(48).padding({ left: Space.sm, right: Space.xs })
        .backgroundColor(Palette.card()).borderRadius(24).shadow(cardShadow())
      if (this.expanded) {
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.market_close')).width(18).height(18).objectFit(ImageFit.Contain)
        }.id('market-search-close').width(48).height(48).backgroundColor(Palette.card()).shadow(cardShadow())
          .accessibilityText('关闭搜索').onClick(() => this.onClose())
      }
    }.width('100%').padding({ top: Space.xs, bottom: Space.xs })
  }
}
