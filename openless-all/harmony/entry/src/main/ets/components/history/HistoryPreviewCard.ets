import { Radius, Palette } from '../../common/Theme';
import { activateOnKey, CheckMark, PressFeedback, stopButtonKeyBubbling } from '../Kit';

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
      if (this.selecting) {
        MenuItem({ content: this.selected ? '取消选择' : '选择记录' }).enabled(this.usable).onClick(() => this.onSelect())
      } else {
        MenuItem({ content: '复制记录' }).enabled(this.usable).onClick(() => this.onCopy())
        MenuItem({ content: '选择记录' }).enabled(this.usable).onClick(() => this.onLongPress())
        MenuItem({ content: '删除记录' }).enabled(this.usable).contentFontColor(Palette.danger()).onClick(() => this.onDelete())
      }
    }
  }

  @StorageLink('reduceMotion') reduceMotion: boolean = false;

  build() {
    Row() {
      Stack({ alignContent: Alignment.Start }) {
        Stack() {
          Checkbox().shape(CheckBoxShape.CIRCLE)
            .select(this.selected).selectedColor(Palette.accent()).mark({ strokeColor: Color.Transparent })
            .width(24).height(24).margin(0).enabled(this.usable).unselectedColor(Palette.lineStrong())
            .accessibilityText('选择记录：' + this.timestamp)
            .onKeyEvent(stopButtonKeyBubbling)
            .onChange((checked: boolean) => {
              if (this.selecting && checked !== this.selected && this.usable) this.onSelect();
            })
          if (this.selected) {
            CheckMark({ iconSize: 13 }).hitTestBehavior(HitTestMode.None)
          }
        }.width(24).height(24)
      }.width(this.selecting ? 34 : 0).height(44).clip(true)
        .translate({ x: this.selecting ? 0 : -8 })
        .opacity(this.selecting ? 1 : 0).enabled(this.selecting)
        .accessibilityLevel(this.selecting ? 'yes' : 'no-hide-descendants')
        .animation({ duration: this.reduceMotion ? 0 : 260, delay: this.selecting && !this.reduceMotion ? 110 : 0, curve: Curve.Friction })
      Column({ space: 10 }) {
        Row({ space: 8 }) {
          Text(this.timestamp).fontSize(12.5).fontWeight(600).fontColor($r('app.color.subpage_secondary')).fontFeature('"tnum" 1')
          if (this.styleName.length > 0) {
            Text(this.styleName).fontSize(11).fontWeight(600).fontColor(Palette.accent())
              .padding({ left: 8, right: 8, top: 2, bottom: 2 }).borderRadius(Radius.pill)
              .backgroundColor($r('app.color.subpage_soft')).maxLines(1).constraintSize({ maxWidth: '30%' }).flexShrink(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          if (this.duration.length > 0) {
            Text(this.duration).fontSize(11.5).fontWeight(FontWeight.Medium).fontColor($r('app.color.subpage_secondary')).fontFeature('"tnum" 1')
              .padding({ left: 7, right: 7, top: 2, bottom: 2 }).borderRadius(Radius.pill).backgroundColor('#1A787880')
          }
          Blank()
          if (!this.selecting) {
            Row({ space: 4 }) {
            Button({ type: ButtonType.Circle }) {
              Image($r('app.media.history_copy')).width(13.5).height(13.5).fillColor($r('app.color.subpage_secondary'))
            }.width(30).height(30).backgroundColor('#17787880').stateEffect(false)
              .scale({ x: this.press.value('copy'), y: this.press.value('copy') })
              .onTouch((event: TouchEvent) => {
                event.stopPropagation();
                this.press.touch(this.getUIContext(), event, 'copy', 0.88);
              })
              .enabled(this.usable).accessibilityText('复制记录').onKeyEvent(stopButtonKeyBubbling)
              .onClick(() => this.onCopy())
            Button({ type: ButtonType.Circle }) {
              Image($r('app.media.history_delete')).width(13.5).height(13.5).fillColor($r('app.color.subpage_secondary'))
            }.width(30).height(30).backgroundColor('#17787880').stateEffect(false)
              .scale({ x: this.press.value('delete'), y: this.press.value('delete') })
              .onTouch((event: TouchEvent) => {
                event.stopPropagation();
                this.press.touch(this.getUIContext(), event, 'delete', 0.88);
              })
              .enabled(this.usable).accessibilityText('删除记录').onKeyEvent(stopButtonKeyBubbling)
              .onClick(() => this.onDelete())
            }.flexShrink(0).transition(TransitionEffect.OPACITY.combine(TransitionEffect.scale({ x: 0.75, y: 0.75 }))
              .animation({ duration: this.reduceMotion ? 0 : 160, curve: Curve.EaseOut }))
          }
        }.width('100%').constraintSize({ minHeight: 30 })
        Text(this.text.length > 0 ? this.text : '尚未生成文字，查看录音与详情')
          .fontSize(16).lineHeight(24).fontColor($r('app.color.subpage_ink'))
          .maxLines(3).textOverflow({ overflow: TextOverflow.Ellipsis }).width('100%').textAlign(TextAlign.Start)
        if (this.failed) {
          Row({ space: 5 }) {
            Image($r('app.media.history_alert')).width(12).height(12).fillColor($r('app.color.subpage_danger'))
            Text(this.status).fontSize(11.5).fontWeight(600).fontColor($r('app.color.subpage_danger')).maxLines(2)
          }.padding({ left: 9, right: 9, top: 3, bottom: 3 }).borderRadius(Radius.pill).backgroundColor('#1AFF3B30')
        }
      }.layoutWeight(1).padding({ left: 16, right: 16, top: 14, bottom: 14 }).alignItems(HorizontalAlign.Start)
        .backgroundColor(this.selected ? $r('app.color.subpage_soft') : $r('app.color.c_settings_sky_surface'))
        .borderRadius(22).clip(true).borderWidth($r('app.float.settings_sky_border_width'))
        .borderColor(this.selected ? $r('app.color.subpage_edge') : $r('app.color.c_settings_sky_border'))
        .animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
        .scale({ x: this.press.value('card'), y: this.press.value('card') })
        .accessibilitySelected(this.selected)
        .hoverEffect(HoverEffect.Highlight)
        .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, 'card', 0.98)).focusable(true)
        .onKeyEvent((event: KeyEvent) => activateOnKey(event, () => this.onSelect()))
        .onClick(() => this.onSelect())
        .bindContextMenu(this.contextMenu, ResponseType.LongPress)
        .accessibilityText(this.timestamp + '，' + this.styleName + '，' + this.duration + '，' + this.text)
    }.width('100%').borderRadius(22).clip(false)
  }
}
