import { cardShadow, Leading, Motion, Palette, Space, Type } from '../common/Theme';
import { CardPressModifier } from './Kit';

/** Native ArkUI content only; CustomDialogController owns modality and dismissal.
 * Shared by single-word deletion, selected deletion and dictionary clearing.
 * No default system AlertDialog frame, no nested Web dialog or fake confirmation.
 */
@CustomDialog
export struct ConfirmDialog {
  controller?: CustomDialogController;
  @Prop title: string = '';
  @Prop message: string = '';
  @Prop confirmLabel: string = '删除';
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  onCancel: () => void = () => {};
  onConfirm: () => void = () => {};

  build() {
    Column({ space: Space.md }) {
      Text(this.title).fontSize(Type.section).fontWeight(FontWeight.Bold)
        .fontColor(Palette.text1()).width('100%').textAlign(TextAlign.Center)
      Text(this.message).fontSize(Type.label).lineHeight(Leading.label)
        .fontColor(Palette.text2()).width('100%').textAlign(TextAlign.Center)
      Row({ space: Space.sm }) {
        Button('取消', { type: ButtonType.Normal })
          .layoutWeight(1).height(48).fontSize(Type.label).fontColor(Palette.text1())
          .backgroundColor(Palette.control()).borderRadius(24)
          .attributeModifier(new CardPressModifier())
          .defaultFocus(true).onClick(() => this.onCancel())
        Button(this.confirmLabel, { type: ButtonType.Normal })
          .layoutWeight(1).height(48).fontSize(Type.label).fontWeight(FontWeight.Medium)
          .fontColor(Color.White).backgroundColor(Palette.danger()).borderRadius(24)
          .attributeModifier(new CardPressModifier())
          .onClick(() => this.onConfirm())
      }.width('100%').margin({ top: Space.xs })
    }
    .width('90%').constraintSize({ maxWidth: 400 }).padding(Space.lg)
    .backgroundColor(Palette.card()).borderRadius(26)
    .border({ width: 0.5, color: Palette.line() }).shadow(cardShadow())
    .transition(TransitionEffect.OPACITY.combine(TransitionEffect.scale({ x: 0.96, y: 0.96 }))
      .combine(TransitionEffect.translate({ y: 12 }))
      .animation({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.Friction }))
    .accessibilityGroup(true)
  }
}
