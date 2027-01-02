import { curves } from '@kit.ArkUI';
import { I18n } from '../common/I18n';
import { Layout, Leading, Palette, Radius, Size, Space, Type, dockShadow } from '../common/Theme';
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
  @Prop dockFollowing: boolean = false;
  @Prop vertical: boolean = false;
  @Prop dockFollowIndex: number = 0;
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

  @Styles
  glass() {
    // One resource-backed tint for both controls, including live theme changes.
    .backgroundColor(Color.Transparent)
    .backgroundEffect({ radius: 22, saturation: 1.6, brightness: 1, color: $r('app.color.subpage_glass') })
    .linearGradient({ angle: 180, colors: [['#18FFFFFF', 0], ['#00FFFFFF', 0.48]] })
    .borderRadius(Radius.pill)
    .borderWidth(0.75).borderColor({ top: '#85FFFFFF', left: Palette.glassEdge(),
      right: Palette.glassEdge(), bottom: Palette.glassEdge() })
    .shadow(dockShadow())
  }

  build() {
    if (this.vertical) {
      Scroll() {
        Column({ space: DOCK_GAP }) {
          if (Nav.DOCK_MAIN.includes(this.route)) {
            this.moreButton()
          }
          Column() {
            ForEach(Nav.DOCK_MAIN, (id: string) => {
              this.item(id, Nav.label(id), 'fold-' + id)
            }, (id: string) => 'fold-' + id)
          }.width(DOCK_HEIGHT).height(48 * Nav.DOCK_MAIN.length + 8).padding(4).glass()
        .enabled(!this.moreOpen)
        .hitTestBehavior(this.moreOpen ? HitTestMode.None : HitTestMode.Default)
        }.width('100%').padding({ top: Space.md, bottom: Space.md })
      }.width(Layout.RAIL_WIDTH).height('100%').align(Alignment.Bottom).scrollBar(BarState.Off)
        .id('shell-fold-rail')
    } else {
      this.horizontalDock()
    }
  }

  @Builder
  horizontalDock() {
    Row({ space: DOCK_GAP }) {
      Stack({ alignContent: Alignment.Start }) {
        SlidingSelection({ count: Nav.DOCK_MAIN.length, selected: this.activeIndex(),
          heightVp: 48, accent: true, selectionKey: this.route,
          followIndex: this.dockFollowIndex, following: this.dockFollowing })
        Row() {
          ForEach(Nav.DOCK_MAIN, (id: string) => {
            this.item(id, Nav.label(id), id)
          }, (id: string) => 'dock-' + id)
        }.width('100%')
      }
      .id('dock-primary-platter')
        .enabled(!this.moreOpen)
        .hitTestBehavior(this.moreOpen ? HitTestMode.None : HitTestMode.Default)
      .layoutWeight(1)
      .height(DOCK_HEIGHT)
      .padding(4)
      .glass()
      .clip(false)

      this.moreButton()
    }
    .width('100%').constraintSize({ maxWidth: Layout.DOCK_MAX })
    .padding({ left: 14, right: 14, top: 0, bottom: 0 })
  }

  @Builder
  moreButton() {
      Button({ type: ButtonType.Circle }) {
        Stack() {
          // Kubai's pointer-down quarter turn is independent of the CSS open state.
          DockIcon({ tab: 'plus', tap: $tap, ink: this.moreOpen ? Palette.accent() : Palette.text1() })
        }.width(22).height(22)
          .rotate({ angle: this.moreOpen ? 45 : 0, centerX: '50%', centerY: '50%', z: 1 })
          .animation({ duration: this.reduceMotion ? 0 : 340, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
      }
      .id(this.vertical ? 'fold-more' : 'dock-more')
      .width(DOCK_HEIGHT)
      .height(DOCK_HEIGHT)
      .accessibilityText(this.moreOpen ? '收起更多操作' : '展开更多操作')
      .stateEffect(false)
      .hoverEffect(HoverEffect.Highlight)
      .scale({ x: this.press.value('more'), y: this.press.value('more') })
      .onTouch((event: TouchEvent) => {
        if (event.type === TouchType.Down && !this.reduceMotion) this.tap = `plus:${++this.sequence}`;
        this.press.touch(this.getUIContext(), event, 'more', 0.92);
      })
      .onClick(() => {
        this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 200, curve: Curve.Friction }, () => {
          this.moreOpen = !this.moreOpen;
        });
      })
      .glass()
  }

  @Builder
  item(id: string, label: string, key: string) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 2 }) {
        DockIcon({ tab: id, tap: $tap, active: this.primaryActive(id),
          ink: this.primaryActive(id) ? Palette.accent(this.accentIndex) : Palette.text1() })
        Text(I18n.t(label, this.uiLanguage)).fontSize(Type.caption2).lineHeight(Leading.caption2)
          .fontWeight(this.primaryActive(id) ? 600 : 500)
          .fontColor(this.primaryActive(id) ? Palette.accent(this.accentIndex) : Palette.text2())
          .animation({ duration: this.reduceMotion ? 0 : 160, curve: Curve.EaseOut })
          .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .width('100%')
    }
    .id('dock-' + key)
    .width(this.vertical ? 48 : 'auto')
    .layoutWeight(1)
    .height(48)
    .borderRadius(Radius.pill)
    .backgroundColor(this.vertical && this.primaryActive(id) ? Palette.accentSoft(this.accentIndex) : Color.Transparent)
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
  @State private tap: string = '';
  private sequence: number = 0;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;

  build() {
    Column({ space: 2 }) {
      this.action('风格市场', Nav.MARKET, 1)
      this.action('翻译', Nav.TRANSLATION, 2)
      this.action('历史', Nav.HISTORY, 3)
    }.width(202).constraintSize({ maxWidth: '100%' })
      .id('dock-more-menu')
      .padding(Space.xs)
      .backgroundBlurStyle(BlurStyle.COMPONENT_REGULAR, { colorMode: ThemeColorMode.SYSTEM, adaptiveColor: AdaptiveColor.DEFAULT })
      .borderRadius(Radius.card).clip(true)
      .borderWidth(0.5).borderColor(Palette.glassEdge())
  }

  @Builder
  action(label: string, route: string, order: number) {
    Button({ type: ButtonType.Normal }) {
      Row({ space: 12 }) {
        DockIcon({ tab: route, ink: Palette.text1(), tap: $tap, delay: 95 + order * 24 })
        Text(label).fontSize(16).fontWeight(500).fontColor(Palette.text1())
      }.width('100%').padding({ left: 14, right: 14 })
        .scale({ x: this.tap.startsWith(route + ':') ? 0.96 : 1, y: this.tap.startsWith(route + ':') ? 0.94 : 1 })
        .animation({ duration: this.reduceMotion ? 0 : 80, curve: Curve.EaseOut })
    }
      .onTouch((event: TouchEvent) => {
        if (event.type === TouchType.Down) this.tap = `${route}:${++this.sequence}`;
        if (event.type === TouchType.Cancel || event.type === TouchType.Up) this.tap = '';
      })
      .transition(TransitionEffect.asymmetric(
        TransitionEffect.OPACITY.combine(TransitionEffect.translate({ y: 6 }))
          .animation({ duration: this.reduceMotion ? 0 : 216, delay: this.reduceMotion ? 0 : order * 24,
            curve: curves.cubicBezierCurve(0.22, 1, 0.36, 1) }),
        TransitionEffect.OPACITY.animation({ duration: this.reduceMotion ? 0 : 110 })))
      .width('100%').height(48).borderRadius(20).hoverEffect(HoverEffect.Highlight)
      .padding(0).accessibilityText(label).backgroundColor(Color.Transparent)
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
