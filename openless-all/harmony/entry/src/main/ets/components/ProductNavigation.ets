import { deviceInfo } from '@kit.BasicServicesKit';
import { uiMaterial } from '@kit.ArkUI';
import { Layout, Leading, Motion, Palette, Radius, Size, Space, Type, floatShadow } from '../common/Theme';
import { Store } from '../common/Store';
import { dockImageOf, hasDockImage, symbolOf } from './Icons';
import { Nav, NavItem } from './Nav';

// ProductDock.swift:186-193 keeps the isolated platter circular at 62pt.
const DOCK_HEIGHT: number = Layout.DOCK_HEIGHT;
const DOCK_GAP: number = 10;

/** API 23 must never invoke an API 26 modifier, even with an undefined material.
 * AttributeModifier supports guarded attribute calls without duplicating the dock tree.
 * https://developer.huawei.com/consumer/cn/doc/harmonyos-guides/arkts-user-defined-extension-attributemodifier
 */
export class DockMaterialModifier implements AttributeModifier<CommonAttribute> {
  private material: SystemUiMaterial | undefined;

  constructor(material: SystemUiMaterial | undefined) {
    this.material = material;
  }

  applyNormalAttribute(instance: CommonAttribute): void {
    if (deviceInfo.sdkApiVersion >= 26 && this.material !== undefined) {
      instance.systemMaterial(this.material);
    }
  }
}

/** Native Button gives touch, keyboard activation and focus one shared action.
 * Huawei multi-input guidance:
 * https://developer.huawei.com/consumer/cn/doc/best-practices-V14/bpta-multi-interaction-V14
 */
/**
 * iOS `ProductDock` (ProductDock.swift), frame-verified against the demo video:
 *
 *   collapsed  one pill (概览/历史/词典/设置) + a separate Styles pill
 *   expanded   a circular Dictionary platter + a three-item Styles platter:
 *              Dict… | My Style | Marketplace | Translation targets
 *
 * Selected item = accentSoft capsule with accent glyph+label; unselected glyphs
 * use the primary text colour (black in light, white in dark), not grey.
 * Expansion animates 0.28s with a 0.12s easeOut handoff (ProductDock.swift:149,159).
 * https://developer.huawei.com/consumer/cn/doc/harmonyos-references/ts-animatorproperty
 */
@Component
export struct ProductDock {
  @Prop route: string = Nav.OVERVIEW;
  @Prop navBarBottomVp: number = 0;
  @StorageLink('styleSection') section: number = 0;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  private mat: SystemUiMaterial | undefined = undefined;
  private materialModifier: DockMaterialModifier = new DockMaterialModifier(undefined);

  aboutToAppear(): void {
    this.mat = this.dockMaterial();
    this.materialModifier = new DockMaterialModifier(this.mat);
  }

  private hasMaterial(): boolean {
    return this.mat !== undefined;
  }

  private pillFill(): ResourceColor {
    return this.hasMaterial() ? Color.Transparent : Palette.glassLo();
  }

  /** Deep glass gradient when we paint it ourselves; transparent under material. */
  private pillGradient(): LinearGradientOptions {
    if (this.hasMaterial()) {
      return { angle: 180, colors: [[Color.Transparent, 0], [Color.Transparent, 1]] };
    }
    return { angle: 180, colors: [[Palette.glassHi(), 0], [Palette.glassLo(), 1]] };
  }

  private pillBlur(): BlurStyle {
    return this.hasMaterial() ? BlurStyle.NONE : BlurStyle.COMPONENT_ULTRA_THICK;
  }

  /** The styles pill stays expanded for its four sections, 翻译目标 included. */
  private expanded(): boolean {
    return Nav.rootOf(this.route) === Nav.STYLE || this.route === Nav.TRANSLATION;
  }

  /**
   * System immersive material for the floating dock (the「沉浸光感」look used by
   * Melotopia and HarmonyOS first-party apps). It is an API 26 surface, so older
   * devices keep the blur + gradient fallback painted below.
   * https://developer.huawei.com/consumer/cn/doc/harmonyos-references/js-apis-uimaterial
   */
  private dockMaterial(): SystemUiMaterial | undefined {
    try {
      if (deviceInfo.sdkApiVersion >= 26 && uiMaterial.isImmersiveMaterialSupported()) {
        const material = new uiMaterial.ImmersiveMaterial({
          style: uiMaterial.ImmersiveStyle.THIN,
          materialColor: Palette.dockTint(),
          applyShadow: true,
          interactive: false
        });
        console.info('[OpenLess Dock] immersive material active, api=' + deviceInfo.sdkApiVersion.toString());
        return material;
      }
      console.info('[OpenLess Dock] immersive material needs API 26, api=' + deviceInfo.sdkApiVersion.toString());
    } catch (error) {
      console.warn('[OpenLess Dock] immersive material unavailable');
    }
    return undefined;
  }

