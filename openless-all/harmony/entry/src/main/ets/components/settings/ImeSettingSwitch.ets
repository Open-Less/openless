import { Leading, Palette, Space, Type } from '../../common/Theme';

/** Native switch owns hit testing, focus and change dispatch; Preferences owns the committed value. */
@Component
export struct ImeSettingSwitch {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @Prop label: string = '';
  @Prop hint: string = '';
  @Prop @Watch('syncChecked') checked: boolean = false;
  /** Greyed-out but value-retaining state (e.g. fuzzy groups under a closed master switch). */
  @Prop disabled: boolean = false;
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
    if (this.disabled || this.pending || value === this.checked) return;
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
          .enabled(!this.pending && !this.disabled)
          .onChange((value: boolean) => { this.change(value); })
      }.width('100%').constraintSize({ minHeight: 52 })
        .opacity(this.disabled ? 0.45 : 1)
        .padding({ left: 16, right: 16, top: 10, bottom: 10 })
      Divider().color(Palette.line()).strokeWidth(0.5).opacity(0.55).margin({ left: 16 })
    }.width('100%')
  }
}
