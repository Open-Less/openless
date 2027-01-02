import { cardShadow, HomeDesign, Layout, Leading, Palette, Radius, Size, Space, Type } from '../common/Theme';
import { PressFeedback, ErrorNote, SectionTitle } from '../components/Kit';
import { deviceInfo } from '@kit.BasicServicesKit';
import { symbolOf } from '../components/Icons';
import { Nav } from '../components/Nav';
import { Api } from '../data/Api';
import { OverviewSnapshot } from '../data/OverviewSnapshot';

interface HomeHero {
  illustration: number;
  title: string;
  subtitle: string;
  route: string;
}
interface HomeShortcut {
  title: string;
  symbol: string;
  route: string;
}
const HOME_HEROES: HomeHero[] = [
  { illustration: 0, title: '按住说话，松手即写', subtitle: '在任意应用唤起键盘，自动识别并整理为自然表达', route: 'settings-keyboard' },
  { illustration: 1, title: '按场景切换表达风格', subtitle: '口语精简、正式书信与技术文档一键切换', route: 'style' },
  { illustration: 2, title: '端到端加密云同步', subtitle: '个人词典与自定义风格在多设备间安全流转', route: 'settings-account' }
];
const WIDE_SHORTCUTS: HomeShortcut[] = [
  { title: '语音设置', symbol: 'mic', route: 'settings-models' },
  { title: '风格市场', symbol: 'style', route: Nav.MARKET },
  { title: '翻译', symbol: 'translation', route: Nav.TRANSLATION },
  { title: '历史', symbol: 'history', route: Nav.HISTORY }
];
const HOME_SHORTCUTS: HomeShortcut[] = [
  { title: '语音设置', symbol: 'mic', route: 'settings-models' },
  { title: '键盘设置', symbol: 'keyboard', route: 'settings-keyboard' },
  { title: '输入习惯', symbol: 'edit', route: 'settings-ime-assist' },
  { title: '历史', symbol: 'history', route: Nav.HISTORY }
];
// Half-fold ridge clearance, from ios-adaptive-preview.css data-layout=half:
// --column is 50vw - 12px and the ridge wash spans 50vw +/- 12px, leaving a
// 24vp gutter centred on the fold. The right rail (86vp) is already deducted
// by the outer shell, so the ridge sits 43vp right of this pane's centre.
const FOLD_RAIL_WIDTH: number = 86;
const FOLD_RIDGE_CLEARANCE: number = 12;
const HALF_LEFT_MIN: number = 280;
const HALF_RIGHT_MIN: number = 240;

/** Final mobile home: three horizontal Hero pages, two metrics, 2×2 shortcuts.
 * Hero visuals are illustrations, never a fake recording or authorization UI.
 * Core owns all data; no microphone, subwindow or local preference writer here.
 */
@Component
export struct OverviewPage {
  @State private hoveredShortcut: string = '';
  @StorageLink('reduceMotion') private reduceMotion: boolean = false;
  @State private press: PressFeedback = new PressFeedback();
  @StorageLink('portrait') portrait: boolean = true;
  @StorageLink('foldHalf') foldHalf: boolean = false;
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('backendRevision') @Watch('onRevision') revision: number = 0;
  @State private snapshot: OverviewSnapshot = new OverviewSnapshot([]);
  @State private hasSnapshot: boolean = false;
  @State private loading: boolean = true;
  @State private error: string = '';
  private viewActive: boolean = false;
  private readGeneration: number = 0;

  aboutToAppear(): void {
    this.viewActive = true;
    Api.takeSplashPlayback();
    this.reload();
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.readGeneration++;
  }

  private onRevision(): void {
    if (this.viewActive) this.reload();
  }

  private async reload(): Promise<void> {
    const generation = ++this.readGeneration;
    this.loading = !this.hasSnapshot;
    try {
      const next = new OverviewSnapshot(await Api.activity());
      if (!this.viewActive || generation !== this.readGeneration) return;
      this.snapshot = next;
      this.hasSnapshot = true;
      this.error = '';
    } catch (error) {
      if (this.viewActive && generation === this.readGeneration) this.error = (error as Error).message;
    } finally {
      if (this.viewActive && generation === this.readGeneration) this.loading = false;
    }
  }