  private openStyle(section: number): void {
    Store.put<number>('styleSection', section);
    Nav.go(Nav.STYLE);
  }

  /** iOS swaps the whole dock with a spring, not a crossfade. */
  private animateDock(action: () => void): void {
    if (this.reduceMotion) {
      animateTo({ duration: Motion.reduced, curve: Curve.EaseOut }, () => {
        action();
      });
      return;
    }
    animateTo({ duration: Motion.dock, curve: Curve.Friction }, () => {
      action();
    });
  }

  /** ForEach retains each item; read the live route inside its reactive
   * attributes instead of capturing a computed Boolean when the item is created.
   */
  private primaryActive(id: string): boolean {
    return !this.expanded() && Nav.rootOf(this.route) === id;
  }

  build() {
    // iOS renders two bars: the primary pill and the styles pill. Collapsed =
    // 4 + 1; expanded = 词典 + the three style sections (ProductDock.swift:13-24).
    Row({ space: DOCK_GAP }) {
      Row() {
        if (this.expanded()) {
          this.item(Nav.VOCAB, '词典', 'dict')
        } else {
          ForEach(Nav.DOCK_MAIN, (id: string) => {
            this.item(id, Nav.label(id), id)
          }, (id: string) => 'dock-' + id)
        }
      }
      .id('dock-primary-platter')
      .layoutWeight(this.expanded() ? 0 : 1)
      .width(this.expanded() ? DOCK_HEIGHT : undefined)
      .constraintSize({ minHeight: DOCK_HEIGHT })
      .padding(Space.xxs)
      .linearGradient(this.pillGradient())
      .backgroundColor(this.pillFill())
      .backgroundBlurStyle(this.pillBlur())
      .borderRadius(Radius.pill)
      .border({ width: 0.5, color: Palette.glassEdge() })
      .shadow(floatShadow())
      .attributeModifier(this.materialModifier)

      Row() {
        if (this.expanded()) {
          this.styleItem('我的风格', 'style', 0)
          this.styleItem('风格市场', 'marketplace', 1)
          this.styleItem('翻译目标', 'translation', 2)
        } else {
          this.item(Nav.STYLE, '风格', 'style')
        }
      }
      .id('dock-style-platter')
      .layoutWeight(this.expanded() ? 1 : 0)
      .width(this.expanded() ? undefined : DOCK_HEIGHT)
      .constraintSize({ minHeight: DOCK_HEIGHT })
      .padding(Space.xxs)
      .linearGradient(this.pillGradient())
      .backgroundColor(this.pillFill())
      .backgroundBlurStyle(this.pillBlur())
      .borderRadius(Radius.pill)
      .border({ width: 0.5, color: Palette.glassEdge() })
      .shadow(floatShadow())
      .attributeModifier(this.materialModifier)
    }
    .width('100%')
    .padding({ left: Space.md, right: Space.md, top: Space.xs, bottom: Space.xs + this.navBarBottomVp })
  }

  @Builder
  item(id: string, label: string, key: string) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 2 }) {
        if (hasDockImage(id)) {
          Image(dockImageOf(id))
            .width(Size.icon).height(Size.icon)
            .objectFit(ImageFit.Contain)
            .fillColor(this.primaryActive(id) ? Palette.accent() : Palette.text1())
            .accessibilityLevel('no')
        } else {
          SymbolGlyph(symbolOf(id)).fontSize(Size.icon)
            .fontColor([this.primaryActive(id) ? Palette.accent() : Palette.text1()])
        }
        Text(label).fontSize(Type.caption2).lineHeight(Leading.caption2)
          .fontColor(this.primaryActive(id) ? Palette.accent() : Palette.text2())
          .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .width('100%')
    }
    .id('dock-' + key)
    .layoutWeight(1)
    .constraintSize({ minHeight: 54 })
    .borderRadius(Radius.pill)
    .backgroundColor(this.primaryActive(id) ? Palette.accentSoft() : Color.Transparent)
    .hoverEffect(HoverEffect.Highlight)
    .accessibilityText(label)
    .accessibilitySelected(this.primaryActive(id))
    .onClick(() => {
      if (id === Nav.STYLE) {
        this.animateDock(() => {
          Nav.openPrimary(Nav.STYLE);
        });
      } else {
        Nav.openPrimary(id);
      }
    })
  }

  @Builder
  styleItem(label: string, symbol: string, section: number) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 2 }) {
        if (hasDockImage(symbol)) {
          Image(dockImageOf(symbol))
            .width(Size.icon).height(Size.icon)
            .objectFit(ImageFit.Contain)
            .fillColor(this.styleActive(section) ? Palette.accent() : Palette.text1())
            .accessibilityLevel('no')
        } else {
          SymbolGlyph(symbolOf(symbol)).fontSize(Size.icon)
            .fontColor([this.styleActive(section) ? Palette.accent() : Palette.text1()])
        }
        Text(label).fontSize(Type.caption2).lineHeight(Leading.caption2)
          .fontColor(this.styleActive(section) ? Palette.accent() : Palette.text2())
          .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .width('100%')
    }
    .id('dock-style-' + section.toString())
    .layoutWeight(1)
    .constraintSize({ minHeight: 54 })
    .borderRadius(Radius.pill)
    .backgroundColor(this.styleActive(section) ? Palette.accentSoft() : Color.Transparent)
    .hoverEffect(HoverEffect.Highlight)
    .accessibilityText(label)
    .accessibilitySelected(this.styleActive(section))
    .onClick(() => {
      if (section === 2) Nav.go(Nav.TRANSLATION);
      else this.openStyle(section);
    })
  }

  private styleActive(section: number): boolean {
    if (section === 2) return this.route === Nav.TRANSLATION;
    return this.route === Nav.STYLE && this.section === section;
  }
}

