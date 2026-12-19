import { I18n } from '../common/I18n';
import { KeyCode } from '@kit.InputKit';
import { curves, promptAction, SymbolGlyphModifier, UIContext } from '@kit.ArkUI';
import { accentShadow, cardShadow, Layout, Leading, Motion, Palette, Radius, Size, Space, Type } from '../common/Theme';
import { symbolOf } from './Icons';
import { Nav } from './Nav';
import { SegmentButton, SegmentButtonOptions, SegmentButtonTextItem, ItemRestriction } from '@ohos.arkui.advanced.SegmentButton';

/**
 * v2 component kit.
 *
 * Every visual primitive of the main app lives here: pages compose these and must
 * not re-implement buttons, rows, chips or cards inline. Keeping the vocabulary
 * small is what makes the pages look like one product.
 */

/**
 * Activate a custom clickable surface from a physical keyboard. Tablet and PC
 * users navigate by focus, so every row/card answers Enter/Space.
 * https://developer.huawei.com/consumer/cn/doc/best-practices-V14/bpta-multi-interaction-V14
 */
export function activateOnKey(event: KeyEvent, action: () => void): void {
  if (event.type !== KeyType.Down) return;
  if (event.keyCode === KeyCode.KEYCODE_ENTER || event.keyCode === KeyCode.KEYCODE_NUMPAD_ENTER ||
    event.keyCode === KeyCode.KEYCODE_SPACE) {
    event.stopPropagation();
    action();
  }
}

/** A nested native Button must not also activate an enclosing clickable card. */
export function stopButtonKeyBubbling(event: KeyEvent): void {
  if (event.keyCode === KeyCode.KEYCODE_ENTER || event.keyCode === KeyCode.KEYCODE_NUMPAD_ENTER ||
    event.keyCode === KeyCode.KEYCODE_SPACE) event.stopPropagation();
}

/** Native pressed state uses only implemented modifier attributes.
 * Do NOT call instance.animation(): the device ArkComponent bridge declares it
 * but throws "Method not implemented" (MatePad Pro 7.0.0.111, Kit.ets:44).
 * Animation belongs to declarative component chains, not AttributeModifier.
 * Touch cancellation/focus remains system-owned, with no timers or gestures.
 */
export class CardPressModifier implements AttributeModifier<CommonAttribute> {
  private opacity: number;
  private dim: boolean;
  private pressScaleX: number;
  private pressScaleY: number;

  constructor(opacity: number = 1, dim: boolean = true, pressScaleX: number = 0.975, pressScaleY: number = 0.975) {
    this.opacity = opacity;
    this.dim = dim;
    this.pressScaleX = pressScaleX;
    this.pressScaleY = pressScaleY;
  }

  applyNormalAttribute(instance: CommonAttribute): void {
    instance.scale({ x: 1, y: 1 });
    instance.opacity(this.opacity);
  }

  applyPressedAttribute(instance: CommonAttribute): void {
    const reduced = AppStorage.get<boolean>('reduceMotion') === true;
    instance.scale({ x: reduced ? 1 : this.pressScaleX, y: reduced ? 1 : this.pressScaleY });
    instance.opacity(this.dim || reduced ? this.opacity * 0.92 : this.opacity);
  }
}

/** Explicit, component-owned touch animation. No modifier bridge animation,
 * gesture recognizer or timer; movement beyond touch slop restores the resting scale.
 * key isolates repeated cards/buttons owned by the same component.
 */
@Observed
export class PressFeedback {
  hovered: boolean = false;

  hover(ui: UIContext, inside: boolean): void {
    ui.animateTo({ duration: AppStorage.get<boolean>('reduceMotion') ? 0 : 150, curve: Curve.EaseOut }, () => {
      this.hovered = inside;
    });
  }

  rowColor(): ResourceColor {
    return this.scale < 1 ? Palette.cardPressed() : this.hovered ? '#0D787880' : Color.Transparent;
  }

  /** Glass icon buttons (wireframe `.glass-nav-btn`): hover grows gently,
   * press pops to 1.06 with the pressed edge. Reduced motion stays flat. */
  glassScale(): number {
    if (AppStorage.get<boolean>('reduceMotion') === true) return 1;
    if (this.scale < 1) return this.scale;
    return this.hovered ? 1.03 : 1;
  }

  glassFill(): Resource {
    return this.scale < 1 ? $r('app.color.subpage_glass_pressed') :
      this.hovered ? $r('app.color.subpage_glass_hover') : $r('app.color.subpage_glass');
  }

  /** Settings duo icons: hover lifts the glyph, press settles it 0.96. */
  iconScale(): number {
    if (AppStorage.get<boolean>('reduceMotion') === true) return 1;
    if (this.scale < 1) return this.scale;
    return this.hovered ? 1.08 : 1;
  }

  scale: number = 1;
  key: string = '';
  private downX: number = 0;
  private downY: number = 0;

  value(key: string = ''): number {
    return this.key === key ? this.scale : 1;
  }

  touch(ui: UIContext, event: TouchEvent, key: string = '', pressedScale: number = 0.985,
    keepHighlight: boolean = false): void {
    const down = event.type === TouchType.Down;
    const point = event.touches[0];
    if (down && point) { this.downX = point.windowX; this.downY = point.windowY; }
    if (!down && (this.key !== key || this.scale === 1)) return;
    if (event.type === TouchType.Move && point &&
      Math.hypot(point.windowX - this.downX, point.windowY - this.downY) < 8) return;
    if (!down && event.type !== TouchType.Up && event.type !== TouchType.Cancel && event.type !== TouchType.Move) return;
    if (AppStorage.get<boolean>('reduceMotion') === true) {
      this.key = key;
      this.scale = down && keepHighlight ? pressedScale : 1;
      return;
    }
    ui.animateTo({ duration: down ? 85 : 340, curve: down ? Curve.EaseOut : curves.springMotion(0.34, 0.78) }, () => {
      this.key = key;
      this.scale = down ? pressedScale : 1;
    });
  }
}

