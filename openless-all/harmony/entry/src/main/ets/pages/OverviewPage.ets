import { cardShadow, HomeDesign, Layout, Leading, Palette, Radius, Size, Space, Type } from '../common/Theme';
import { PressFeedback, ErrorNote, SectionTitle } from '../components/Kit';
import { symbolOf } from '../components/Icons';
import { Nav } from '../components/Nav';
import { Api } from '../data/Api';
import { ActivityDay, HistoryEntry } from '../data/Types';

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
  { title: '添加键盘', symbol: 'add', route: 'settings-installation' }
];

/** Final mobile home: three horizontal Hero pages, three metrics, 2×2 shortcuts.
 * Hero visuals are illustrations, never a fake recording or authorization UI.
 * Core owns all data; no microphone, subwindow or local preference writer here.
 */
@Component
export struct OverviewPage {
  @State private hoveredShortcut: string = '';
  @StorageLink('reduceMotion') private reduceMotion: boolean = false;
  @State private press: PressFeedback = new PressFeedback();
  @StorageLink('portrait') portrait: boolean = true;
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('backendRevision') @Watch('onRevision') revision: number = 0;
  @State private totalChars: number = 0;
  @State private totalRecords: number = 0;
  @State private savedMinutes: number = 0;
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

  private nonnegative(value: number | undefined): number {
    return value !== undefined && Number.isFinite(value) ? Math.max(0, value) : 0;
  }

  private updateMetrics(activity: ActivityDay[], history: HistoryEntry[]): void {
    let chars: number = 0;
    let durationMs: number = 0;
    for (let index: number = 0; index < activity.length; index++) {
      chars += this.nonnegative(activity[index].chars);
      durationMs += this.nonnegative(activity[index].durationMs);
    }
    this.totalChars = Math.floor(chars);
    this.totalRecords = history.length;
    // Explicit estimate, not a fabricated backend metric: 40 typed chars/minute.
    this.savedMinutes = Math.max(0, Math.floor(chars / 40 - durationMs / 60000));
  }

  private async reload(): Promise<void> {
    const generation: number = ++this.readGeneration;
    this.loading = true;
    try {
      const activity: ActivityDay[] = await Api.activity();
      const history: HistoryEntry[] = await Api.history();
      if (!this.viewActive || generation !== this.readGeneration) return;
      this.updateMetrics(activity, history);
      this.error = '';
    } catch (error) {
      if (this.viewActive && generation === this.readGeneration) this.error = (error as Error).message;
    } finally {
      if (this.viewActive && generation === this.readGeneration) this.loading = false;
    }
  }

  private homeScroller: Scroller = new Scroller();
  @State private homeScrolled: boolean = false;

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
          this.heroCarousel()
          if (this.error.length > 0) {
            ErrorNote({ message: this.error, onRetry: () => this.reload() })
          }
          if (!this.loading && !this.error && this.totalRecords === 0 && this.totalChars === 0) {
            Column({ space: Space.sm }) {
              Text('还没有输入数据').fontColor(Palette.text2())
              Button('开始使用').onClick(() => Nav.go('settings-installation'))
            }.width('100%').padding(Space.md).backgroundColor(Palette.card()).borderRadius(Radius.card)
          } else {
            this.statistics()
          }
          SectionTitle({ title: Layout.isWide(this.bp) ? '快捷入口' : '设置' })
          this.shortcuts()
        }
        .width('100%')
        .padding({ top: 52, left: Space.md, right: Space.md, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      }
      .width('100%').height('100%').align(Alignment.Top)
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

  @Builder
  statistic(label: string, value: number, unit: string) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 6 }) {
        Text(label).fontSize(HomeDesign.statLabel).fontColor(Palette.text2()).maxLines(1)
        Row({ space: 3 }) {
          Text(this.loading ? '—' : value.toLocaleString()).fontSize(HomeDesign.statValue)
            .fontWeight(FontWeight.Bold).fontColor(Palette.text1()).maxLines(1)
            .minFontSize(16).maxFontSize(HomeDesign.statValue).flexShrink(1).heightAdaptivePolicy(TextHeightAdaptivePolicy.MIN_FONT_SIZE_FIRST)
          Text(unit).fontSize(HomeDesign.statLabel).fontColor(Palette.text2())
        }.justifyContent(FlexAlign.Center)
      }.width('100%')
    }
    .layoutWeight(1).padding(0).backgroundColor(Color.Transparent)
    .accessibilityText(label + ' ' + value.toString() + unit + '，查看历史')
    .scale({ x: this.press.value('history'), y: this.press.value('history') })
    .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, 'history'))
    .onClick(() => Nav.go(Nav.HISTORY))
  }

  @Builder
  statistics() {
    Stack() {
      Row({ space: Space.xs }) {
        this.statistic('输入总字数', this.totalChars, '字')
        this.statistic('累计记录', this.totalRecords, '条')
        this.statistic('节省时间', this.savedMinutes, '分钟')
      }
      .width('100%').padding({ left: 14, right: 14, top: 18, bottom: 18 })
      .backgroundColor(Palette.card()).borderRadius(HomeDesign.surfaceRadius)
      .borderWidth(1).borderColor(Palette.surfaceEdge()).clip(true)
    }.width('100%').borderRadius(HomeDesign.surfaceRadius).clip(false).shadow(cardShadow())
  }

  private iconScale(title: string): number {
    if (this.reduceMotion) return 1;
    return this.press.value(title) < 1 ? 0.84 : this.hoveredShortcut === title ? 1.12 : 1;
  }

  @Builder
  shortcutIcon(symbol: string, title: string) {
    Stack() {
      if (symbol === 'mic' || symbol === 'keyboard' || symbol === 'edit' || symbol === 'add') {
        Image(symbol === 'mic' ? $r('app.media.home_shortcut_voice') :
          symbol === 'keyboard' ? $r('app.media.home_shortcut_keyboard') :
            symbol === 'edit' ? $r('app.media.home_shortcut_typing') : $r('app.media.home_keyboard_plus'))
          .width(24).height(24)
      } else {
        SymbolGlyph(symbolOf(symbol)).fontSize(24).fontColor([Palette.text1()])
      }
    }.scale({ x: this.iconScale(title), y: this.iconScale(title) }).accessibilityLevel('no')
  }

  @Builder
  shortcuts() {
    GridRow({ columns: this.portrait || this.bp === Layout.SM ? 2 : 4, gutter: this.portrait ? 12 : Layout.columnGap(this.bp) }) {
      ForEach(Layout.isWide(this.bp) ? WIDE_SHORTCUTS : HOME_SHORTCUTS,
        (shortcut: HomeShortcut) => {
        GridCol() {
          Stack() {
            Button({ type: ButtonType.Normal }) {
              Column({ space: 18 }) {
                this.shortcutIcon(shortcut.symbol, shortcut.title)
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
            .scale({ x: this.press.value(shortcut.title), y: this.press.value(shortcut.title) })
            .onHover((inside: boolean) => {
              this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 180, curve: Curve.Friction }, () => {
                this.hoveredShortcut = inside ? shortcut.title : '';
              });
            })
            .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, shortcut.title, 0.975))
            .accessibilityText(shortcut.title).onClick(() => Nav.go(shortcut.route))
          }.width('100%').borderRadius(HomeDesign.surfaceRadius).clip(false).shadow(cardShadow())
        }
      }, (shortcut: HomeShortcut) => shortcut.title)
    }.width('100%')
  }
}