/** Compact desktop rail: the same five destinations and selected-detail state as the dock. */
@Component
export struct ProductRail {
  @Prop route: string = Nav.OVERVIEW;
  @StorageLink('styleSection') section: number = 0;

  private active(id: string): boolean {
    const destination: string = this.route === Nav.TRANSLATION ? Nav.STYLE : Nav.rootOf(this.route);
    return destination === id;
  }

  build() {
    Scroll() {
      Column({ space: Space.xs }) {
        ForEach(Nav.items(), (item: NavItem) => {
          this.destination(item)
          if (item.id === Nav.STYLE && this.active(item.id)) {
            this.styleLink('我的风格', 0)
            this.styleLink('风格市场', 1)
            this.styleLink('翻译目标', 2)
          }
        }, (item: NavItem) => item.id)
      }
      .width('100%')
      .padding({ left: Space.xs, right: Space.xs, top: Space.md, bottom: Space.md })
    }
    .id('shell-navigation-rail')
    .width(Layout.RAIL_WIDTH)
    .height('100%')
    .align(Alignment.Top)
    .scrollBar(BarState.Off)
    .backgroundColor(Palette.bgElevated())
    .border({ width: { right: 0.5 }, color: Palette.line() })
  }

  @Builder
  destination(item: NavItem) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: Space.xxs }) {
        if (hasDockImage(item.id)) {
          Image(dockImageOf(item.id)).width(Size.icon).height(Size.icon)
            .objectFit(ImageFit.Contain).fillColor(this.active(item.id) ? Palette.accent() : Palette.icon1())
            .accessibilityLevel('no')
        } else {
          SymbolGlyph(symbolOf(item.id)).fontSize(Size.icon)
            .fontColor([this.active(item.id) ? Palette.accent() : Palette.icon1()])
        }
        Text(item.label).fontSize(Type.caption2).lineHeight(Leading.caption2)
          .fontColor(this.active(item.id) ? Palette.accent() : Palette.text2())
      }
      .width('100%')
    }
    .id('rail-' + item.id)
    .width('100%')
    .height(Size.row)
    .borderRadius(Radius.control)
    .backgroundColor(this.active(item.id) ? Palette.accentSoft() : Color.Transparent)
    .hoverEffect(HoverEffect.Highlight)
    .accessibilityText(item.label)
    .accessibilitySelected(this.active(item.id))
    .onClick(() => Nav.openPrimary(item.id))
  }

  private styleSelected(section: number): boolean {
    return section === 2 ? this.route === Nav.TRANSLATION : this.route === Nav.STYLE && this.section === section;
  }

  @Builder
  styleLink(label: string, section: number) {
    Button(label, { type: ButtonType.Normal })
      .id('rail-style-' + section.toString())
      .width('100%')
      .height(Size.touch)
      .padding(0)
      .fontSize(Type.caption2)
      .fontColor(this.styleSelected(section) ? Palette.accent() : Palette.text2())
      .borderRadius(Radius.control)
      .backgroundColor(this.styleSelected(section) ? Palette.accentSoft() : Color.Transparent)
      .hoverEffect(HoverEffect.Highlight)
      .accessibilitySelected(this.styleSelected(section))
      .onClick(() => {
        if (section === 2) Nav.go(Nav.TRANSLATION);
        else {
          Store.put<number>('styleSection', section);
          Nav.go(Nav.STYLE);
        }
      })
  }
}