/** Section heading inside a card. */
@Component
export struct SectionTitle {
  @Prop title: string;
  @Prop hint: string = '';
  @Prop action: string = '';
  onAction: () => void = () => {
  };

  build() {
    Row({ space: Space.xs }) {
      Column({ space: 2 }) {
        Text(this.title).fontSize(14).fontWeight(500).fontColor(Palette.text2())
        if (this.hint.length > 0) {
          Text(this.hint).fontSize(Type.caption).fontColor(Palette.text3())
        }
      }.alignItems(HorizontalAlign.Start).layoutWeight(1)
      if (this.action.length > 0) {
        Button(this.action).fontSize(14).fontColor(Palette.accent()).backgroundColor(Color.Transparent)
          .onClick(() => this.onAction())
      }
    }.width('100%').padding({ left: 6 })
  }
}

/** Semantic card container. `tone`: card | alt | plain. */
@Component
export struct Surface {
  @Prop tone: string = 'card';
  @Prop inset: number = Space.md;
  @BuilderParam content: () => void;

  private fill(): Resource {
    if (this.tone === 'alt') return Palette.cardAlt();
    if (this.tone === 'plain') return Palette.bg();
    return Palette.card();
  }

  build() {
    Stack() {
      Column() {
        this.content()
      }
      .width('100%')
      .alignItems(HorizontalAlign.Start)
      .padding(this.inset)
      .backgroundColor(this.fill())
      .borderRadius(Radius.card).clip(true)
      .borderWidth(1).borderColor(Palette.surfaceEdge())
    }.width('100%').borderRadius(Radius.card).clip(false)
      .shadow(cardShadow())
  }
}

/** Grouped list container: rows inside keep their own padding and dividers. */
@Component
export struct Group {
  @Prop fill: string = 'card';
  @Prop radius: number = Radius.card;
  @Prop flat: boolean = false;
  @BuilderParam content: () => void;

  build() {
    Stack() {
      Column() {
        this.content()
      }
      .width('100%')
      .alignItems(HorizontalAlign.Start)
      .backgroundColor(this.fill === 'sky' ? $r('app.color.c_settings_sky_surface') :
        (this.fill === 'alt' ? Palette.cardAlt() : Palette.card()))
      .borderRadius(this.radius).clip(true)
      .borderWidth(this.fill === 'sky' ? $r('app.float.settings_sky_border_width') : 1)
      .borderColor(this.fill === 'sky' ? $r('app.color.c_settings_sky_border') : Palette.surfaceEdge())
    }.width('100%').borderRadius(this.radius).clip(false)
      .shadow(this.flat ? { radius: 0, color: Color.Transparent } : cardShadow())
  }
}

/** Standard list row: optional icon tile, title/subtitle, trailing value/chevron. */
@Component
export struct RowItem {
  @State private feedback: PressFeedback = new PressFeedback();
  /** User-authored phrases are content, never product copy. */
  @Prop localize: boolean = true;
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @StorageLink('accentIndex') accentIndex: number = 0;
  @Prop symbol: string = '';
  @Prop accentSymbol: boolean = false;
  @Prop title: string;
  @Prop subtitle: string = '';
  @Prop value: string = '';
  @Prop showChevron: boolean = false;
  @Prop showDivider: boolean = true;
  @Prop muted: boolean = false;
  /** iOS menu pickers render their current value in the accent colour. */
  @Prop valueAccent: boolean = false;
  onTap: () => void = () => {
  };

  private accessibilityLabel(): string {
    return [this.title, this.subtitle, this.value].filter((text: string) => text.length > 0)
      .map((text: string) => this.localize ? I18n.t(text, this.uiLanguage) : text).join('，');
  }

  build() {
    Column() {
      Button({ type: ButtonType.Normal }) {
      Row({ space: Space.sm }) {
        if (this.symbol.length > 0) {
          Stack() {
            SymbolGlyph(symbolOf(this.symbol))
              .fontSize(14)
              .fontColor([Palette.accent()])
              // Same duo-tile answer as SettingsEntryRow: glyph only.
              .scale({ x: this.feedback.iconScale(), y: this.feedback.iconScale() })
              .animation({ duration: 140, curve: Curve.EaseOut })
          }
          .width(28)
          .height(28)
          .backgroundColor(Palette.accentSoft())
          .borderRadius(Radius.icon)
        }

        Column({ space: 3 }) {
          Text(this.localize ? I18n.t(this.title, this.uiLanguage) : this.title)
            .fontSize(Type.body).fontColor(Palette.text1()).maxLines(2).textOverflow({ overflow: TextOverflow.Ellipsis })
          if (this.subtitle.length > 0) {
            Text(this.localize ? I18n.t(this.subtitle, this.uiLanguage) : this.subtitle)
              .fontSize(Type.caption).fontColor(Palette.text2())
          }
        }.alignItems(HorizontalAlign.Start).layoutWeight(1)

        if (this.value === '✓') {
          CheckMark({ ink: this.valueAccent ? Palette.accent() : Palette.text2() })
        } else if (this.value.length > 0) {
          Text(this.localize ? I18n.t(this.value, this.uiLanguage) : this.value)
            .fontSize(Type.label)
            .lineHeight(Leading.label)
            .fontColor(this.valueAccent ? Palette.accent() : Palette.text2())
            .textAlign(TextAlign.End)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .constraintSize({ maxWidth: '42%' })
        }
        if (this.showChevron) {
          SymbolGlyph(symbolOf('chevron'))
            .fontSize(Size.iconSmall)
            .fontColor([Palette.text3()])
        }
      }
      .width('100%')
      .constraintSize({ minHeight: this.subtitle.length > 0 ? 60 : Size.touch })
      .padding({ left: Space.md, right: Space.md, top: Space.xs, bottom: Space.xs })
      .opacity(this.muted ? 0.45 : 1)
      }
      .width('100%').padding(0).stateEffect(false).backgroundColor(this.feedback.rowColor())
      .hoverEffect(HoverEffect.None).onHover((inside: boolean) => this.feedback.hover(this.getUIContext(), inside))
      .scale({ x: this.feedback.scale, y: this.feedback.scale })
      .onTouch((event: TouchEvent) => this.feedback.touch(this.getUIContext(), event))
      .accessibilityText(this.accessibilityLabel())
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => this.onTap())

      if (this.showDivider) {
        Divider()
          .color(Palette.line())
          .strokeWidth(0.5)
          .margin({ left: this.symbol.length > 0 ? Space.md + 28 + Space.sm : Space.md })
      }
    }
    .width('100%')
  }
}

