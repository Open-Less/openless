import { Palette, Type } from '../../common/Theme';

/** Exact .nav2-dev-field / label / input-box geometry from the wireframe. */
@Component
export struct ModelFormField {
  @Prop label: string = '';
  @Prop hint: string = '';
  @Prop placeholder: string = '';
  @Prop value: string = '';
  @Prop secret: boolean = false;
  @Prop outlined: boolean = false;
  onInput: (value: string) => void = (value: string) => {};

  build() {
    Column({ space: 6 }) {
      Row({ space: 8 }) {
        Text(this.label).fontSize(Type.actionMessage).fontWeight(600).fontColor(Palette.text2()).layoutWeight(1)
        if (this.hint.length > 0) {
          Text(this.hint).fontSize(Type.caption2).fontColor(Palette.text3()).textAlign(TextAlign.End).layoutWeight(1)
        }
      }.width('100%').padding({ left: 4 })
      TextInput({ text: this.value, placeholder: this.placeholder })
        .type(this.secret ? InputType.Password : InputType.Normal)
        .showPasswordIcon(this.secret)
        .fontSize(Type.languageTile).fontFamily('monospace').fontColor(Palette.text1()).placeholderColor(Palette.text3())
        .backgroundColor(Palette.cardAlt()).borderRadius(14).height(46)
        .border({ width: 0.75, color: Palette.line(), radius: this.outlined ? 14 : undefined })
        .padding({ left: 12, right: 12 }).width('100%')
        .onChange((value: string) => this.onInput(value))
    }.width('100%').alignItems(HorizontalAlign.Start)
  }
}
