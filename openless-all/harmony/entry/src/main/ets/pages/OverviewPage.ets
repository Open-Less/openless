import { cardShadow, HomeDesign, Layout, Leading, Palette, Size, Space, Type } from '../common/Theme';
import { PressFeedback, ErrorNote } from '../components/Kit';
import { symbolOf } from '../components/Icons';
import { Nav } from '../components/Nav';
import { Api } from '../data/Api';
import { ActivityDay, HistoryEntry } from '../data/Types';

interface HomeHero {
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
  { title: '按住说话，松手即写', subtitle: '在任意应用唤起键盘，自动识别并整理为自然表达', route: 'settings-keyboard' },
  { title: '按场景切换表达风格', subtitle: '口语精简、正式书信与技术文档一键切换', route: 'style' },
  { title: '端到端加密云同步', subtitle: '个人词典与自定义风格在多设备间安全流转', route: 'settings-account' }
];
const HOME_SHORTCUTS: HomeShortcut[] = [
  { title: '语音设置', symbol: 'mic', route: 'settings-models' },
  { title: '键盘设置', symbol: 'keyboard', route: 'settings-keyboard' },
  { title: '智能辅助与快捷', symbol: 'edit', route: 'settings-ime-assist' },
  { title: '添加键盘', symbol: 'add', route: 'settings-keyboard' }
];

/** Final mobile home: three horizontal Hero pages, three metrics, 2×2 shortcuts.
 * Hero visuals are illustrations, never a fake recording or authorization UI.
 * Core owns all data; no microphone, subwindow or local preference writer here.
 */
@Component
export struct OverviewPage {
  @State private press: PressFeedback = new PressFeedback();
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('backendRevision') @Watch('onRevision') revision: number = 0;
  @State private totalChars: number = 0;
  @State private totalRecords: number = 0;
  @State private savedMinutes: number = 0;
  @State private loading: boolean = true;
  @State private error: string = '';
  @State private heroIndex: number = 0;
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

  build() {
    Column() {
      Row({ space: Space.xs }) {
        Image($r('app.media.openless_icon')).width(32).height(32).objectFit(ImageFit.Contain)
          .accessibilityLevel('no')
        Text('OpenLess').fontSize(Type.section).fontWeight(FontWeight.Bold).fontColor(Palette.text1())
      }
      .width('100%').padding({ top: Space.xs, bottom: Space.sm })
      Scroll() {
        Column({ space: Space.md }) {
          this.heroCarousel()
          if (this.error.length > 0) {
            ErrorNote({ message: this.error, onRetry: () => this.reload() })
          }
          this.statistics()
          Text('设置').fontSize(Type.label).fontColor(Palette.text2()).width('100%')
            .padding({ left: Space.xxs })
          this.shortcuts()
        }
        .width('100%')
        .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      }
      .width('100%').layoutWeight(1).align(Alignment.Top)
      .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
    }
    .width('100%').height('100%')
    .padding({ left: Space.md, right: Space.md })
  }

  @Builder
  heroCarousel() {
    Swiper() {
      ForEach(HOME_HEROES, (hero: HomeHero, index: number) => {
        Button({ type: ButtonType.Normal }) {
          Column() {
            this.heroIllustration(index)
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
        .id('home-hero-' + index.toString())
        .width('100%').height('100%').padding(0).borderRadius(HomeDesign.heroRadius)
        .backgroundColor(Palette.card()).clip(true).shadow(cardShadow())
        .scale({ x: this.press.value(hero.title), y: this.press.value(hero.title) })
        .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, hero.title, 0.985))
        .accessibilityText(hero.title + '，打开' + Nav.label(hero.route))
        .onClick(() => Nav.go(hero.route))
      }, (hero: HomeHero) => hero.title)
    }
    .id('home-hero-carousel')
    .width('100%').height(HomeDesign.heroHeight)
    .autoPlay(false).loop(false)
    .indicator(Indicator.dot().itemWidth(6).itemHeight(6).selectedItemWidth(7).selectedItemHeight(7)
      .color(Palette.text3()).selectedColor(Palette.text1()).bottom(8))
    .onChange((index: number) => { this.heroIndex = index; })
    .accessibilityText('功能介绍，共三张，可横向滑动')
  }

