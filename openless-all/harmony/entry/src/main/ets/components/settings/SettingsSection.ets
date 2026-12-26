import { I18n } from '../../common/I18n';
import { cardShadow, Leading, Palette, Type } from '../../common/Theme';

@Builder
function emptySection() {}

/** HTML .inset-group / .group-list. Both canvas variants use a restrained
 * contact shadow; dark resources remove it and retain the translucent edge.
 * This surface is shared by L1, L2 and provider forms, not a system list style.
 */
@Component
export struct SettingsSection {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @Prop title: string = '';
  @Prop footer: string = '';
  @State private hovered: boolean = false;
  @Prop radius: number = 24;
  @BuilderParam content: () => void = emptySection;

  build() {
    Column({ space: 8 }) {
      if (this.title.length > 0) {
        Text(I18n.t(this.title, this.uiLanguage)).fontSize(13).fontWeight(500).fontColor(Palette.text2())
          .width('100%').padding({ left: 16 })
      }

      Stack() {
        Column() {
          this.content()
        }.width('100%').alignItems(HorizontalAlign.Start)
          .backgroundColor(Palette.card()).borderWidth('1px').borderColor(this.hovered ? Palette.line() : Palette.surfaceEdge())
          .borderRadius(this.radius).clip(true)
      }.width('100%').borderRadius(this.radius).clip(false).shadow(cardShadow())
        .onHover((inside: boolean) => {
          this.getUIContext().animateTo({ duration: AppStorage.get<boolean>('reduceMotion') ? 0 : 150, curve: Curve.EaseOut }, () => {
            this.hovered = inside;
          });
        })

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
