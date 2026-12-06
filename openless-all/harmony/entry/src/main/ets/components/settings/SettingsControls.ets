import { LengthMetrics } from '@kit.ArkUI';
import { Leading, Palette, Radius, Size, Space, Type } from '../../common/Theme';
import { activateOnKey, RowItem, SheetTitle } from '../Kit';
import { symbolOf } from '../Icons';

/** Compact value row; choices live in a native sheet, never an overflowing segment strip. */
@Component
export struct SettingsChoiceRow {
  @StorageLink('bp') bp: string = 'md';
  @Prop title: string;
  @Prop hint: string = '';
  @Prop items: string[] = [];
  @Prop selected: number = 0;
  @Prop showDivider: boolean = true;
  @State private open: boolean = false;
  onSelect: (index: number) => void = (index: number) => {};

  build() {
    Column() {
      RowItem({ title: this.title, subtitle: this.hint,
        value: this.selected >= 0 && this.selected < this.items.length ? this.items[this.selected] : '请选择',
        valueAccent: true, showChevron: true, showDivider: this.showDivider,
        onTap: () => { this.open = true; } })
    }
    .width('100%')
    .bindSheet($$this.open, this.choices, {
      preferType: this.bp === 'lg' || this.bp === 'xl' ? SheetType.CENTER : SheetType.BOTTOM,
      width: this.bp === 'lg' || this.bp === 'xl' ? 480 : '100%',
      height: SheetSize.FIT_CONTENT,
      radius: LengthMetrics.vp(Radius.settingsSheet), dragBar: true, showClose: true,
      onDisappear: () => { this.open = false; }
    })
  }

  @Builder
  choices() {
    Column({ space: Space.sm }) {
      SheetTitle({ title: this.title, hint: this.hint })
      Scroll() {
        Column() {
          ForEach(this.items, (item: string, index: number) => {
            SettingsNavRow({ title: item, selected: index === this.selected,
              showDivider: index < this.items.length - 1,
              onTap: () => {
                this.open = false;
                if (index !== this.selected) this.onSelect(index);
              } })
          }, (item: string, index: number) => index.toString() + '-' + item)
        }
        .width('100%')
      }
      .width('100%').constraintSize({ maxHeight: 400 }).scrollBar(BarState.Auto)
    }
    .width('100%').padding({ left: 16, right: 16, top: 8, bottom: 24 })
  }
}

/** Shared checkmark row for the wide index and single-choice sheets. */
@Component
export struct SettingsNavRow {
  @Prop title: string;
  @Prop symbol: string = '';
  @Prop selected: boolean = false;
  @Prop showDivider: boolean = true;
  onTap: () => void = () => {};

  build() {
    Column() {
      Row({ space: Space.sm }) {
        if (this.symbol.length > 0) {
          SymbolGlyph(symbolOf(this.symbol))
            .fontSize(20).fontColor([this.selected ? Palette.accent() : Palette.icon2()])
        }
        Text(this.title)
          .fontSize(Type.body).lineHeight(Leading.body)
          .fontColor(this.selected ? Palette.accent() : Palette.text1())
          .fontWeight(this.selected ? FontWeight.Medium : FontWeight.Normal)
          .layoutWeight(1)
        if (this.selected) {
          SymbolGlyph(symbolOf('check')).fontSize(Size.iconSmall).fontColor([Palette.accent()])
        }
      }
      .width('100%').constraintSize({ minHeight: 52 })
      .padding({ left: 12, right: 12, top: 10, bottom: 10 })
      .backgroundColor(this.selected ? Palette.accentSoft() : Color.Transparent)
      .borderRadius(Radius.control).hoverEffect(HoverEffect.Highlight)
      .stateStyles({ pressed: { .opacity(0.65) }, normal: { .opacity(1) } })
      .focusable(true).accessibilityText(this.title).accessibilitySelected(this.selected)
      .onKeyEvent((event: KeyEvent) => activateOnKey(event, () => this.onTap()))
      .onClick(() => this.onTap())
      if (this.showDivider) {
        Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: 12 })
      }
    }
    .width('100%')
  }
}