/** Filled action button. */
@Component
export struct PrimaryButton {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private press: PressFeedback = new PressFeedback();
  @Prop label: string;
  @Prop usable: boolean = true;
  @Prop destructive: boolean = false;
  onTap: () => void = () => {
  };

  build() {
    Button(this.label, { type: ButtonType.Capsule })
      .constraintSize({ minHeight: Size.touch })
      .fontSize(Type.body)
      .fontWeight(FontWeight.Medium)
      .fontColor(Palette.onAccent())
      .backgroundColor(this.destructive ? Palette.danger() : Palette.accent(this.accentIndex))
      .shadow(!this.destructive && this.usable ? accentShadow() : { radius: 0, color: Color.Transparent })
      .scale({ x: this.press.scale, y: this.press.scale })
      .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, '', 0.96))
      .padding({ left: Space.lg, right: Space.lg })
      .opacity(this.usable ? 1 : 0.4)
      .enabled(this.usable)
      .stateStyles({
        normal: { .opacity(this.usable ? 1 : 0.4) },
        pressed: { .opacity(0.82) }
      })
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick((event: ClickEvent) => {
        if (this.usable) this.onTap();
      })
  }
}

/** Tonal action button (accent-soft background). */
@Component
export struct TonalButton {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private press: PressFeedback = new PressFeedback();
  @Prop label: string;
  @Prop symbol: string = '';
  @Prop usable: boolean = true;
  onTap: () => void = () => {
  };

  build() {
    Button({ type: ButtonType.Capsule }) {
      Row({ space: Space.xs }) {
        if (this.symbol === 'check') {
          CheckMark({ iconSize: Size.iconSmall, ink: Palette.accent() })
        } else if (this.symbol.length > 0) {
          SymbolGlyph(symbolOf(this.symbol))
            .fontSize(Size.iconSmall)
            .fontColor([Palette.accent()])
        }
        Text(this.label)
          .fontSize(Type.label)
          .lineHeight(Leading.label)
          .fontWeight(FontWeight.Medium)
          .fontColor(Palette.accent())
      }
    }
    .constraintSize({ minHeight: Size.touch })
    .padding({ left: Space.md, right: Space.md })
    .backgroundColor(Palette.accentSoft())
    .borderRadius(Radius.pill)
    .scale({ x: this.press.scale, y: this.press.scale })
    .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, '', 0.96))
    .opacity(this.usable ? 1 : 0.4)
    .enabled(this.usable)
    .hoverEffect(HoverEffect.Highlight)
    .accessibilityText(this.label)
    .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
    .onClick((event: ClickEvent) => {
      this.onTap();
    })
  }
}

/** Borderless text action (headers, inline links). */
@Component
export struct TextButton {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private press: PressFeedback = new PressFeedback();
  @Prop label: string;
  @Prop symbol: string = '';
  @Prop icon: Resource | undefined = undefined;
  @Prop tone: string = 'accent';
  @Prop usable: boolean = true;
  onTap: () => void = () => {
  };

  private ink(): Resource {
    if (this.tone === 'danger') return Palette.danger();
    if (this.tone === 'quiet') return Palette.text2();
    return Palette.accent();
  }

  build() {
    Button({ type: ButtonType.Normal }) {
      Row({ space: Space.xxs }) {
        if (this.icon !== undefined) {
          Image(this.icon).width(18).height(18).objectFit(ImageFit.Contain).fillColor(this.ink())
        } else if (this.symbol === 'check') {
          CheckMark({ iconSize: Size.iconSmall, ink: this.ink() })
        } else if (this.symbol.length > 0) {
          SymbolGlyph(symbolOf(this.symbol))
            .fontSize(Size.iconSmall)
            .fontColor([this.ink()])
        }
        Text(this.label)
          .fontSize(Type.label)
          .lineHeight(Leading.label)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.ink())
      }
    }
    .constraintSize({ minHeight: Size.touch })
    .padding({ left: Space.xs, right: Space.xs, top: Space.xxs, bottom: Space.xxs })
    .backgroundColor(Color.Transparent)
    .borderRadius(Radius.control)
    .scale({ x: this.press.scale, y: this.press.scale })
    .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, '', 0.96))
    .opacity(this.usable ? 1 : 0.4)
    .enabled(this.usable)
    .hoverEffect(HoverEffect.Highlight)
    .accessibilityText(this.label)
    .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
    .onClick((event: ClickEvent) => {
      this.onTap();
    })
  }
}

/** KUBAI_LINE.check in a 24-unit viewBox. Tint the stroke, never the interior. */
@Component
export struct CheckMark {
  @Prop iconSize: number = 18;
  @Prop ink: ResourceColor = Color.White;

  build() {
    Polyline({ width: this.iconSize, height: this.iconSize })
      .points([[4 * this.iconSize / 24, 11.785 * this.iconSize / 24], [9.617 * this.iconSize / 24, 17.402 * this.iconSize / 24],
        [20 * this.iconSize / 24, 5.998 * this.iconSize / 24]])
      .fill(Color.Transparent).stroke(this.ink).strokeWidth(1.85 * this.iconSize / 24)
      .strokeLineCap(LineCapStyle.Round).strokeLineJoin(LineJoinStyle.Round)
      .hitTestBehavior(HitTestMode.None).accessibilityLevel('no')
  }
}

