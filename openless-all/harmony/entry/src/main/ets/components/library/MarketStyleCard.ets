import { cardShadow, Radius, Palette, Type } from '../../common/Theme';
import { PressFeedback, stopButtonKeyBubbling } from '../Kit';
import { symbolOf } from '../Icons';

/** Exact mobile market row: no leading icon, compact title/description/author,
 * one fixed 74×32 action pill. Installation state is supplied by local Core data.
 */
@Component
export struct MarketStyleCard {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private press: PressFeedback = new PressFeedback();
  @State private actionPress: PressFeedback = new PressFeedback();
  @Prop name: string = '';
  @Prop description: string = '';
  @Prop author: string = '';
  @Prop downloads: number = 0;
  @Prop installed: boolean = false;
  @Prop active: boolean = false;
  @Prop busy: boolean = false;
  @Prop liked: boolean = false;
  @Prop likes: number = 0;
  onOpen: () => void = () => {};
  onInstall: () => void = () => {};
  onLike: () => void = () => {};

  build() {
    Stack() {
      Row({ space: 12 }) {
        Button({ type: ButtonType.Normal }) {
          Column({ space: 3 }) {
            Text(this.name).fontSize(Type.cardTitle).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
              .width('100%').maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
            Text(this.description).fontSize(Type.caption).lineHeight(18).fontColor(Palette.text2())
              .width('100%').maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
            Text(this.author + ' · 下载 ' + this.downloads.toString()).fontSize(Type.caption2).fontColor(Palette.text3())
              .width('100%').maxLines(1).margin({ top: 3 })
          }.width('100%').alignItems(HorizontalAlign.Start)
        }.layoutWeight(1).constraintSize({ minHeight: 44 }).padding(0).backgroundColor(Color.Transparent)
          .accessibilityText(this.name + '，' + this.description + '，查看详情')
          .scale({ x: this.press.scale, y: this.press.scale })
          .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event))
          .onClick(() => this.onOpen())
        Column() {
          Button({ type: ButtonType.Normal }) {
            Text(this.active ? '使用中' : (this.installed ? '已安装' : '获取'))
              .fontSize(Type.caption).fontWeight(FontWeight.Medium)
              .fontColor(this.installed ? Palette.onAccent() : Palette.accent(this.accentIndex))
              .width(74).height(32).textAlign(TextAlign.Center).borderRadius(Radius.pill)
              .backgroundColor(this.installed ? Palette.accent(this.accentIndex) : Color.Transparent)
              .border({ width: 0.75, color: Palette.accent(this.accentIndex) })
          }.width(74).height(44).padding(0).backgroundColor(Color.Transparent)
            .enabled(!this.busy && !this.installed).stateEffect(false)
            .scale({ x: this.actionPress.scale, y: this.actionPress.scale })
            .onTouch((event: TouchEvent) => this.actionPress.touch(this.getUIContext(), event, '', 0.95))
            .accessibilityText(this.installed ? this.name + '已安装' : '获取' + this.name)
            .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event)).onClick(() => this.onInstall())
          Button({ type: ButtonType.Normal }) {
            Row({ space: 4 }) {
              SymbolGlyph(symbolOf(this.liked ? 'heart_fill' : 'heart')).fontSize(16)
                .fontColor([this.liked ? Palette.accent(this.accentIndex) : Palette.text2()])
              Text(this.likes.toString()).fontSize(Type.caption)
                .fontColor(this.liked ? Palette.accent(this.accentIndex) : Palette.text2()).maxLines(1)
            }
          }.width(74).height(44).padding(0).borderRadius(Radius.pill).backgroundColor(Color.Transparent)
            .enabled(!this.busy).accessibilitySelected(this.liked)
            .accessibilityText((this.liked ? '取消点赞' : '点赞') + this.name + '，' + this.likes.toString() + ' 个赞')
            .onClick(() => this.onLike())
        }.width(74)
      }
      .width('100%').constraintSize({ minHeight: 92 }).padding({ left: 16, right: 16, top: 14, bottom: 14 })
      .backgroundColor(Palette.card()).borderRadius(Radius.card).clip(true).borderWidth(1).borderColor(Palette.surfaceEdge())
    }.width('100%').borderRadius(Radius.card).clip(false)
      .shadow(cardShadow())
  }
}
