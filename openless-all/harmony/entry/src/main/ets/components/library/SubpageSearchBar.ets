import { curves } from '@kit.ArkUI';
import { cardShadow, Palette } from '../../common/Theme';

@Component
export struct SubpageSearchBar {
  @Link value: string;
  @Prop inputId: string = '';
  @Prop closeId: string = '';
  @Prop placeholder: string = '';
  @Prop expanded: boolean = false;
  @Prop immersive: boolean = false;
  @StorageLink('reduceMotion') private reduceMotion: boolean = false;
  onInput: (value: string) => void = () => {};
  onExpand: () => void = () => {};
  onEmptyBlur: () => void = () => {};
  onClose: () => void = () => {};

  private open(): boolean {
    return this.expanded || this.value.length > 0;
  }

  build() {
    Row() {
      Row({ space: 8 }) {
        Image($r('app.media.market_search')).width(18).height(18).flexShrink(0)
          .objectFit(ImageFit.Contain).fillColor($r('app.color.subpage_secondary'))
        TextInput({ text: $$this.value, placeholder: this.placeholder })
          .id(this.inputId).layoutWeight(1).height(46).padding(this.immersive ? 2 : 0)
          .borderRadius(this.immersive ? 0 : undefined)
          .fontSize(16).placeholderFont({ size: 16 })
          .fontColor($r('app.color.subpage_ink')).placeholderColor($r('app.color.subpage_secondary'))
          .enterKeyType(EnterKeyType.Search)
          .backgroundColor(Color.Transparent).accessibilityText(this.placeholder)
          .onBlur(() => { if (!this.value) this.onEmptyBlur(); })
          .onFocus(() => this.onExpand()).onChange((text: string) => this.onInput(text))
          .onSubmit(() => this.getUIContext().getFocusController().clearFocus())
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.subpage_close')).width(12).height(12)
        }.width(this.value ? 24 : 0).height(24).backgroundColor($r('app.color.subpage_clear'))
          .opacity(this.value ? 1 : 0).scale({ x: this.value ? 1 : 0.55, y: this.value ? 1 : 0.55 })
          .animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
          .enabled(!!this.value).accessibilityLevel(this.value ? 'yes' : 'no-hide-descendants')
          .accessibilityText('清除').onClick(() => {
            this.value = '';
            this.onInput('');
            this.getUIContext().getFocusController().requestFocus(this.inputId);
          })
      }.layoutWeight(1).height(48).padding({ left: 14, right: 14 }).borderRadius(24)
        .backgroundColor(this.immersive ? Color.Transparent : $r('app.color.subpage_glass'))
        .backgroundEffect(this.immersive ? { radius: 22, saturation: 1.6, brightness: 1,
          color: $r('app.color.subpage_glass') } : undefined)
        .linearGradient(this.immersive ? { angle: 180, colors: [['#18FFFFFF', 0], ['#00FFFFFF', 0.48]] } : undefined)
        .borderWidth(0.75).borderColor(this.immersive ? { top: '#85FFFFFF', left: Palette.glassEdge(),
          right: Palette.glassEdge(), bottom: Palette.glassEdge() } : Palette.glassEdge())
        .shadow(cardShadow()).onClick(() => this.getUIContext().getFocusController().requestFocus(this.inputId))
      // Keep the circle mounted while its layout slot collapses in either direction.
      Stack({ alignContent: Alignment.End }) {
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.subpage_close')).width(18).height(18)
        }.id(this.closeId).width(48).height(48).backgroundColor($r('app.color.subpage_glass'))
          .borderWidth(0.75).borderColor(Palette.glassEdge()).shadow(cardShadow())
          .opacity(this.open() ? 1 : 0).animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
          .translate({ x: this.open() ? 0 : -20 }).scale({ x: this.open() ? 1 : 0.55, y: this.open() ? 1 : 0.55 })
          .animation({ duration: this.reduceMotion ? 0 : 360, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
          .enabled(this.open()).accessibilityText('关闭搜索').onClick(() => {
            this.onClose();
          })
      }.width(this.open() ? 58 : 0).height(48).clip(false)
        .flexShrink(this.immersive ? 0 : undefined)
        .animation({ duration: this.reduceMotion ? 0 : 340, curve: curves.cubicBezierCurve(0.32, 0.72, 0, 1) })
        .hitTestBehavior(this.open() ? HitTestMode.Default : HitTestMode.None)
        .accessibilityLevel(this.open() ? 'auto' : 'no-hide-descendants')
    }.width('100%').height(64).flexShrink(0)
  }
}