/** Square icon-only action. */
function toolbarImage(symbol: string): Resource {
  if (symbol === 'chevron_left') return $r('app.media.translation_back');
  if (symbol === 'refresh') return $r('app.media.account_nav_refresh');
  if (symbol === 'settings') return $r('app.media.subpage_gear');
  if (symbol === 'edit') return $r('app.media.style_edit');
  if (symbol === 'search') return $r('app.media.market_search');
  if (symbol === 'close') return $r('app.media.subpage_close');
  if (symbol === 'check') return $r('app.media.subpage_check');
  if (symbol === 'import') return $r('app.media.style_import');
  if (symbol === 'copy') return $r('app.media.history_copy');
  return $r('app.media.subpage_plus');
}

@Component
export struct IconButton {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private press: PressFeedback = new PressFeedback();
  @Prop symbol: string;
  @Prop tint: string = 'neutral';
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  @State private rotation: number = 0;
  onTap: () => void = () => {
  };

  build() {
    Button({ type: ButtonType.Circle }) {
      if (this.symbol === 'check' && this.tint === 'accent') {
        CheckMark({ iconSize: 20, ink: Palette.accent() })
      } else if (this.symbol === 'edit' || this.symbol === 'close') {
        Stack() {
          ForEach(['edit', 'close'], (name: string) => {
            Image(toolbarImage(name)).width(20).height(20).accessibilityLevel('no')
              .opacity(this.symbol === name ? 1 : 0)
              .animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
              .rotate({ angle: this.symbol === name ? 0 : (name === 'edit' ? 90 : -90) })
              .scale({ x: this.symbol === name ? 1 : 0.45, y: this.symbol === name ? 1 : 0.45 })
              .animation({ duration: this.reduceMotion ? 0 : 280, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
          }, (name: string) => name)
        }
      } else if (this.symbol === 'chevron_left' || this.symbol === 'refresh' || this.symbol === 'check') {
        Image(toolbarImage(this.symbol)).width(20).height(20).accessibilityLevel('no')
          .rotate({ angle: this.symbol === 'refresh' ? this.rotation : 0 })
      } else {
        Image(toolbarImage(this.symbol)).width(20).height(20).accessibilityLevel('no')
          .fillColor(this.tint === 'accent' ? Palette.accent() : $r('app.color.subpage_ink'))
      }
    }
    .width(44).height(44).padding(0)
    // Wireframe glass-nav-btn: hover brightens/lifts, press pops to 1.06.
    .backgroundColor(this.press.glassFill()).borderWidth(0.75).borderColor(Palette.glassEdge())
    .scale({ x: this.press.glassScale(), y: this.press.glassScale() })
    .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, '', 1.06))
    .onHover((inside: boolean) => this.press.hover(this.getUIContext(), inside))
    .animation({ duration: this.reduceMotion ? 0 : 140, curve: Curve.EaseOut })
    .hoverEffect(HoverEffect.Highlight)
    .accessibilityText(this.symbol)
    .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
    .onClick((event: ClickEvent) => {
      if (this.symbol === 'refresh' && !this.reduceMotion) {
        this.getUIContext().animateTo({ duration: 580, curve: Curve.Linear }, () => { this.rotation += 360; });
      }
      this.onTap();
    })
  }
}

/** Native single selection for 2–5 choices; larger sets retain wrapping. */
@Component
export struct Segmented {
  @Prop @Watch('updateOptions') items: string[] = [];
  @Prop @Watch('syncSelection') selected: number = 0;
  @State private options: SegmentButtonOptions = SegmentButtonOptions.tab({ buttons: [{ text: '' }, { text: '' }] });
  @State @Watch('selectionChanged') private indexes: number[] = [];
  onSelect: (index: number) => void = (index: number) => {};

  aboutToAppear(): void { this.updateOptions(); }

  private syncSelection(): void {
    const valid: boolean = Number.isInteger(this.selected) && this.selected >= 0 && this.selected < this.items.length;
    if (valid) {
      if (this.indexes.length !== 1 || this.indexes[0] !== this.selected) this.indexes = [this.selected];
    } else if (this.indexes.length > 0) {
      this.indexes = [];
    }
  }

  private updateOptions(): void {
    if (this.items.length >= 2 && this.items.length <= 5) {
      const buttons: ItemRestriction<SegmentButtonTextItem> = [{ text: this.items[0] }, { text: this.items[1] }];
      for (let index = 2; index < this.items.length; index++) buttons.push({ text: this.items[index] });
      this.options = SegmentButtonOptions.tab({ buttons: buttons,
        fontColor: Palette.text2(), selectedFontColor: Palette.text1(),
        fontSize: Type.caption, selectedFontSize: Type.caption,
        backgroundColor: Palette.control(), selectedBackgroundColor: Palette.controlSelected(),
        buttonPadding: { top: 8, bottom: 8, left: 8, right: 8 } });
    }
    this.syncSelection();
  }

  private selectionChanged(): void {
    const index: number = this.indexes.length === 1 ? this.indexes[0] : -1;
    // @Link is a user request, not a committed preference. A busy/rejected or
    // asynchronous owner may leave selected unchanged, so restore it explicitly.
    try {
      if (Number.isInteger(index) && index >= 0 && index < this.items.length && index !== this.selected) this.onSelect(index);
    } finally {
      this.syncSelection();
    }
  }

  build() {
    if (this.items.length >= 2 && this.items.length <= 5) {
      SegmentButton({ options: this.options, selectedIndexes: $indexes, maxFontScale: 2 })
    } else {
      // The official component supports 2–5 options; never truncate larger dynamic sets.
      Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Start }) {
        ForEach(this.items, (item: string, index: number) => {
          Button({ type: ButtonType.Normal }) {
            Text(item).fontSize(Type.caption).lineHeight(Leading.caption)
              .fontColor(index === this.selected ? Palette.text1() : Palette.text2())
              .fontWeight(index === this.selected ? FontWeight.Medium : FontWeight.Normal)
          }
            .constraintSize({ minHeight: Size.touch })
            .padding({ left: Space.sm, right: Space.sm }).margin(2)
            .backgroundColor(index === this.selected ? Palette.controlSelected() : Color.Transparent)
            .borderRadius(Radius.control).hoverEffect(HoverEffect.Highlight)
            .accessibilityText(item).accessibilitySelected(index === this.selected)
            .onClick(() => this.onSelect(index))
        }, (item: string) => item)
      }
      .width('100%').padding(Space.xxs)
      .backgroundColor(Palette.control()).borderRadius(Radius.smallCard).clip(true)
    }
  }
}

