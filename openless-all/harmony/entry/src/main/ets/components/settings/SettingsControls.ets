import { ComposeListItem } from '@kit.ArkUI';
import { I18n } from '../../common/I18n';
import { Palette, Size, Space } from '../../common/Theme';
import { SettingsPress, rowScale } from './SettingsPress';
import { CheckMark, PressFeedback, stopButtonKeyBubbling } from '../Kit';

/** API 23 native picker owns popup placement, scrolling, focus and dismissal. */
@Component
export struct SettingsChoiceRow {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @Prop title: string;
  @Prop hint: string = '';
  @Prop items: string[] = [];
  @Prop selected: number = 0;
  @Prop showDivider: boolean = true;
  onSelect: (index: number) => void = (index: number) => {};

  private choose(index: number): void {
    if (Number.isInteger(index) && index >= 0 && index < this.items.length && index !== this.selected) this.onSelect(index);
  }

  private options(): SelectOption[] {
    return this.items.map((item: string): SelectOption => ({ value: I18n.t(item, this.uiLanguage) }));
  }

  build() {
    Column() {
      Row({ space: Space.sm }) {
        Row() {
          ComposeListItem({ contentItem: {
            primaryText: I18n.t(this.title, this.uiLanguage),
            secondaryText: this.hint.length > 0 ? I18n.t(this.hint, this.uiLanguage) : undefined
          } })
        }.layoutWeight(1)
        Select(this.options())
          .selected(this.selected)
          .value(this.selected >= 0 && this.selected < this.items.length ?
            I18n.t(this.items[this.selected], this.uiLanguage) : I18n.t('请选择', this.uiLanguage))
          .fontColor(Palette.accent())
          .constraintSize({ maxWidth: '50%', minHeight: Size.touch })
          .accessibilityText(I18n.t(this.title, this.uiLanguage))
          .onSelect((index: number) => this.choose(index))
      }.width('100%').padding({ right: Space.md })
      if (this.showDivider) {
        Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: Space.md })
      }
    }.width('100%')
  }
}

/** Native list content with a single keyboard/touch action owner. */
@Component
export struct SettingsNavRow {
  @State private feedback: PressFeedback = new PressFeedback();
  @Prop title: string;
  @Prop symbol: string = '';
  @Prop selected: boolean = false;
  @Prop showDivider: boolean = true;
  onTap: () => void = () => {};

  build() {
    Column() {
      Button({ type: ButtonType.Normal }) {
        Row() {
          ComposeListItem({ contentItem: { primaryText: this.title } }).layoutWeight(1)
          if (this.selected) {
            CheckMark({ ink: Palette.accent() }).margin({ right: Space.md })
          }
        }.width('100%').hitTestBehavior(HitTestMode.None).scale(rowScale(this.feedback))
      }
      .width('100%').padding(0).borderRadius(0).attributeModifier(new SettingsPress(this.feedback, this.getUIContext()))
      .accessibilityText(this.title).accessibilitySelected(this.selected)
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => this.onTap())
      if (this.showDivider) {
        Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: Space.md })
      }
    }.width('100%')
  }
}
