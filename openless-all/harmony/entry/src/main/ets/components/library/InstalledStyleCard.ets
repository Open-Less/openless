import { curves } from '@kit.ArkUI';
import { cardShadow, Palette, Radius, Type } from '../../common/Theme';
import { PressFeedback, stopButtonKeyBubbling } from '../Kit';
import { symbolOf } from '../Icons';

/** mobile-ui-wireframe .style-card: fixed row geometry and one 68vp action slot.
 * Selection changes border/pill colour only, never card dimensions or metadata.
 */
@Component
export struct InstalledStyleCard {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private press: PressFeedback = new PressFeedback();
  @State private actionPress: PressFeedback = new PressFeedback();
  @Prop name: string = '';
  @Prop description: string = '';
  @Prop active: boolean = false;
  @Prop editing: boolean = false;
  @Prop reduceMotion: boolean = false;
  @Prop actionDelay: number = 0;
  @State private removePress: PressFeedback = new PressFeedback();
  @Prop removable: boolean = false;
  @Prop usable: boolean = true;
  @Prop disabled: boolean = false;
  onOpen: () => void = () => {};
  onUse: () => void = () => {};
  onRemove: () => void = () => {};

  build() {
    Stack() {
      Row({ space: 12 }) {
        Column() {
          SymbolGlyph(symbolOf('style')).fontSize(18).fontColor([Palette.accent()])
        }.width(36).height(36).justifyContent(FlexAlign.Center)
          .backgroundColor(Palette.accentSoft()).borderRadius(Radius.control).accessibilityLevel('no-hide-descendants')
        Button({ type: ButtonType.Normal }) {
          Column({ space: 3 }) {
            Text(this.name).fontSize(Type.cardTitle).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
              .width('100%').maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
            Text(this.description).fontSize(Type.caption).fontColor(Palette.text2()).lineHeight(18)
              .width('100%').maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
          }.width('100%').alignItems(HorizontalAlign.Start)
        }.layoutWeight(1).constraintSize({ minHeight: 44 }).padding(0).backgroundColor(Color.Transparent)
          .accessibilityText(this.name + '，' + this.description + '，查看详情')
          .stateEffect(false)
          .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event))
          .onClick(() => this.onOpen())
        Stack({ alignContent: Alignment.End }) {
          Row() {
            Button({ type: ButtonType.Normal }) {
              Text(this.disabled ? '已停用' : (this.active ? '使用中' : '使用'))
                .fontSize(Type.caption).fontWeight(FontWeight.Medium)
                .fontColor(this.active ? Palette.onAccent() : Palette.accent(this.accentIndex))
                .width(68).height(32).textAlign(TextAlign.Center)
                .backgroundColor(this.active ? Palette.accent(this.accentIndex) : Color.Transparent).borderRadius(Radius.pill)
                .border({ width: 0.75, color: Palette.accent(this.accentIndex) })
            }.width(68).height(44).padding(0).backgroundColor(Color.Transparent)
              .enabled(this.usable && !this.disabled && !this.editing).stateEffect(false)
              .scale({ x: this.actionPress.scale, y: this.actionPress.scale })
              .onTouch((event: TouchEvent) => {
                if (!this.active) {
                  this.actionPress.touch(this.getUIContext(), event, '', 0.94)
                }
              })
              .accessibilityText(this.active ? this.name + '使用中' : '使用' + this.name)
              .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
              .onClick(() => {
                if (!this.active) {
                  this.onUse()
                }
              })
          }.hitTestBehavior(this.editing ? HitTestMode.None : HitTestMode.Default)
            .accessibilityLevel(this.editing ? 'no-hide-descendants' : 'auto')
            .opacity(this.editing ? 0 : 1)
            .animation({ duration: this.reduceMotion ? 0 : 200, delay: this.reduceMotion ? 0 : this.actionDelay, curve: Curve.EaseOut })
            .scale({ x: this.editing ? 0.68 : 1, y: this.editing ? 0.68 : 1 })
            .translate({ x: this.editing ? -10 : 0 })
            .animation({ duration: this.reduceMotion ? 0 : 320, delay: this.reduceMotion ? 0 : this.actionDelay,
              curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
          Row() {
            if (this.removable) {
              Button({ type: ButtonType.Circle }) {
                Stack() {
                  Row().width(11.2).height(1.5).borderRadius(1).backgroundColor(Palette.danger())
                  Row().height(11.2).width(1.5).borderRadius(1).backgroundColor(Palette.danger())
                }.width(15).height(15).rotate({ angle: 45 })
              }.width(36).height(36).padding(0).backgroundColor('#24FF453A')
                .border({ width: 0.75, color: '#47FF453A' })
                .enabled(this.usable && this.editing).accessibilityText('移除' + this.name)
                .scale({ x: this.removePress.scale, y: this.removePress.scale })
                .onTouch((event: TouchEvent) => {
                  if (!this.reduceMotion) {
                    this.removePress.touch(this.getUIContext(), event, '', 0.88)
                  }
                })
                .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
                .onClick(() => this.onRemove())
            } else {
              Text('内置').fontSize(Type.caption).fontColor(Palette.text3()).padding({ left: 6, right: 6 })
            }
          }.hitTestBehavior(this.editing ? HitTestMode.Default : HitTestMode.None)
            .accessibilityLevel(this.editing ? 'auto' : 'no-hide-descendants')
            .opacity(this.editing ? 1 : 0)
            .animation({ duration: this.reduceMotion ? 0 : 200, delay: this.reduceMotion ? 0 : this.actionDelay, curve: Curve.EaseOut })
            .scale({ x: this.editing ? 1 : 0.42, y: this.editing ? 1 : 0.42 })
            .translate({ x: this.editing ? 0 : 8 })
            .animation({ duration: this.reduceMotion ? 0 : 320, delay: this.reduceMotion ? 0 : this.actionDelay,
              curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
        }.width(68).height(36)
      }
      .width('100%').constraintSize({ minHeight: 74 })
      .padding({ left: 16, right: 16, top: 14, bottom: 14 })
      .backgroundColor(Palette.card()).borderRadius(Radius.card).clip(true)
      .borderWidth(this.active ? 1.5 : 1).borderColor(this.active ? Palette.accent(this.accentIndex) : Palette.surfaceEdge())
      .opacity(this.disabled ? 0.6 : 1)
    }.width('100%').borderRadius(Radius.card).clip(false)
      .scale({ x: this.press.scale, y: this.press.scale })
      .shadow(cardShadow())
  }
}