/** Read-only status tag. */
@Component
export struct Tag {
  @Prop text: string;
  @Prop tone: string = 'neutral';

  private tint(): Resource {
    if (this.tone === 'accent') return Palette.accentSoft();
    if (this.tone === 'success') return Palette.successSoft();
    if (this.tone === 'warning') return Palette.warningSoft();
    if (this.tone === 'danger') return Palette.dangerSoft();
    return Palette.cardAlt();
  }

  private ink(): Resource {
    if (this.tone === 'accent') return Palette.accent();
    if (this.tone === 'success') return Palette.success();
    if (this.tone === 'warning') return Palette.warning();
    if (this.tone === 'danger') return Palette.danger();
    return Palette.text2();
  }

  build() {
    Text(this.text)
      .fontSize(Type.caption)
      .lineHeight(Leading.caption)
      .fontWeight(FontWeight.Medium)
      .fontColor(this.ink())
      .padding({ left: Space.xs, right: Space.xs, top: 2, bottom: 2 })
      .backgroundColor(this.tint())
      .borderRadius(Radius.pill)
  }
}

/** Search / filter input. */
@Component
export struct SearchField {
  @Prop placeholder: string = '搜索';
  @Prop value: string = '';
  onInput: (value: string) => void = (value: string) => {
  };

  build() {
    Search({ placeholder: this.placeholder, value: this.value })
      .width('100%').height(48)
      // Search has theme-provided outer margins; containers own our spacing.
      .margin(0).padding(0).constraintSize({ minWidth: 0 })
      .textFont({ size: Type.body }).placeholderFont({ size: Type.body })
      .fontColor(Palette.text1()).placeholderColor(Palette.text2())
      // search.d.ts:631 searchIcon accepts IconOptions | SymbolGlyphModifier.
      // IconOptions without src falls back to the system icon, so the
      // filled magnifier must travel here explicitly (symbolOf('search')).
      .searchIcon(new SymbolGlyphModifier(symbolOf('search')).fontSize(20).fontColor([Palette.text2()]))
      .cancelButton({ style: CancelButtonStyle.INPUT, icon: { size: 20, color: Palette.text2() } })
      .backgroundColor(Palette.cardAlt()).borderRadius(Radius.pill)
      .accessibilityText(this.placeholder)
      .onChange((text: string) => this.onInput(text))
  }
}

/** Empty state: symbol + one line + hint. */
@Component
export struct EmptyHint {
  @Prop symbol: string = 'sparkles';
  @Prop title: string;
  @Prop hint: string = '';
  // HM-R2: enlarged, strictly centred emblem for the history empty
  // states (0 = legacy 24vp glyph in a 56vp tile for every other caller).
  @Prop iconSize: number = 0;
  @Prop iconTile: number = 0;

  build() {
    Column({ space: Space.sm }) {
      Stack({ alignContent: Alignment.Center }) {
        SymbolGlyph(symbolOf(this.symbol))
          .fontSize(this.iconSize > 0 ? this.iconSize : 24)
          .fontColor([Palette.accent()])
      }
      .width(this.iconTile > 0 ? this.iconTile : 56)
      .height(this.iconTile > 0 ? this.iconTile : 56)
      .backgroundColor(Palette.accentSoft())
      .borderRadius(this.iconTile > 0 ? 20 : 14)
      .alignSelf(ItemAlign.Center)
      Text(this.title)
        .fontSize(Type.cardTitle)
        .lineHeight(Leading.cardTitle)
        .fontWeight(FontWeight.Medium)
        .fontColor(Palette.text1())
        .textAlign(TextAlign.Center)
      if (this.hint.length > 0) {
        Text(this.hint)
          .fontSize(Type.caption)
          .lineHeight(Leading.caption)
          .fontColor(Palette.text2())
          .textAlign(TextAlign.Center)
      }
    }
    .width('100%')
    .padding({ top: 48, bottom: 48, left: Space.lg, right: Space.lg })
    .justifyContent(FlexAlign.Center)
  }
}

/** Loading placeholder: a few neutral bars instead of a spinner over empty content. */
@Component
export struct Skeleton {
  @Prop rows: number = 3;

  build() {
    Row() {
      LoadingProgress().width(32).height(32).color(Palette.accent())
        .accessibilityText('正在加载')
    }.width('100%').justifyContent(FlexAlign.Center).padding(Space.lg)
  }
}

/** Inline error with a retry action. */
@Component
export struct ErrorNote {
  @Prop message: string;
  onRetry: () => void = () => {
  };

  build() {
    Row({ space: Space.sm }) {
      SymbolGlyph(symbolOf('close'))
        .fontSize(Size.iconSmall)
        .fontColor([Palette.danger()])
      Text(this.message)
        .fontSize(Type.label)
        .lineHeight(Leading.label)
        .fontColor(Palette.text2())
        .layoutWeight(1)
      TextButton({ label: '重试', tone: 'quiet', onTap: () => this.onRetry() })
    }
    .width('100%')
    .padding(Space.sm)
    .backgroundColor(Palette.dangerSoft())
    .borderRadius(Radius.card)
  }
}

/** Soft note: onboarding, setup hints, warnings. */
@Component
export struct Banner {
  @Prop title: string;
  @Prop text: string = '';
  @Prop tone: string = 'accent';
  @Prop action: string = '';
  @Prop actionSymbol: string = '';
  onAction: () => void = () => {
  };

  private surface(): Resource {
    if (this.tone === 'warning') return Palette.warningSoft();
    if (this.tone === 'danger') return Palette.dangerSoft();
    return Palette.accentSoft();
  }

  private ink(): Resource {
    if (this.tone === 'warning') return Palette.warning();
    if (this.tone === 'danger') return Palette.danger();
    return Palette.accent();
  }

