import { cardShadow, Palette, Size, Space, Type } from '../../common/Theme';

/** mobile nav2-bottom-search-wrap: in-field clear and independent circular close.
 * Close is visible whenever focused/expanded, including when the query is empty.
 */
@Component
export struct MarketSearchBar {
  @Prop value: string = '';
  @Prop placeholder: string = '搜索风格市场…';
  @Prop expanded: boolean = false;
  @StorageLink('reduceMotion') private reduceMotion: boolean = false;
  onInput: (value: string) => void = () => {};
  onExpand: () => void = () => {};
  onClose: () => void = () => {};

  build() {
    Row({ space: Space.xs }) {
      Search({ value: this.value, placeholder: this.placeholder })
        .id('market-search-input').layoutWeight(1).height(48)
        .textFont({ size: Type.label }).fontColor(Palette.text1()).placeholderColor(Palette.text3())
        .searchIcon({ size: 18, color: Palette.text3() })
        .cancelButton({ style: CancelButtonStyle.INPUT, icon: { color: Palette.text3() } })
        .backgroundColor(Palette.card()).borderRadius(24).shadow(cardShadow())
        .accessibilityText(this.placeholder)
        .onFocus(() => this.onExpand()).onChange((text: string) => this.onInput(text))
      Stack() {
        if (this.expanded) {
          Button({ type: ButtonType.Circle }) {
            Image($r('app.media.market_close')).width(18).height(18).objectFit(ImageFit.Contain)
          }.id('market-search-close').width(48).height(48).backgroundColor(Palette.card()).shadow(cardShadow())
            .transition(TransitionEffect.OPACITY.animation({ duration: this.reduceMotion ? 0 : 150 }))
            .accessibilityText('关闭搜索').onClick(() => this.onClose())
        }
      }.width(48).height(48)
    }.width('100%').padding({ top: Space.xs, bottom: Space.xs })
  }
}
