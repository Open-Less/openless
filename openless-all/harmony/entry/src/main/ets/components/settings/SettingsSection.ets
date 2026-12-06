import { Leading, Palette, Space, Type } from '../../common/Theme';
import { Group } from '../Kit';

@Builder
function emptySection() {}

/** Prototype inset group: 13vp caption, flat 16vp card, optional quiet footer.
 * Account hero opts into 24vp. The caller owns persistence and selection.
 */
@Component
export struct SettingsSection {
  @Prop title: string = '';
  @Prop footer: string = '';
  @Prop radius: number = 16;
  @BuilderParam content: () => void = emptySection;

  build() {
    Column({ space: Space.xs }) {
      if (this.title.length > 0) {
        Text(this.title)
          .fontSize(Type.caption)
          .lineHeight(Leading.caption)
          .fontColor(Palette.text2())
          .width('100%')
          .padding({ left: 4 })
      }

      Group({ radius: this.radius, flat: true }) {
        this.content()
      }

      if (this.footer.length > 0) {
        Text(this.footer)
          .fontSize(Type.caption)
          .lineHeight(Leading.caption)
          .fontColor(Palette.text3())
          .width('100%')
          .padding({ left: 6 })
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }
}