  build() {
    Column({ space: Space.xs }) {
      Text(this.title)
        .fontSize(Type.cardTitle)
        .lineHeight(Leading.cardTitle)
        .fontWeight(FontWeight.Medium)
        .fontColor(Palette.text1())
      if (this.text.length > 0) {
        Text(this.text)
          .fontSize(Type.label)
          .lineHeight(Leading.label)
          .fontColor(Palette.text2())
      }
      if (this.action.length > 0) {
        Row() {
          TonalButton({ label: this.action, symbol: this.actionSymbol, onTap: () => this.onAction() })
        }
        .width('100%')
        .padding({ top: Space.xxs })
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
    .padding(Space.md)
    .backgroundColor(this.surface())
    .borderRadius(Radius.card)
  }
}

/** Label + hint + switch. */
@Component
export struct SettingSwitch {
  @State private feedback: PressFeedback = new PressFeedback();
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @StorageLink('accentIndex') accentIndex: number = 0;
  @Prop label: string;
  @Prop hint: string = '';
  @Prop checked: boolean = false;
  /** Consent flows use success ink; ALL switches wait for their owner's value. */
  @Prop requestOnly: boolean = false;
  @Prop showDivider: boolean = true;
  onToggle: (value: boolean) => void = (value: boolean) => {};

  private requestChange(): void {
    this.onToggle(!this.checked);
  }

  private accessibilityLabel(): string {
    return [this.label, this.hint].filter((text: string) => text.length > 0)
      .map((text: string) => I18n.t(text, this.uiLanguage)).join('，');
  }

  build() {
    Column() {
      Button({ type: ButtonType.Normal }) {
      Row({ space: Space.md }) {
        Column({ space: Space.xxs }) {
          Text(I18n.t(this.label, this.uiLanguage))
            .fontSize(Type.body)
            .lineHeight(Leading.body)
            .fontColor(Palette.text1())
          if (this.hint.length > 0) {
            Text(I18n.t(this.hint, this.uiLanguage))
              .fontSize(Type.caption)
              .lineHeight(Leading.caption)
              .fontColor(Palette.text3())
          }
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)

        // Toggle owns the native appearance, Button owns the only activation
        // path. Never let its internal state get ahead of async Core/flush ACKs.
        Toggle({ type: ToggleType.Switch, isOn: this.checked })
          .width(51).height(31)
          .selectedColor(Palette.accent(this.accentIndex))
          .switchPointColor(Color.White)
          .switchStyle({ unselectedColor: $r('app.color.c_settings_switch_off') })
          .accessibilityLevel('no-hide-descendants')
          .hitTestBehavior(HitTestMode.None)
          .focusable(false)
      }
      .width('100%')
      .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.sm })
      .constraintSize({ minHeight: Size.touch })
      }
      .width('100%').padding(0).stateEffect(false).backgroundColor(this.feedback.rowColor())
      .hoverEffect(HoverEffect.None).onHover((inside: boolean) => this.feedback.hover(this.getUIContext(), inside))
      .scale({ x: this.feedback.scale, y: this.feedback.scale })
      .onTouch((event: TouchEvent) => this.feedback.touch(this.getUIContext(), event))
      .accessibilityLevel('yes')
      .accessibilityRole(AccessibilityRoleType.SWITCH)
      .accessibilityText(this.accessibilityLabel())
      .accessibilityChecked(this.checked)
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => this.requestChange())

      if (this.showDivider) {
        Divider()
          .color(Palette.line())
          .strokeWidth(0.5)
          .margin({ left: Space.md })
      }
    }
    .width('100%')
  }
}

/** Back affordance for secondary pages. */
@Component
export struct PageBackBar {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @Prop label: string;
  onTap: () => void = () => {};

  build() {
    IconButton({ symbol: 'chevron_left', onTap: () => this.onTap() })
      .accessibilityText('返回' + this.label)
  }
}

/**
 * Page frame: large title + one header action + a body that either scrolls or
 * fills. Every page starts with it so titles, gutters and bottom insets line up.
 */
@Component
export struct PageScaffold {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @Prop title: string;
  /** AppShell can own one inline toolbar without a duplicate title row. */
  @Prop showHeader: boolean = true;
  @Prop subtitle: string = '';
  /** iOS largeTitle pages (Dictionary, Styles) keep a 34pt left title. */
  @Prop largeTitle: boolean = false;
  @Prop actionLabel: string = '';
  @Prop actionSymbol: string = '';
  @Prop scrollable: boolean = true;
  @Prop gap: number = Space.lg;
  onAction: () => void = () => {
  };
  @BuilderParam content: () => void;
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('shortWindow') shortWindow: boolean = false;