  @Builder
  heroIllustration(index: number) {
    Column() {
      Column({ space: Space.sm }) {
        Row({ space: Space.xs }) {
          Image($r('app.media.openless_icon')).width(24).height(24).objectFit(ImageFit.Contain)
          Text('OpenLess').fontSize(HomeDesign.caption).fontWeight(FontWeight.Bold).fontColor(Palette.text1())
        }.width('100%')
        if (index === 0) {
          Row({ space: Space.xs }) {
            SymbolGlyph(symbolOf('mic')).fontSize(Size.iconLarge).fontColor([Palette.accent()])
            Text('把想法，自然说出来').fontSize(Type.label).fontColor(Palette.text1()).layoutWeight(1)
          }.width('100%').padding(Space.sm).backgroundColor(Palette.cardAlt()).borderRadius(16)
          ForEach(['Q W E R T Y', 'A S D F G H', 'Z X C V B N'], (row: string) => {
            Text(row).fontSize(HomeDesign.caption).fontColor(Palette.text2()).width('100%')
              .height(24).textAlign(TextAlign.Center).backgroundColor(Palette.cardAlt()).borderRadius(6)
          }, (row: string) => row)
        } else if (index === 1) {
          ForEach(['原文', '自然润色', '商务沟通'], (label: string) => {
            Row() {
              Text(label).fontSize(Type.label).fontColor(Palette.text1()).layoutWeight(1)
              if (label === '自然润色') {
                SymbolGlyph(symbolOf('check')).fontSize(Size.iconSmall).fontColor([Palette.accent()])
              }
            }.width('100%').padding(Space.xs).backgroundColor(Palette.cardAlt()).borderRadius(12)
          }, (label: string) => label)
        } else {
          SymbolGlyph(symbolOf('person')).fontSize(Type.metric).fontColor([Palette.accent()])
          Text('你的词典与表达风格').fontSize(Type.label).fontColor(Palette.text1())
          Text('安全连接，多端随行').fontSize(HomeDesign.caption).fontColor(Palette.text2())
        }
      }
      .width('82%').constraintSize({ maxWidth: 244 }).padding(Space.sm)
      .backgroundColor(Palette.card()).borderRadius(22).alignItems(HorizontalAlign.Center)
    }
    .width('100%').height(HomeDesign.heroStage).justifyContent(FlexAlign.Center)
    .linearGradient({ angle: 180, colors: [[Palette.hero(index), 0], [Palette.card(), 1]] })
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
            .minFontSize(16).maxFontSize(HomeDesign.statValue).heightAdaptivePolicy(TextHeightAdaptivePolicy.MIN_FONT_SIZE_FIRST)
          Text(unit).fontSize(HomeDesign.statLabel).fontColor(Palette.text2())
        }.justifyContent(FlexAlign.Center)
      }.width('100%')
    }
    .layoutWeight(1).padding(0).backgroundColor(Color.Transparent)
    .accessibilityText(label + ' ' + value.toString() + unit + '，查看历史')
    .onClick(() => Nav.go(Nav.HISTORY))
  }

  @Builder
  statistics() {
    Column({ space: Space.xs }) {
      Row({ space: Space.xs }) {
        this.statistic('输入总字数', this.totalChars, '字')
        this.statistic('累计记录', this.totalRecords, '条')
        this.statistic('节省时间', this.savedMinutes, '分钟')
      }
      .width('100%').padding({ left: 14, right: 14, top: 18, bottom: 18 })
      .backgroundColor(Palette.card()).borderRadius(HomeDesign.surfaceRadius).shadow(cardShadow())
    }.width('100%')
  }

  /** Exact KUBAI_LINE.outline geometry from the final mobile prototype's ic().
   * Generated light/dark resources preserve its proportions and optical centres.
   */
  @Builder
  shortcutIcon(symbol: string) {
    Row() {
      if (symbol === 'mic') {
        Image($r('app.media.home_shortcut_voice')).width(24).height(24).objectFit(ImageFit.Contain)
      } else if (symbol === 'edit') {
        Image($r('app.media.home_shortcut_typing')).width(24).height(24).objectFit(ImageFit.Contain)
      } else if (symbol === 'add') {
        Image($r('app.media.home_shortcut_install')).width(24).height(24).objectFit(ImageFit.Contain)
      } else {
        Image($r('app.media.home_shortcut_keyboard')).width(24).height(24).objectFit(ImageFit.Contain)
      }
    }
    .width(30).height(30).justifyContent(FlexAlign.Center).alignItems(VerticalAlign.Center)
    .accessibilityLevel('no-hide-descendants')
  }

  @Builder
  shortcuts() {
    GridRow({ columns: 2, gutter: 12 }) {
      ForEach(HOME_SHORTCUTS, (shortcut: HomeShortcut) => {
        GridCol() {
          Button({ type: ButtonType.Normal }) {
            Column({ space: 18 }) {
              this.shortcutIcon(shortcut.symbol)
              Row({ space: Space.xxs }) {
                Text(shortcut.title).fontSize(HomeDesign.shortcutLabel).fontColor(Palette.text1())
                  .layoutWeight(1).maxLines(1)
                SymbolGlyph(symbolOf('chevron_right')).fontSize(Size.iconSmall).fontColor([Palette.text3()])
              }.width('100%')
            }.width('100%').alignItems(HorizontalAlign.Start).padding(18)
          }
          .id('home-shortcut-' + shortcut.title)
          .width('100%').constraintSize({ minHeight: HomeDesign.shortcutHeight }).padding(0)
          .borderRadius(HomeDesign.surfaceRadius).backgroundColor(Palette.card()).shadow(cardShadow())
          .scale({ x: this.press.value(shortcut.title), y: this.press.value(shortcut.title) })
          .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, shortcut.title, 0.985))
          .accessibilityText(shortcut.title).onClick(() => Nav.go(shortcut.route))
        }
      }, (shortcut: HomeShortcut) => shortcut.title)
    }.width('100%')
  }
}