  private homeScroller: Scroller = new Scroller();
  @State private homeScrolled: boolean = false;
  @State private roomForColumns: boolean = false;
  @State private homeWidth: number = 0;

  private splitHome(): boolean {
    return !this.portrait && this.roomForColumns;
  }

  // Physical fold line, in this pane's coordinates. The outer shell already
  // removed the 86vp right rail, so the full-window midpoint (50vw) is half
  // the rail width to the right of this pane's own centre.
  private ridgeCenter(): number {
    return this.homeWidth / 2 + FOLD_RAIL_WIDTH / 2;
  }

  private halfLeftWidth(): number {
    return this.ridgeCenter() - FOLD_RIDGE_CLEARANCE - Space.md;
  }

  private halfRightWidth(): number {
    return this.homeWidth - this.ridgeCenter() - FOLD_RIDGE_CLEARANCE - Space.md;
  }

  private halfColumns(): boolean {
    return this.foldHalf && this.splitHome() &&
      this.halfLeftWidth() >= HALF_LEFT_MIN && this.halfRightWidth() >= HALF_RIGHT_MIN;
  }

  build() {
    Stack({ alignContent: Alignment.Top }) {
      Row({ space: Space.xs }) {
        Image($r('app.media.openless_icon')).width(32).height(32).objectFit(ImageFit.Contain)
          .accessibilityLevel('no')
        Text('OpenLess').fontSize(Type.section).fontWeight(FontWeight.Bold).fontColor(Palette.text1())
      }
      .width('100%').height(52).padding({ left: Space.md }).zIndex(2)
      .hitTestBehavior(HitTestMode.None)
      Column().width('100%').height(92).translate({ y: -8 }).zIndex(1)
        .backdropBlur(this.homeScrolled ? 22 : 0)
        .linearGradient({ direction: GradientDirection.Bottom, colors: [
          [Palette.bg(), 0], [Palette.bg(), 0.48], [Palette.bgTransparent(), 1]
        ] })
        .opacity(this.homeScrolled ? 0.9 : 0)
        .animation({ duration: this.reduceMotion ? 0 : 200, curve: Curve.EaseOut })
        .hitTestBehavior(HitTestMode.None)
      Scroll(this.homeScroller) {
        Column({ space: Space.md }) {
          if (this.splitHome()) {
            Row({ space: this.halfColumns() ? Space.lg : Space.md }) {
              Column() { this.heroCarousel() }.layoutWeight(this.halfColumns() ? this.halfLeftWidth() : 320)
              Column({ space: Space.md }) {
                SectionTitle({ title: '快捷入口' })
                this.shortcuts()
              }.layoutWeight(this.halfColumns() ? this.halfRightWidth() : 304)
            }.width('100%').alignItems(VerticalAlign.Top)
          } else {
            this.heroCarousel()
          }
          if (this.error.length > 0) {
            ErrorNote({ message: this.error, onRetry: () => this.reload() })
          }
          if (this.hasSnapshot || this.loading) {
            this.statistics()
          }
          if (deviceInfo.deviceType !== '2in1') {
            this.keyboardSetup()
          }
          if (!this.splitHome()) {
            SectionTitle({ title: '快捷入口' })
            this.shortcuts()
          }
        }
        .width('100%')
        .padding({ top: 52, left: Space.md, right: Space.md, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      }
      .width('100%').height('100%').align(Alignment.Top)
      .onAreaChange((_old: Area, area: Area) => {
        const width: number = Number(area.width);
        if (Math.abs(width - this.homeWidth) > 0.5) this.homeWidth = width;
        const fits = Layout.splitOverview(width);
        if (fits !== this.roomForColumns) this.roomForColumns = fits;
      })
      .onDidScroll(() => { this.homeScrolled = this.homeScroller.currentOffset().yOffset > 0; })
      .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
    }
    .width('100%').height('100%')
  }

  @Builder
  heroCarousel() {
    Stack() {
      Swiper() {
        ForEach(HOME_HEROES.filter((hero: HomeHero) => Nav.available(hero.route, Layout.isWide(this.bp))),
          (hero: HomeHero) => {
          Button({ type: ButtonType.Normal }) {
            Column() {
              this.heroIllustration(hero.illustration)
              Column({ space: Space.xxs }) {
                Text(hero.title).fontSize(HomeDesign.heroTitle).fontWeight(FontWeight.Bold)
                  .fontColor(Palette.text1()).width('100%').maxLines(2)
                Text(hero.subtitle).fontSize(HomeDesign.caption).fontColor(Palette.text2())
                  .width('100%').maxLines(3).lineHeight(Leading.caption)
              }
              .width('100%').layoutWeight(1).alignItems(HorizontalAlign.Start)
              .padding({ left: 18, right: 18, top: 15, bottom: 24 })
            }.width('100%').height('100%')
          }
          .id('home-hero-' + hero.illustration.toString())
          .width('100%').height('100%').padding(0).borderRadius(HomeDesign.heroRadius)
          .backgroundColor(Palette.card()).borderWidth(1).borderColor(Palette.surfaceEdge())
          .clip(true)
          .scale({ x: this.press.value(hero.title), y: this.press.value(hero.title) })
          .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, hero.title, 0.985))
          .accessibilityText(hero.title + '，打开' + Nav.label(hero.route))
          .onClick(() => Nav.go(hero.route))
        }, (hero: HomeHero) => hero.title)
      }
      .borderRadius(HomeDesign.heroRadius).clip(true)
      .id('home-hero-carousel')
      .width('100%').height(HomeDesign.heroHeight)
      .autoPlay(false).loop(false)
      .indicator(Indicator.dot().itemWidth(6).itemHeight(6).selectedItemWidth(7).selectedItemHeight(7)
        .color(Palette.text3()).selectedColor(Palette.text1()).right(18).bottom(8))
      .accessibilityText(Layout.isWide(this.bp) ? '功能介绍，共两张，可横向滑动' : '功能介绍，共三张，可横向滑动')
    }.width('100%').borderRadius(HomeDesign.heroRadius).clip(false).shadow(cardShadow())
  }