  build() {
    Column() {
      // iOS inline navigation bar: 44pt row, centred 17pt semibold title and a
      // 44pt trailing toolbar button. An optional subtitle renders as a
      // caption2 line rather than a second large title.
      if (this.largeTitle && this.showHeader) {
        Row({ space: Space.sm }) {
          Column({ space: Space.xxs }) {
            Text(this.title)
              .fontSize(Type.pageTitle)
              .lineHeight(Leading.pageTitle)
              .fontWeight(FontWeight.Bold)
              .fontColor(Palette.text1())
            if (this.subtitle.length > 0) {
              Text(this.subtitle)
                .fontSize(Type.caption)
                .lineHeight(Leading.caption)
                .fontColor(Palette.text2())
            }
          }
          .alignItems(HorizontalAlign.Start)
          .layoutWeight(1)
          if (this.actionLabel.length > 0 || this.actionSymbol.length > 0) {
            IconButton({ symbol: this.actionSymbol, onTap: () => this.onAction() })
              .accessibilityText(this.actionLabel)
          }
        }
        .width('100%')
        .padding({ top: Space.xs, bottom: Space.sm })
      }
      Stack({ alignContent: Alignment.Center }) {
        Column({ space: 2 }) {
          Text(this.title)
            .fontSize(Type.navTitle)
            .lineHeight(Leading.navTitle)
            .fontWeight(FontWeight.Medium)
            .fontColor(Palette.text1())
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
          if (this.subtitle.length > 0 && !this.shortWindow) {
            Text(this.subtitle)
              .fontSize(Type.caption2)
              .lineHeight(Leading.caption2)
              .fontColor(Palette.text2())
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
        }
        .width('100%')
        .padding({ left: Size.touch, right: Size.touch })
        .alignItems(HorizontalAlign.Center)

        Row() {
          Blank()
          if (this.actionSymbol.length > 0) {
            IconButton({ symbol: this.actionSymbol, onTap: () => this.onAction() })
              .accessibilityText(this.actionLabel.length > 0 ? this.actionLabel : '操作')
          } else if (this.actionLabel.length > 0) {
            Button(this.actionLabel).height(44).backgroundColor(Palette.control()).fontColor(Palette.accent())
              .onClick(() => this.onAction())
          }
        }
        .width('100%')
      }
      .width('100%')
      .visibility(this.largeTitle || !this.showHeader ? Visibility.None : Visibility.Visible)
      .constraintSize({ minHeight: this.subtitle.length > 0 && !this.shortWindow ? 60 : Size.touch })

      if (this.scrollable) {
        Scroll() {
          Column({ space: this.gap }) {
            this.content()
          }
          .width('100%')
          .padding({ top: Space.sm, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
        }
        .layoutWeight(1)
        .width('100%')
        .align(Alignment.Top)
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
      } else {
        Column({ space: this.gap }) {
          this.content()
        }
        .layoutWeight(1)
        .width('100%')
        .padding({ top: Space.xs, bottom: this.showHeader ? Space.xs : 0 })
      }
    }
    .width('100%')
    .height('100%')
    .padding({ left: Layout.gutter(this.bp), right: Layout.gutter(this.bp) })
  }
}

/**
 * iOS `PinnedSearchBar` (NativeSearchField.swift:71-79): a 48vp field pinned above
 * the scrolling list, page gutter 20, 8vp vertical padding and a 0.5 hairline.
 * Content scrolls underneath it, like the `.searchable` drawer in the video.
 */
@Component
export struct PinnedSearchBar {
  @Prop placeholder: string = '';
  @Prop value: string = '';
  @Prop showHairline: boolean = true;
  /** False when the parent page already applies the 20vp page gutter. */
  @Prop inset: boolean = true;
  onInput: (text: string) => void = (text: string) => {
  };
  @StorageLink('bp') bp: string = 'md';

  build() {
    Column() {
      SearchField({ placeholder: this.placeholder, value: this.value,
        onInput: (text: string) => this.onInput(text) })
    }
    .width('100%')
    .padding({
      left: this.inset ? Layout.gutter(this.bp) : 0,
      right: this.inset ? Layout.gutter(this.bp) : 0,
      top: Space.xs,
      bottom: Space.xs
    })
    .backgroundColor(Palette.bg())
    .border(this.showHairline
      ? { width: { bottom: 0.5 }, color: Palette.line() }
      : { width: 0, color: Color.Transparent })
  }
}

/**
 * iOS `sourceFilters` capsule track (VocabularyView.swift:133-153): a horizontally
 * scrolling track (`secondarySystemBackground`) whose selected chip is a white
 * capsule with a soft shadow. Chips carry an optional tinted glyph.
 */
export interface CapsuleChip {
  label: string;
  symbol: string;
  tint: string;
}

/** One persistent bottom-layer thumb shared by Dock and source segmentation.
 * Only this node moves/casts a shadow; buttons must remain transparent.
 */
@Component
export struct SlidingSelection {
  @Prop count: number = 1;
  @Prop @Watch('onSelectedChange') selected: number = 0;
  @Prop heightVp: number = 44;
  @Prop accent: boolean = false;
  @Prop @Watch('onSelectionKeyChange') selectionKey: string = '';
  /** Live fractional tab position supplied while a horizontal tab swipe is active. */
  @Prop @Watch('onFollowChange') followIndex: number = 0;
  @Prop @Watch('onFollowChange') following: boolean = false;
  private previousSelectionKey: string = '';

  aboutToAppear(): void {
    this.previousSelectionKey = this.selectionKey;
  }

  /** Finger-following thumb: no animation while the drag/snap owns the position. */
  private onFollowChange(): void {
    if (!this.following || !this.measured || this.trackWidth <= 0) return;
    const slot: number = this.slotWidth();
    const max: number = slot * Math.max(0, this.count - 1);
    this.thumbX = Math.max(0, Math.min(max, this.followIndex * slot));
  }

  private onSelectionKeyChange(): void {
    const previous: string = this.previousSelectionKey;
    this.previousSelectionKey = this.selectionKey;
    // Route restoration is not a user tab switch. Derive the target directly
    // from the key so @Prop watcher ordering cannot use a stale selected index.
    const index: number = Nav.DOCK_MAIN.indexOf(this.selectionKey);
    const target: number = this.slotWidth() * Math.max(0, index);
    if (index < 0) return;
    if (Nav.dockSwitchRoute !== this.selectionKey || Nav.DOCK_MAIN.indexOf(previous) < 0 || !this.measured || this.reduceMotion) {
      this.thumbX = target;
      return;
    }
    this.getUIContext().animateTo({ curve: curves.springMotion(0.36, 0.79) }, () => {
      this.thumbX = target;
    });
  }
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  @State private trackWidth: number = 0;
  @State private thumbX: number = 0;
  private measured: boolean = false;

  private measureTrack(width: number): void {
    // Position-only layout notifications and duplicate sizes must not reset an
    // in-flight user selection animation (or rewrite state on route return).
    if (!Number.isFinite(width) || width < 0 || width === this.trackWidth) return;
    this.trackWidth = width;
    this.thumbX = this.targetX();
    this.measured = width > 0;
  }

  private slotWidth(): number {
    return this.trackWidth / Math.max(1, this.count);
  }

  private targetX(): number {
    return this.slotWidth() * Math.max(0, Math.min(this.count - 1, this.selected));
  }

  /** Only an actual selection change animates. Initial layout and width
   * remeasurement jump directly, otherwise x would replay from 0 on every
   * parent re-render (the device bug this replaces).
   */
  private onSelectedChange(): void {
    if (this.selectionKey.length > 0) return;
    if (!this.measured || this.trackWidth <= 0) {
      this.thumbX = this.targetX();
      return;
    }
    if (this.reduceMotion) {
      this.thumbX = this.targetX();
      return;
    }
    this.getUIContext().animateTo({ duration: Motion.indicator, curve: Curve.Friction }, () => {
      this.thumbX = this.targetX();
    });
  }

  build() {
    Stack({ alignContent: Alignment.Start }) {
      Row()
        .id('single-selection-thumb')
        .width(this.slotWidth()).height(this.heightVp)
        .backgroundColor(this.accent ? $r('app.color.c_dock_selection') : Palette.card())
        .borderRadius(Radius.pill)
        .shadow(this.accent ? { radius: 10, color: Palette.accentSoft(), offsetY: 1 } : cardShadow())
        .translate({ x: this.thumbX })
        .visibility(this.selected >= 0 && this.selected < this.count ? Visibility.Visible : Visibility.Hidden)
        .hitTestBehavior(HitTestMode.None)
    }
    .width('100%').height(this.heightVp)
    .onSizeChange((_old: SizeOptions, size: SizeOptions) => {
      this.measureTrack(Number(size.width));
    })
    .hitTestBehavior(HitTestMode.None)
    .accessibilityLevel('no-hide-descendants')
  }
}

@Component
export struct CapsuleTrack {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @Prop chips: CapsuleChip[] = [];
  @Prop selected: number = 0;
  onSelect: (index: number) => void = (index: number) => {
  };

  build() {
    Row({ space: 2 }) {
      ForEach(this.chips, (chip: CapsuleChip, index: number) => {
        Button({ type: ButtonType.Capsule }) {
          Row({ space: 4 }) {
            if (chip.symbol.length > 0) {
              SymbolGlyph(symbolOf(chip.symbol)).fontSize(15)
                .fontColor([index === this.selected ? Palette.accent(this.accentIndex) : Palette.text2()])
            }
            Text(chip.label).fontSize(Type.label).maxLines(1).minFontSize(11).maxFontSize(Type.label)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .fontColor(index === this.selected ? Palette.accent(this.accentIndex) : Palette.text2())
          }.justifyContent(FlexAlign.Center).width('100%')
        }.layoutWeight(1).height(Size.touch).padding(2)
          .backgroundColor(index === this.selected ? Palette.card() : Color.Transparent)
          .shadow(index === this.selected ? cardShadow() : { radius: 0, color: Color.Transparent })
          .hoverEffect(HoverEffect.Highlight).accessibilitySelected(index === this.selected)
          .accessibilityText(chip.label).onClick(() => {
            if (index !== this.selected) this.onSelect(index);
          })
      }, (chip: CapsuleChip) => chip.label)
    }.width('100%').padding(4).backgroundColor(Palette.control()).borderRadius(Radius.pill)
  }
}

/** Single toast entry so every page reports success/failure the same way. */
export function notify(message: string): void {
  try {
    promptAction.showToast({ message: message, duration: 2000 });
  } catch (error) {
    console.warn('[OpenLess Toast] ' + message);
  }
}

/** Labelled text input; `multiline` switches to a text area. */
@Component
export struct InputField {
  @Prop label: string;
  @Prop placeholder: string = '';
  @Prop value: string = '';
  @Prop hint: string = '';
  @Prop password: boolean = false;
  @Prop multiline: boolean = false;
  onInput: (value: string) => void = (value: string) => {
  };

  build() {
    Column({ space: Space.xs }) {
      Text(this.label)
        .fontSize(Type.label)
        .lineHeight(Leading.label)
        .fontWeight(FontWeight.Medium)
        .fontColor(Palette.text1())

      if (this.multiline) {
        TextArea({ placeholder: this.placeholder, text: this.value })
          .fontSize(Type.body)
          .fontColor(Palette.text1())
          .placeholderColor(Palette.text3())
          .backgroundColor(Palette.cardAlt())
          .borderRadius(Radius.control)
          .constraintSize({ minHeight: 120 })
          .padding(Space.sm)
          .width('100%')
          .onChange((text: string) => this.onInput(text))
      } else {
        TextInput({ placeholder: this.placeholder, text: this.value })
          .type(this.password ? InputType.Password : InputType.Normal)
          .fontSize(Type.body)
          .fontColor(Palette.text1())
          .placeholderColor(Palette.text3())
          .backgroundColor(Palette.cardAlt())
          .borderRadius(Radius.control)
          .height(44)
          .padding({ left: Space.sm, right: Space.sm })
          .width('100%')
          .onChange((text: string) => this.onInput(text))
      }

      if (this.hint.length > 0) {
        Text(this.hint)
          .fontSize(Type.caption)
          .lineHeight(Leading.caption)
          .fontColor(Palette.text3())
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }
}

/** Title block used inside `bindSheet` bodies. */
@Component
export struct SheetTitle {
  @Prop title: string;
  @Prop hint: string = '';
  /** Trailing text action, e.g. the iOS sheet's 完成 / 保存. */
  @Prop actionLabel: string = '';
  onAction: () => void = () => {
  };

  build() {
    Row({ space: Space.sm }) {
      Column({ space: Space.xxs }) {
        Text(this.title)
          .fontSize(Type.section)
          .lineHeight(Leading.section)
          .fontWeight(FontWeight.Medium)
          .fontColor(Palette.text1())
          .width('100%')
        if (this.hint.length > 0) {
          Text(this.hint)
            .fontSize(Type.label)
            .lineHeight(Leading.label)
            .fontColor(Palette.text3())
            .width('100%')
        }
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)

      if (this.actionLabel.length > 0) {
        TextButton({
          label: this.actionLabel,
          usable: true,
          onTap: () => this.onAction()
        })
      }
    }
    .width('100%')
    .alignItems(VerticalAlign.Top)
    .padding({ bottom: Space.sm })
  }
}
