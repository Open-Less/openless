import { I18n } from '../../common/I18n';
import { Palette, Type } from '../../common/Theme';
import { activateOnKey, PressFeedback } from '../Kit';
import { symbolOf } from '../Icons';

/** Wireframe L1: flat duo icon, readable label, trailing live value and disclosure. */
@Component
export struct SettingsEntryRow {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @State private press: PressFeedback = new PressFeedback();
  @Prop title: string;
  @Prop subtitle: string = '';
  @Prop symbol: string = 'settings';
  @Prop color: string = '#007AFF';
  @Prop icon: Resource | undefined = undefined;
  @Prop value: string = '';
  @Prop featured: boolean = false;
  @Prop showDivider: boolean = true;
  onTap: () => void = () => {};

  build() {
    Column() {
      Row({ space: 14 }) {
        Stack() {
          if (this.icon !== undefined) {
            Image(this.icon).width(this.featured ? 32 : 28).height(this.featured ? 32 : 28).objectFit(ImageFit.Contain)
          } else {
            SymbolGlyph(symbolOf(this.symbol))
              .fontSize(this.featured ? 28 : 24).fontColor([this.color])
          }
        }
        .width(this.featured ? 52 : 32).height(this.featured ? 52 : 32)
        .backgroundColor(this.featured ? Palette.accentSoft() : Color.Transparent)
        .borderRadius(16)
        Column({ space: 3 }) {
          Text(I18n.t(this.title, this.uiLanguage)).fontSize(this.featured ? 20 : 16)
            .fontWeight(this.featured ? FontWeight.Medium : FontWeight.Normal)
            .fontColor(Palette.text1()).maxLines(2)
          if (this.subtitle.length > 0) {
            Text(I18n.t(this.subtitle, this.uiLanguage)).fontSize(13).fontColor(Palette.text2()).maxLines(2)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
        }
        .alignItems(HorizontalAlign.Start).layoutWeight(1)
        if (this.value.length > 0) {
          Text(I18n.t(this.value, this.uiLanguage)).fontSize(Type.caption).fontColor(Palette.text2())
            .constraintSize({ maxWidth: 104 }).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        }
        SymbolGlyph(symbolOf('chevron')).fontSize(12).fontColor([Palette.text3()])
      }
      .width('100%').constraintSize({ minHeight: this.featured ? 88 : 56 })
      .padding({ left: 16, right: 16, top: 12, bottom: 12 })
      .scale({ x: this.press.scale, y: this.press.scale })
      .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, '', 0.985))
      .hoverEffect(HoverEffect.Highlight)
      .stateStyles({ pressed: { .opacity(0.6) }, normal: { .opacity(1) } })
      .focusable(true).accessibilityText(I18n.t(this.title, this.uiLanguage) + ' ' + I18n.t(this.value, this.uiLanguage) + ' ' + I18n.t(this.subtitle, this.uiLanguage))
      .onKeyEvent((event: KeyEvent) => activateOnKey(event, () => this.onTap()))
      .onClick(() => this.onTap())
      if (this.showDivider) {
        Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: 62 })
      }
    }
    .width('100%')
  }
}