  @Builder
  heroIllustration(index: number) {
    Column() {
      // Full 359 × 224 CSS stage captured at 3x, with theme-specific sky and shadows.
      if (index === 0) {
        Image($r('app.media.home_hero_0')).width('100%').height('100%').objectFit(ImageFit.Cover)
      } else if (index === 1) {
        Image($r('app.media.home_hero_1')).width('100%').height('100%').objectFit(ImageFit.Cover)
      } else {
        Image($r('app.media.home_hero_2')).width('100%').height('100%').objectFit(ImageFit.Cover)
      }
    }
    .width('100%').height(HomeDesign.heroStage).justifyContent(FlexAlign.Center)
    .backgroundColor(Palette.cardAlt())
    .accessibilityLevel('no-hide-descendants')
    .hitTestBehavior(HitTestMode.None)
  }

  private statDetail(isCount: boolean): string {
    return isCount ? '共 ' + this.snapshot.chars.toLocaleString() + ' 字' : '按每分钟 40 字估算';
  }

  @Builder
  statistic(label: string, unit: string, isCount: boolean) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: Space.xs }) {
        Text(label).fontSize(Type.label).fontColor(Palette.text2()).maxLines(2)
        Row({ space: 4 }) {
          Text(this.loading ? '—' : (isCount ? this.snapshot.count : this.snapshot.minutes).toLocaleString()).fontSize(HomeDesign.statValue)
            .fontWeight(FontWeight.Bold).fontColor(Palette.text1()).maxLines(1)
            .minFontSize(14).maxFontSize(HomeDesign.statValue).flexShrink(1)
            .heightAdaptivePolicy(TextHeightAdaptivePolicy.MIN_FONT_SIZE_FIRST)
          Text(unit).fontSize(HomeDesign.statLabel).fontColor(Palette.text2())
        }
        Text(this.loading ? ' ' : this.statDetail(isCount)).fontSize(Type.caption2).fontColor(Palette.text2()).maxLines(2)
      }.width('100%').alignItems(HorizontalAlign.Start).padding(Space.md)
    }
    .layoutWeight(1).padding(0).backgroundColor(Palette.card()).borderRadius(HomeDesign.surfaceRadius)
    .borderWidth(1).borderColor(Palette.surfaceEdge()).shadow(cardShadow())
    .accessibilityText(this.loading ? label + '，加载中' : label + ' ' + (isCount ? this.snapshot.count : this.snapshot.minutes).toString() + unit + '，' + this.statDetail(isCount) + '，查看历史')
    .scale({ x: this.press.value(label), y: this.press.value(label) })
    .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, label))
    .onClick(() => Nav.go(Nav.HISTORY))
  }

  @Builder
  statistics() {
    Row({ space: 12 }) {
      this.statistic('总输入次数', '次', true)
      this.statistic('预计节省时间', '分钟', false)
    }.width('100%').alignItems(VerticalAlign.Top)
  }

  @Builder
  keyboardSetup() {
    Button({ type: ButtonType.Normal }) {
      Row({ space: 12 }) {
        Image($r('app.media.home_keyboard_plus')).width(26).height(26).accessibilityLevel('no')
        Text('添加 OpenLess 键盘').fontSize(Type.body).fontWeight(FontWeight.Medium)
          .fontColor(Palette.text1()).layoutWeight(1).maxLines(2)
        SymbolGlyph(symbolOf('chevron_right')).fontSize(Size.iconSmall).fontColor([Palette.text3()])
      }.width('100%').padding(Space.md)
    }
    .id('home-keyboard-setup').width('100%').padding(0).backgroundColor(Palette.card())
    .borderRadius(HomeDesign.surfaceRadius).borderWidth(1).borderColor(Palette.surfaceEdge()).shadow(cardShadow())
    .accessibilityText('添加 OpenLess 键盘').onClick(() => Nav.openDeepLink('settings-installation'))
  }


  private shortcutScale(title: string): number {
    if (this.reduceMotion) return 1;
    const pressed = this.press.value(title);
    return pressed < 1 ? pressed : this.hoveredShortcut === title ? 1.015 : 1;
  }

  @Builder
  shortcutIcon(symbol: string) {
    Stack() {
      if (symbol === 'mic' || symbol === 'keyboard' || symbol === 'edit' || symbol === 'add') {
        Image(symbol === 'mic' ? $r('app.media.home_shortcut_voice') :
          symbol === 'keyboard' ? $r('app.media.home_shortcut_keyboard') :
            symbol === 'edit' ? $r('app.media.home_shortcut_typing') : $r('app.media.home_keyboard_plus'))
          .width(24).height(24)
      } else {
        SymbolGlyph(symbolOf(symbol)).fontSize(24).fontColor([Palette.text1()])
      }
    }.accessibilityLevel('no')
  }

  @Builder
  shortcuts() {
    GridRow({ columns: 2, gutter: this.portrait ? 12 : Layout.columnGap(this.bp) }) {
      ForEach(Layout.isWide(this.bp) && deviceInfo.deviceType === '2in1' ? WIDE_SHORTCUTS : HOME_SHORTCUTS,
        (shortcut: HomeShortcut) => {
        GridCol() {
          Stack() {
            Button({ type: ButtonType.Normal }) {
              Column({ space: 18 }) {
                this.shortcutIcon(shortcut.symbol)
                Row({ space: Space.xxs }) {
                  Text(shortcut.title).fontSize(HomeDesign.shortcutLabel).fontColor(Palette.text1())
                    .fontWeight(500).flexShrink(1).maxLines(2)
                  SymbolGlyph(symbolOf('chevron_right')).fontSize(Size.iconSmall).fontColor([Palette.text3()])
                }.width('100%')
              }.width('100%').alignItems(HorizontalAlign.Start).padding({ left: 18, right: 18, top: 18, bottom: 16 })
            }
            .id('home-shortcut-' + shortcut.title)
            .width('100%').constraintSize({ minHeight: HomeDesign.shortcutHeight }).padding(0)
            .borderRadius(HomeDesign.surfaceRadius).backgroundColor(Palette.card())
            .borderWidth(1).borderColor(Palette.surfaceEdge()).clip(true).hoverEffect(HoverEffect.Highlight)
            .onHover((inside: boolean) => {
              this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 180, curve: Curve.Friction }, () => {
                this.hoveredShortcut = inside ? shortcut.title : '';
              });
            })
            .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, shortcut.title, 0.975))
            .accessibilityText(shortcut.title).onClick(() => { Nav.openDeepLink(shortcut.route); })
          }.width('100%').borderRadius(HomeDesign.surfaceRadius).clip(false).shadow(cardShadow())
            .scale({ x: this.shortcutScale(shortcut.title), y: this.shortcutScale(shortcut.title) })
        }
      }, (shortcut: HomeShortcut) => shortcut.title)
    }.width('100%')
  }
}
