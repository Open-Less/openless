import { I18n } from '../../common/I18n';
import { Palette, Radius, Type } from '../../common/Theme';
import { PressFeedback, stopButtonKeyBubbling } from '../Kit';
import { SettingsPress, rowScale } from './SettingsPress';
import { symbolOf } from '../Icons';

/** Wireframe L1: flat duo icon, readable label, trailing live value and disclosure. */
@Component
export struct SettingsEntryRow {
  @State private feedback: PressFeedback = new PressFeedback();
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @Prop destination: string = '';
  @Prop title: string;
  @Prop subtitle: string = '';
  @Prop symbol: string = 'settings';
  @Prop color: string = '#007AFF';
  @Prop value: string = '';
  @Prop featured: boolean = false;
  @Prop showDivider: boolean = true;
  onTap: () => void = () => {};

  build() {
    Column() {
      Button({ type: ButtonType.Normal }) {
      Row({ space: 14 }) {
        Stack() {
          if (this.destination === 'settings-help' || this.destination === 'settings-about' ||
            this.destination === 'settings-privacy' || this.destination === 'settings-license' || this.destination === 'settings-advanced') {
            Image(this.destination === 'settings-help' ? $r('app.media.settings_help') :
              this.destination === 'settings-about' ? $r('app.media.settings_about') :
              this.destination === 'settings-privacy' ? $r('app.media.settings_privacy') :
              this.destination === 'settings-license' ? $r('app.media.settings_license') : $r('app.media.settings_advanced'))
              .width(26).height(26).accessibilityLevel('no')
              // Wireframe duo tile: only the glyph answers hover/press.
              .scale({ x: this.feedback.iconScale(), y: this.feedback.iconScale() })
              .animation({ duration: 140, curve: Curve.EaseOut })
          } else {
            SymbolGlyph(symbolOf(this.symbol))
              .fontSize(this.featured ? 28 : 24).fontColor([this.color]).accessibilityLevel('no')
              .scale({ x: this.feedback.iconScale(), y: this.feedback.iconScale() })
              .animation({ duration: 140, curve: Curve.EaseOut })
          }
        }
        .width(this.featured ? 52 : 32).height(this.featured ? 52 : 32)
        .backgroundColor(this.featured ? Palette.accentSoft() : Color.Transparent)
        .borderRadius(Radius.smallCard)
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
      .width('100%').constraintSize({ minHeight: this.featured ? 88 : 56 }).scale(rowScale(this.feedback))
      .padding({ left: 16, right: 16, top: 12, bottom: 12 })
      }
      .width('100%').padding(0).borderRadius(0).attributeModifier(new SettingsPress(this.feedback, this.getUIContext()))
      .accessibilityText(I18n.t(this.title, this.uiLanguage) + ' ' + I18n.t(this.value, this.uiLanguage) + ' ' + I18n.t(this.subtitle, this.uiLanguage))
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => this.onTap())
      if (this.showDivider) {
        Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: 62 })
      }
    }
    .width('100%')
  }
}
