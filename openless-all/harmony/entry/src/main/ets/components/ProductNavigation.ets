import { curves } from '@kit.ArkUI';
import { I18n } from '../common/I18n';
import { Layout, Leading, Palette, Radius, Size, Space, Type, dockShadow, floatShadow } from '../common/Theme';
import { DockIcon } from './DockIcon';
import { symbolOf } from './Icons';
import { Nav, NavItem } from './Nav';
import { PressFeedback, SlidingSelection } from './Kit';

// Final mobile design: a stable four-item dock and an independent 56vp action button.
const DOCK_HEIGHT: number = Layout.DOCK_HEIGHT;
const DOCK_GAP: number = 10;

/** Native Button gives touch, keyboard activation and focus one shared action.
 * Huawei multi-input guidance:
 * https://developer.huawei.com/consumer/cn/doc/best-practices-V14/bpta-multi-interaction-V14
 */
/** Final mobile DESIGN_SPEC.navV2: 概览 / 词典 / 风格 / 设置 + more actions.
 */
@Component
export struct ProductDock {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @State private press: PressFeedback = new PressFeedback();
  @Prop route: string = Nav.OVERVIEW;
  @State private tap: string = '';
  private sequence: number = 0;
  @Prop navBarBottomVp: number = 0;
  @Link moreOpen: boolean;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  @StorageLink('styleSection') section: number = 0;
  /** Secondary routes must map to their owning root instead of index -1,
   * otherwise the single indicator hides/jumps when opening a settings child.
   */
  private activeIndex(): number {
    const root: string = Nav.rootOf(Nav.isSecondary(this.route) ? Nav.backTarget(this.route) : this.route);
    return Nav.DOCK_MAIN.indexOf(root);
  }

  /** ForEach retains each item; read the live route inside its reactive
   * attributes instead of capturing a computed Boolean when the item is created.
   */
  private primaryActive(id: string): boolean {
    return Nav.rootOf(this.route) === id;
  }

  build() {
    Row({ space: DOCK_GAP }) {
      Stack({ alignContent: Alignment.Start }) {
        SlidingSelection({ count: Nav.DOCK_MAIN.length, selected: this.activeIndex(),
          heightVp: 54, accent: true, selectionKey: this.route })
        Row() {
          ForEach(Nav.DOCK_MAIN, (id: string) => {
            this.item(id, Nav.label(id), id)
          }, (id: string) => 'dock-' + id)
        }.width('100%')
      }
      .id('dock-primary-platter')
      .layoutWeight(1)
      .height(DOCK_HEIGHT)
      .padding(Space.xxs)
      .backgroundColor(Color.Transparent)
      .backgroundBlurStyle(BlurStyle.COMPONENT_THIN, { colorMode: ThemeColorMode.SYSTEM, adaptiveColor: AdaptiveColor.DEFAULT })
      .borderRadius(Radius.pill)
      .borderWidth(0.5).borderColor(Palette.glassEdge())
      .shadow(dockShadow())
      .clip(false)

      Button({ type: ButtonType.Circle }) {
        Stack() {
          Stack() {}.width(18).height(2.3).borderRadius(2).backgroundColor(Palette.text1())
          Stack() {}.height(18).width(2.3).borderRadius(2).backgroundColor(Palette.text1())
        }.width(22).height(22)
          .rotate({ angle: this.moreOpen ? 45 : 0, centerX: '50%', centerY: '50%', z: 1 })
          .animation({ duration: this.reduceMotion ? 0 : 340, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
      }
      .id('dock-more')
      .width(DOCK_HEIGHT)
      .height(DOCK_HEIGHT)
      .accessibilityText(this.moreOpen ? '收起更多操作' : '展开更多操作')
      .stateEffect(false)
      .hoverEffect(HoverEffect.Highlight)
      .scale({ x: this.press.value('more'), y: this.press.value('more') })
      .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, 'more', 0.92))
      .onClick(() => {
        this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 200, curve: Curve.Friction }, () => {
          this.moreOpen = !this.moreOpen;
        });
      })
      .backgroundColor(Color.Transparent)
      .backgroundBlurStyle(BlurStyle.COMPONENT_THIN, { colorMode: ThemeColorMode.SYSTEM, adaptiveColor: AdaptiveColor.DEFAULT })
      .borderRadius(Radius.pill)
      .borderWidth(0.5).borderColor(Palette.glassEdge())
      .shadow(dockShadow())
    }
    .width('100%').constraintSize({ maxWidth: Layout.DOCK_MAX })
    .padding({ left: Space.md, right: Space.md, top: 0, bottom: 0 })
  }

  @Builder
  item(id: string, label: string, key: string) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 2 }) {
        DockIcon({ tab: id, tap: this.tap,
          ink: this.primaryActive(id) ? Palette.accent(this.accentIndex) : Palette.text1() })
        Text(I18n.t(label, this.uiLanguage)).fontSize(Type.caption2).lineHeight(Leading.caption2)
          .fontColor(this.primaryActive(id) ? Palette.accent(this.accentIndex) : Palette.text2())
          .animation({ duration: this.reduceMotion ? 0 : 160, curve: Curve.EaseOut })
          .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .width('100%')
    }
    .id('dock-' + key)
    .layoutWeight(1)
    .height(54)
    .borderRadius(Radius.pill)
    .backgroundColor(Color.Transparent)
    // HTML .nav2-tab: scale feedback only; never a native pressed dark layer.
    .stateEffect(false)
    .scale({ x: this.press.value(id), y: this.press.value(id) })
    .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, id, 0.93))
    .hoverEffect(HoverEffect.Highlight)
    .accessibilityText(label)
    .accessibilitySelected(this.primaryActive(id))
    .onClick(() => {
      this.moreOpen = false;
      if (!this.reduceMotion) this.tap = `${id}:${++this.sequence}`;
      Nav.openPrimary(id);
    })
  }

}

