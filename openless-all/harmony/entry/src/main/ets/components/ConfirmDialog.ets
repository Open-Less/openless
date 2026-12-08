import { cardShadow, Leading, Motion, Palette, Space, Type } from '../common/Theme';
import { PressFeedback } from './Kit';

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
  @State private press: PressFeedback = new PressFeedback();
  onGone: () => void = () => {};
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
          .stateEffect(false).scale({ x: this.press.value('cancel'), y: this.press.value('cancel') })
          .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, 'cancel'))
          .defaultFocus(true).onClick(() => this.onCancel())
        Button(this.confirmLabel, { type: ButtonType.Normal })
          .layoutWeight(1).height(48).fontSize(Type.label).fontWeight(FontWeight.Medium)
          .fontColor(Color.White).backgroundColor(Palette.danger()).borderRadius(24)
          .stateEffect(false).scale({ x: this.press.value('confirm'), y: this.press.value('confirm') })
          .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, 'confirm'))
          .onClick(() => this.onConfirm())
      }.width('100%').margin({ top: Space.xs })
    }
    .width('90%').constraintSize({ maxWidth: 400 }).padding(Space.lg)
    .backgroundColor(Palette.card()).borderRadius(26)
    .border({ width: 0.5, color: Palette.line() }).shadow(cardShadow())
    .transition(TransitionEffect.OPACITY.combine(TransitionEffect.scale({ x: 0.96, y: 0.96 }))
      .combine(TransitionEffect.translate({ y: 12 }))
      .animation({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.Friction }))
    .onDisAppear(() => this.onGone())
    .accessibilityGroup(true)
  }
}
