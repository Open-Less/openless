import { I18n } from '../../common/I18n';
import { Leading, Palette, Type } from '../../common/Theme';

@Builder
function emptySection() {}

/** HTML .inset-group / .group-list. Sky is translucent and flat; plain keeps
 * the prototype's restrained shadow. Dark resources remove blur tint/elevation.
 * This surface is shared by L1, L2 and provider forms, not a system list style.
 */
@Component
export struct SettingsSection {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @StorageLink('canvasStyle') canvasStyle: string = 'sky';
  @Prop title: string = '';
  @Prop footer: string = '';
  @Prop radius: number = 24;
  @BuilderParam content: () => void = emptySection;

  build() {
    Column({ space: 8 }) {
      if (this.title.length > 0) {
        Text(I18n.t(this.title, this.uiLanguage))
          .fontSize(Type.caption)
          .fontWeight(500)
          .lineHeight(Leading.caption)
          .fontColor(Palette.text2())
          .width('100%')
          .padding({ left: 16 })
      }

      Column() {
        this.content()
      }
      .width('100%')
      .alignItems(HorizontalAlign.Start)
      .backgroundColor(this.canvasStyle === 'sky' ? $r('app.color.c_settings_sky_surface') : $r('app.color.c_settings_plain_surface'))
      .borderRadius(this.radius)
      .border({ width: this.canvasStyle === 'sky' ? $r('app.float.settings_sky_border_width') : $r('app.float.settings_plain_border_width'),
        color: this.canvasStyle === 'sky' ? $r('app.color.c_settings_sky_border') : $r('app.color.c_settings_plain_border') })
      .clip(true)
      .shadow({ radius: this.canvasStyle === 'sky' ? 0 : 10, offsetX: 0, offsetY: this.canvasStyle === 'sky' ? 0 : 2,
        color: this.canvasStyle === 'sky' ? Color.Transparent : $r('app.color.c_settings_plain_shadow') })

      if (this.footer.length > 0) {
        Text(I18n.t(this.footer, this.uiLanguage))
          .fontSize(Type.caption)
          .lineHeight(Leading.caption)
          .fontColor(Palette.text3())
          .width('100%')
          .padding({ left: 16, right: 16 })
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }
}