/** In-tree, non-modal actions: the Settings tab remains directly tappable. */
@Component
export struct DockMoreMenu {
  @Link moreOpen: boolean;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;

  build() {
    Stack() {
      Scroll() {
        Column() {
          this.action('风格市场', Nav.MARKET, 1)
          this.action('翻译', Nav.TRANSLATION, 2)
          this.action('历史', Nav.HISTORY, 3)
          this.action('选取助手（应用内）', Nav.SELECTION, 4)
        }.width('100%')
      }
      .constraintSize({ maxHeight: Size.touch * 4 + Space.xs * 2 + 1 })
      .id('dock-more-menu')
      .width('100%').padding(Space.xs)
      .backgroundBlurStyle(BlurStyle.COMPONENT_THICK, { colorMode: ThemeColorMode.SYSTEM, adaptiveColor: AdaptiveColor.DEFAULT })
      .borderRadius(Radius.card).clip(true)
      .borderWidth(0.5).borderColor(Palette.glassEdge())
    }.width(224).constraintSize({ maxWidth: '100%' }).borderRadius(Radius.card).clip(false).shadow(floatShadow())
  }

  @Builder
  action(label: string, route: string, order: number) {
    Button(label, { type: ButtonType.Normal })
      .transition(TransitionEffect.asymmetric(
        TransitionEffect.OPACITY.combine(TransitionEffect.translate({ y: 6 }))
          .combine(TransitionEffect.scale({ x: 0.94, y: 0.94 }))
          .animation({ duration: this.reduceMotion ? 0 : 270, delay: this.reduceMotion ? 0 : order * 42,
            curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) }),
        TransitionEffect.OPACITY.animation({ duration: this.reduceMotion ? 0 : 110 })))
      .width('100%').height(Size.touch).borderRadius(Radius.control).hoverEffect(HoverEffect.Highlight)
      .fontSize(Type.label).fontColor(Palette.text1()).backgroundColor(Color.Transparent)
      .onClick(() => {
        this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 180, curve: Curve.Friction }, () => {
          this.moreOpen = false;
        });
        // Routing is synchronous and never waits for a presentation callback.
        Nav.go(route);
      })
  }
}

/** Compact desktop rail: the same five destinations and selected-detail state as the dock. */
@Component
export struct ProductRail {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @Prop route: string = Nav.OVERVIEW;
  @StorageLink('styleSection') section: number = 0;

  private active(id: string): boolean {
    const destination: string = this.route === Nav.HISTORY ? Nav.HISTORY : Nav.rootOf(this.route);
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
        SymbolGlyph(symbolOf(item.id)).fontSize(Size.icon)
          .fontColor([this.active(item.id) ? Palette.accent(this.accentIndex) : Palette.icon1()]).accessibilityLevel('no')
        Text(I18n.t(item.label, this.uiLanguage)).fontSize(Type.caption2).lineHeight(Leading.caption2)
          .fontColor(this.active(item.id) ? Palette.accent(this.accentIndex) : Palette.text2())
      }
      .width('100%')
    }
    .id('rail-' + item.id)
    .width('100%')
    .height(Size.row)
    .borderRadius(Radius.control)
    .backgroundColor(this.active(item.id) ? Palette.accentSoft(this.accentIndex) : Color.Transparent)
    .hoverEffect(HoverEffect.Highlight)
    .accessibilityText(item.label)
    .accessibilitySelected(this.active(item.id))
    .onClick(() => Nav.openPrimary(item.id))
  }

  private styleSelected(section: number): boolean {
    if (section === 2) return this.route === Nav.TRANSLATION;
    return section === 1 ? this.route === Nav.MARKET : this.route === Nav.STYLE;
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
          Nav.go(section === 1 ? Nav.MARKET : Nav.STYLE);
        }
      })
  }
}
