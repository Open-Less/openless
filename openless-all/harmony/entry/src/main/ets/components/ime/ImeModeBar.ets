/**
 * ImeModeBar — segmented mode bar for the HarmonyOS IME.
 *
 * Mirrors Android `ImeModeBar.kt` (dp → vp 1:1):
 * - Horizontal segmented bar: auxiliary background, corner radius 18, padding 3.
 * - Equal-weight segments: corner radius 15, 12sp label, selected segment uses
 *   the `key` fill and bold text, unselected uses the transparent fill and
 *   `secondaryText`.
 * - Each segment is an accessible button (`accessibilityText`,
 *   `accessibilitySelected`); re-tapping the selected segment is ignored so
 *   `onSelect` never fires twice for the same index.
 * - No extra leading back arrow: the bar is only the compact segments.
 *
 * Pure presentation component: the owner owns selection state and decides what
 * the mode switch means (panel routing stays in the shell / header).
 */

import { ImePalette, resolveImePalette } from './ImeThemeTokens';

/** Bar padding (Android `3 * density`). */
const MODE_BAR_PADDING_VP: number = 3;
/** Bar corner radius (Android `18 * density`). */
const MODE_BAR_RADIUS_VP: number = 18;
/** Segment corner radius (Android `15 * density`). */
const MODE_ITEM_RADIUS_VP: number = 15;
/** Bar height: compact header footprint matching Android's 30dp header buttons. */
const MODE_BAR_HEIGHT_VP: number = 30;
/** Segment label size (Android `12f` textSize). */
const MODE_ITEM_FONT_SIZE_VP: number = 12;
/** Inner segment height: bar height minus the 3vp padding on both sides. */
const MODE_ITEM_HEIGHT_VP: number = MODE_BAR_HEIGHT_VP - MODE_BAR_PADDING_VP * 2;

/** Default labels: 常用功能 | 输入方式 | 键盘模式. */
const DEFAULT_MODE_LABELS: string[] = ['常用功能', '输入方式', '键盘模式'];

@Component
export struct ImeModeBar {
  /** Semantic palette; the default light palette keeps previews self-contained. */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** Segment labels from left to right. */
  @Prop labels: string[] = DEFAULT_MODE_LABELS;
  /** Selected segment index; out-of-range values highlight nothing. */
  @Prop selectedIndex: number = 0;
  /** Fired only when a different, in-range segment is tapped. */
  onSelect: (index: number) => void = (index: number) => {};

  /** Mirrors `ImeModeBar.cancelInteractions`: the bar holds no transient state. */
  cancelInteractions(): void {}

  private isSelected(index: number): boolean {
    return index === this.selectedIndex;
  }

  private select(index: number): void {
    if (index < 0 || index >= this.labels.length || index === this.selectedIndex) return;
    this.onSelect(index);
  }

  private labelColor(index: number): number {
    return this.isSelected(index) ? this.palette.text : this.palette.secondaryText;
  }

  private labelWeight(index: number): FontWeight {
    return this.isSelected(index) ? FontWeight.Bold : FontWeight.Normal;
  }

  private itemFill(index: number): number | Color {
    return this.isSelected(index) ? this.palette.key : Color.Transparent;
  }

  build() {
    Row() {
      ForEach(this.labels, (label: string, index: number) => {
        Button({ type: ButtonType.Normal }) {
          Text(label)
            .fontSize(MODE_ITEM_FONT_SIZE_VP)
            .fontColor(this.labelColor(index))
            .fontWeight(this.labelWeight(index))
            .maxLines(1)
            .textAlign(TextAlign.Center)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .width('100%')
        }
        .layoutWeight(1)
        .height(MODE_ITEM_HEIGHT_VP)
        .padding(0)
        .stateEffect(false)
        .backgroundColor(this.itemFill(index))
        .borderRadius(MODE_ITEM_RADIUS_VP)
        .accessibilityText(label)
        .accessibilitySelected(this.isSelected(index))
        .onClick(() => {
          this.select(index);
        })
      }, (label: string, index: number) => index.toString() + ':' + label)
    }
    .width('100%')
    .height(MODE_BAR_HEIGHT_VP)
    .padding(MODE_BAR_PADDING_VP)
    .alignItems(VerticalAlign.Center)
    .backgroundColor(this.palette.auxiliary)
    .borderRadius(MODE_BAR_RADIUS_VP)
    .clip(true)
  }
}
