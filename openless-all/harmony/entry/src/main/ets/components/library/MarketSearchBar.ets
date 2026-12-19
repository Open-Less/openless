import { SymbolGlyphModifier } from '@kit.ArkUI';
import { cardShadow, Palette, Radius, Space, Type } from '../../common/Theme';
import { symbolOf } from '../Icons';

/** Native editor and a separate, full-size clear/close target. */
@Component
export struct MarketSearchBar {
  @Link value: string;
  @Prop inputId: string = 'market-search-input';
  @Prop closeId: string = 'market-search-close';
  private controller: SearchController = new SearchController();
  @Prop placeholder: string = '搜索风格市场…';
  @Prop inset: boolean = false;
  @Prop expanded: boolean = false;
  @StorageLink('reduceMotion') private reduceMotion: boolean = false;
  onInput: (value: string) => void = () => {};
  onExpand: () => void = () => {};
  onClose: () => void = () => {};

  build() {
    Row({ space: Space.xs }) {
      Search({ value: $$this.value, placeholder: this.placeholder, controller: this.controller })
        .id(this.inputId).layoutWeight(1).height(48)
        .textFont({ size: Type.body }).placeholderFont({ size: Type.body })
        .fontColor(Palette.text1()).placeholderColor(Palette.text2())
        // search.d.ts:631/369: IconOptions without src uses the system icon;
        // pass the filled magnifier explicitly via SymbolGlyphModifier.
        .searchIcon(new SymbolGlyphModifier(symbolOf('search')).fontSize(20).fontColor([Palette.text2()]))
        .cancelButton({ style: CancelButtonStyle.INVISIBLE })
        .enableKeyboardOnFocus(true)
        .backgroundColor(this.inset ? Palette.cardAlt() : Palette.glassHi()).borderRadius(Radius.pill).shadow(cardShadow())
        .accessibilityText(this.placeholder)
        .onFocus(() => {
          this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 180, curve: Curve.Friction }, () => {
            this.onExpand();
          });
        })
        .onChange((text: string) => this.onInput(text))
        .onSubmit(() => this.controller.stopEditing())
      if (this.expanded || this.value.length > 0) {
        Button({ type: ButtonType.Circle }) {
          SymbolGlyph(symbolOf('close')).fontSize(18).fontColor([Palette.text1()])
        } // search icon itself is fixed on the Search above, not this button.id(this.closeId).width(48).height(48).flexShrink(0).backgroundColor(Palette.card()).shadow(cardShadow())
          .transition(TransitionEffect.scale({ x: 0.45, y: 0.45 }).combine(TransitionEffect.OPACITY)
            .animation({ duration: this.reduceMotion ? 0 : 210, curve: Curve.Friction }))
          .accessibilityText(this.value.length > 0 ? '清空搜索' : '关闭搜索').onClick(() => {
            this.controller.stopEditing();
            this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 180, curve: Curve.Friction }, () => {
              this.onClose();
            });
          })
      }
    }.width('100%').height(64).flexShrink(0).backgroundColor(Color.Transparent)
  }
}
