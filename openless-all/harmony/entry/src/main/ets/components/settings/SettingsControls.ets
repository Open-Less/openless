import { Nav } from '../Nav';
import { LengthMetrics } from '@kit.ArkUI';
import { Leading, Palette, Radius, Size, Space, Type } from '../../common/Theme';
import { stopButtonKeyBubbling, RowItem } from '../Kit';
import { SettingsSheetHeader } from './SettingsOverlays';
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
  @State @Watch('onOpenChange') private open: boolean = false;
  @State overlayFlag: boolean = false;
  private readonly modalOwner: string = Nav.newOverlayOwner('settings-choice');
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  onSelect: (index: number) => void = (index: number) => {};

  private onOpenChange(): void {
    this.overlayFlag = this.open;
    if (this.open) Nav.acquireOverlay(this.modalOwner);
  }

  private choose(index: number): void {
    if (!this.open || index < 0 || index >= this.items.length) return;
    this.open = false;
    if (index !== this.selected) this.onSelect(index);
  }

  private onOverlayBack(): void {
    if (this.open) this.open = false;
  }

  aboutToDisappear(): void {
    if (this.open) {
      this.open = false;
      this.overlayFlag = false;
    }
  }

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
      radius: LengthMetrics.vp(Radius.settingsSheet), dragBar: false, showClose: false,
      backgroundColor: Palette.bgElevated(), maskColor: Palette.scrim(),
      onWillDismiss: () => { this.open = false; },
      onDisappear: () => { this.open = false; Nav.releaseOverlay(this.modalOwner); }
    })
  }

  @Builder
  choices() {
    Column({ space: Space.sm }) {
      SettingsSheetHeader({ title: this.title, onClose: () => { this.open = false; } })
      if (this.hint.length > 0) {
        Text(this.hint).fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
          .padding({ left: 12, right: 12, bottom: 8 })
      }
      List() {
        ForEach(this.items, (item: string, index: number) => {
          ListItem() {
            SettingsNavRow({ title: item, selected: index === this.selected,
              showDivider: false, onTap: () => this.choose(index) })
          }
        }, (item: string, index: number) => index.toString() + '-' + item)
      }
      .divider({ strokeWidth: 0.5, color: Palette.line(), startMargin: 12 })
      .width('100%').constraintSize({ maxHeight: 400 }).scrollBar(BarState.Off)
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
      Button({ type: ButtonType.Normal }) {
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
      }
      .width('100%').padding(0).backgroundColor(Color.Transparent)
      .borderRadius(Radius.control).hoverEffect(HoverEffect.Highlight)
      .accessibilityText(this.title).accessibilitySelected(this.selected)
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => this.onTap())
      if (this.showDivider) {
        Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: 12 })
      }
    }
    .width('100%')
  }
}
