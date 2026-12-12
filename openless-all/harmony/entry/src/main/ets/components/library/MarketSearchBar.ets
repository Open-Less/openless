import { cardShadow, Palette, Space, Type } from '../../common/Theme';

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
        // Remove native outer margins before allocating the sibling close slot.
        .margin(0).padding(0).constraintSize({ minWidth: 0 }).flexShrink(1)
        .textFont({ size: Type.body }).placeholderFont({ size: Type.body })
        .fontColor(Palette.text1()).placeholderColor(Palette.text2())
        .searchIcon({ size: 20, color: Palette.text2() })
        .cancelButton({ style: CancelButtonStyle.INPUT, icon: { size: 20, color: Palette.text2() } })
        .backgroundColor(Palette.card()).borderRadius(24).shadow(cardShadow())
        .accessibilityText(this.placeholder)
        .onFocus(() => this.onExpand()).onChange((text: string) => this.onInput(text))
      if (this.expanded) {
        Stack() {
          Button({ type: ButtonType.Circle }) {
            Image($r('app.media.market_close')).width(18).height(18).objectFit(ImageFit.Contain)
          }.id('market-search-close').width(48).height(48).backgroundColor(Palette.card()).shadow(cardShadow())
            .transition(TransitionEffect.OPACITY.animation({ duration: this.reduceMotion ? 0 : 150 }))
            .accessibilityText('关闭搜索').onClick(() => this.onClose())
        }.width(48).height(48).flexShrink(0)
      }
    }.width('100%').padding({ top: Space.xs, bottom: Space.xs })
  }
}
