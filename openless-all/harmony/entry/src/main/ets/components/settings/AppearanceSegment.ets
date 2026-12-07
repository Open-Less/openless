import { Palette, Type } from '../../common/Theme';

/** Prototype track + one sliding thumb. Motion is explicitly owned by ArkUI. */
@Component
export struct AppearanceSegment {
  @Prop items: string[] = [];
  @Prop @Watch('moveThumb') selected: number = 0;
  @State private thumbIndex: number = 0;
  @State private trackWidth: number = 0;
  onSelect: (index: number) => void = () => {};

  aboutToAppear(): void { this.thumbIndex = this.selected; }
  private moveThumb(): void {
    this.getUIContext().animateTo({ duration: 260, curve: Curve.EaseInOut }, () => {
      this.thumbIndex = this.selected;
    });
  }

  build() {
    Stack({ alignContent: Alignment.Start }) {
      Row().height(34).width(this.items.length > 0 ? this.trackWidth / this.items.length : 0)
        .borderRadius(100).backgroundColor(Palette.controlSelected())
        .translate({ x: this.items.length > 0 ? this.thumbIndex * this.trackWidth / this.items.length : 0 })
      Row() {
        ForEach(this.items, (item: string, index: number) => {
          Button(item, { type: ButtonType.Normal }).height(34).layoutWeight(1)
            .fontSize(Type.caption).fontColor(index === this.selected ? Palette.text1() : Palette.text2())
            .backgroundColor(Color.Transparent).borderRadius(100)
            .accessibilitySelected(index === this.selected).onClick(() => this.onSelect(index))
        }, (item: string) => item)
      }.width('100%').onSizeChange((_old: SizeOptions, value: SizeOptions) => {
        this.trackWidth = value.width as number;
      })
    }.width('100%').padding(4).borderRadius(100).backgroundColor(Palette.control())
  }
}
