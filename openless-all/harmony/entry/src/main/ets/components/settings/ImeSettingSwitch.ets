import { Leading, Palette, Size, Space, Type } from '../../common/Theme';

/** Native switch owns hit testing, focus and change dispatch; Preferences owns the committed value. */
@Component
export struct ImeSettingSwitch {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @Prop label: string = '';
  @Prop hint: string = '';
  @Prop @Watch('syncChecked') checked: boolean = false;
  @State private displayed: boolean = false;
  @State private pending: boolean = false;
  onToggle: (value: boolean) => Promise<boolean> = async () => false;

  aboutToAppear(): void {
    this.syncChecked();
  }

  private syncChecked(): void {
    this.displayed = this.checked;
  }

  private async change(value: boolean): Promise<void> {
    if (this.pending || value === this.checked) return;
    this.pending = true;
    try {
      if (!(await this.onToggle(value))) this.syncChecked();
    } catch (_) {
      this.syncChecked();
    } finally {
      this.pending = false;
    }
  }

  build() {
    Column() {
      Row({ space: Space.md }) {
        Column({ space: Space.xxs }) {
          Text(this.label).fontSize(Type.body).lineHeight(Leading.body).fontColor(Palette.text1())
          if (this.hint.length > 0) {
            Text(this.hint).fontSize(Type.caption).lineHeight(Leading.caption).fontColor(Palette.text3())
          }
        }.alignItems(HorizontalAlign.Start).layoutWeight(1)
        Toggle({ type: ToggleType.Switch, isOn: $$this.displayed })
          .selectedColor(Palette.accent(this.accentIndex))
          .accessibilityText(this.hint.length > 0 ? this.label + '，' + this.hint : this.label)
          .enabled(!this.pending)
          .onChange((value: boolean) => { this.change(value); })
      }.width('100%').constraintSize({ minHeight: Size.touch })
        .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.sm })
      Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: Space.md })
    }.width('100%')
  }
}
