import { cardShadow, Radius, Palette } from '../../common/Theme';
import { symbolOf } from '../Icons';
import { activateOnKey, PressFeedback, stopButtonKeyBubbling } from '../Kit';

/** mobile-ui-wireframe renderNav2HistoryCardHTML: metadata and right-aligned
 * copy/delete ABOVE the transcript, with no navigation chevron or audio footer. */
@Component
export struct HistoryPreviewCard {
  @State private press: PressFeedback = new PressFeedback();
  @Prop timestamp: string = '';
  @Prop duration: string = '';
  @Prop text: string = '';
  @Prop status: string = '';
  @Prop styleName: string = '';
  @Prop appName: string = '';
  @Prop hasAudio: boolean = false;
  @Prop failed: boolean = false;
  @Prop selected: boolean = false;
  @Prop selecting: boolean = false;
  @Prop usable: boolean = true;
  onSelect: () => void = () => {};
  onCopy: () => void = () => {};
  onDelete: () => void = () => {};
  onLongPress: () => void = () => {};

  @Builder
  contextMenu() {
    Menu() {
      MenuItem({ content: '复制记录' }).enabled(this.usable).onClick(() => this.onCopy())
      MenuItem({ content: '选择记录' }).enabled(this.usable).onClick(() => this.onLongPress())
      MenuItem({ content: '删除记录' }).enabled(this.usable).contentFontColor(Palette.danger()).onClick(() => this.onDelete())
    }
  }

  build() {
    Stack() {
      Column({ space: 10 }) {
        Row({ space: 8 }) {
          if (this.selecting) {
            Checkbox()
              .select(this.selected).selectedColor(Palette.accent())
              .width(20).height(20).margin(0).enabled(this.usable)
              .accessibilityText('选择记录：' + this.timestamp)
              .onKeyEvent(stopButtonKeyBubbling)
              // Consume the child click; only onChange notifies the page owner.
              .onClick(() => {})
              .onChange((checked: boolean) => {
                if (checked !== this.selected && this.usable) this.onSelect();
              })
          }
          Text(this.timestamp).fontSize(12.5).fontWeight(FontWeight.Medium).fontColor(Palette.text2()).fontFeature('"tnum" 1')
          if (this.styleName.length > 0) {
            Text(this.styleName).fontSize(11).fontWeight(FontWeight.Medium).fontColor(Palette.accent())
              .padding({ left: 8, right: 8, top: 2, bottom: 2 }).borderRadius(Radius.pill)
              .backgroundColor(Palette.accentSoft()).maxLines(1).constraintSize({ maxWidth: '30%' })
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          if (this.duration.length > 0) {
            Text(this.duration).fontSize(11.5).fontWeight(FontWeight.Medium).fontColor(Palette.text2()).fontFeature('"tnum" 1')
              .padding({ left: 7, right: 7, top: 2, bottom: 2 }).borderRadius(Radius.pill).backgroundColor(Palette.cardAlt())
          }
          Blank()
          if (!this.selecting) {
            Button({ type: ButtonType.Circle }) {
              SymbolGlyph(symbolOf('copy')).fontSize(16).fontColor([Palette.text2()])
            }.width(30).height(30).backgroundColor(Palette.cardAlt()).stateEffect(false)
              .scale({ x: this.press.value('copy'), y: this.press.value('copy') })
              .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, 'copy', 0.88))
              .enabled(this.usable).accessibilityText('复制记录').onKeyEvent(stopButtonKeyBubbling)
              .onClick(() => this.onCopy())
            Button({ type: ButtonType.Circle }) {
              SymbolGlyph(symbolOf('trash')).fontSize(16).fontColor([Palette.danger()])
            }.width(30).height(30).backgroundColor(Palette.cardAlt()).stateEffect(false)
              .scale({ x: this.press.value('delete'), y: this.press.value('delete') })
              .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, 'delete', 0.88))
              .enabled(this.usable).accessibilityText('删除记录').onKeyEvent(stopButtonKeyBubbling)
              .onClick(() => this.onDelete())
          }
        }.width('100%')
        Text(this.text.length > 0 ? this.text : '尚未生成文字，查看录音与详情')
          .fontSize(16).lineHeight(24).fontColor(Palette.text1())
          .maxLines(3).textOverflow({ overflow: TextOverflow.Ellipsis }).width('100%').textAlign(TextAlign.Start)
        if (this.failed) {
          Text(this.status).fontSize(12).fontColor(Palette.danger()).maxLines(2)
        }
      }.width('100%').padding({ left: 16, right: 16, top: 14, bottom: 14 }).alignItems(HorizontalAlign.Start)
        .backgroundColor(this.selected ? Palette.accentSoft() : Palette.card()).borderRadius(Radius.card).clip(true)
        .border({ width: 0.5, color: this.selected ? Palette.accent() : Palette.line() })
        .scale({ x: this.press.value('card'), y: this.press.value('card') })
        .hoverEffect(HoverEffect.Highlight)
        .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, 'card', 0.98)).focusable(true)
        .onKeyEvent((event: KeyEvent) => activateOnKey(event, () => this.onSelect()))
        .onClick(() => this.onSelect())
        .bindContextMenu(this.contextMenu, ResponseType.LongPress)
        .accessibilityText(this.timestamp + '，' + this.styleName + '，' + this.duration + '，' + this.text)
    }.width('100%').borderRadius(Radius.card).clip(false)
      .shadow(cardShadow())
  }
}
