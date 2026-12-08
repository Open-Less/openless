import { I18n } from '../../common/I18n';
import { Layout, Leading, Motion, Palette, Space, Type } from '../../common/Theme';
import { PressFeedback, ErrorNote, Surface, Tag, TextButton, TonalButton } from '../Kit';
import { symbolOf } from '../Icons';
import { HistoryTextCard } from './HistoryTextCard';

/** Native mobile detail, also used in the wide workspace's right column.
 * AppShell owns the single secondary back bar and Index owns system insets.
 * This document owns only its heading/body; deletion stays on the history list.
 * Playback and all persisted mutations remain owned by HistoryPage.
 */
@Component
export struct HistoryDetail {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @StorageLink('bp') bp: string = Layout.MD;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  @State private press: PressFeedback = new PressFeedback();
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @Prop recordId: string = '';
  @Prop status: string = '';
  @Prop date: string = '';
  @Prop duration: string = '';
  @Prop appName: string = '';
  @Prop failed: boolean = false;
  @Prop finalText: string = '';
  @Prop originalText: string = '';
  @Prop correctedText: string = '';
  @Prop hasAudio: boolean = false;
  @Prop playing: boolean = false;
  @Prop busy: boolean = false;
  @Prop canPolish: boolean = false;
  @Prop showRepolish: boolean = false;
  @Prop styleLabel: string = '';
  @Prop repolished: string = '';
  @Prop failure: string = '';
  @State private expandedId: string = '';
  onPlay: () => void = () => {};
  onCopyFinal: () => void = () => {};
  onCopyOriginal: () => void = () => {};
  onCopyCorrected: () => void = () => {};
  onCopyRepolished: () => void = () => {};
  onRetranscribe: () => void = () => {};
  onPickStyle: () => void = () => {};

  private toggleComparison(): void {
    this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.EaseInOut }, () => {
      this.expandedId = this.expandedId === this.recordId ? '' : this.recordId;
    });
  }

  private resultText(): string {
    return this.finalText.length > 0 ? this.finalText : this.originalText;
  }

  private hasComparison(): boolean {
    return (this.originalText.length > 0 && this.originalText !== this.resultText()) ||
      (this.correctedText.length > 0 && this.correctedText !== this.originalText &&
        this.correctedText !== this.resultText());
  }

  build() {
    Column({ space: Space.sm }) {
      Row() {
        Text('记录详情').fontSize(Type.pageTitle).fontWeight(FontWeight.Bold)
          .fontColor(Palette.text1()).layoutWeight(1).maxLines(1)
      }.width('100%').height(52)

      Scroll() {
        Column({ space: Space.md }) {
          this.summaryCard()
          if (this.failure.length > 0) {
            ErrorNote({ message: this.failure })
          }
          if (this.busy) {
            Row({ space: Space.xs }) {
              LoadingProgress().width(20).height(20).color(Palette.accent())
              Text('正在处理，请稍候…').fontSize(Type.caption).fontColor(Palette.text2())
            }.width('100%')
          }
          if (this.hasAudio) {
            this.audioCard()
          }
          if (this.resultText().length > 0) {
            HistoryTextCard({ title: this.finalText.length > 0 ? '最终文本' : '已保留的原文',
              hint: this.resultText().length.toString() + ' 字 · 长按可选择文字',
              text: this.resultText(), primary: true, onCopy: () => this.onCopyFinal() })
          } else {
            Surface({ inset: Space.lg }) {
              Column({ space: Space.xs }) {
                Text('这条记录还没有文字').fontSize(Type.body).fontWeight(FontWeight.Medium)
                  .fontColor(Palette.text1()).width('100%')
                Text(this.hasAudio ? '录音已保留，可播放或重新转写。' : '没有可用录音，试试重新录制一段语音。')
                  .fontSize(Type.label).lineHeight(Leading.label).fontColor(Palette.text2()).width('100%')
              }.width('100%').alignItems(HorizontalAlign.Start)
            }
          }
          if (this.hasComparison()) {
            this.comparisonSection()
          } else if (this.originalText.length > 0) {
            Text('最终文本与识别原文一致').fontSize(Type.caption).fontColor(Palette.text3())
              .width('100%').padding({ left: Space.xxs })
          }
          if (this.showRepolish) {
            Surface({ inset: Space.md }) {
              Column({ space: Space.xs }) {
                Text('换一种表达').fontSize(Type.body).fontWeight(FontWeight.Medium)
                  .fontColor(Palette.text1()).width('100%')
                Text(this.canPolish ? '选择风格生成新版本，不覆盖原记录。' : '配置文字模型后，可以重新润色。')
                  .fontSize(Type.caption).lineHeight(Leading.caption).fontColor(Palette.text2()).width('100%')
                TonalButton({ label: '重新润色', symbol: 'sparkles', usable: this.canPolish && !this.busy,
                  onTap: () => this.onPickStyle() })
              }.width('100%').alignItems(HorizontalAlign.Start)
            }
          }
          if (this.repolished.length > 0) {
            HistoryTextCard({ title: '新的润色结果', hint: this.styleLabel, text: this.repolished,
              onCopy: () => this.onCopyRepolished() })
          }
          Text(I18n.t('历史文本按所选同步范围端到端加密同步；录音文件仅保存在本机。', this.uiLanguage)).fontSize(Type.caption2).fontColor(Palette.text3())
            .width('100%').textAlign(TextAlign.Center).padding({ top: Space.xs })
        }.width('100%').alignItems(HorizontalAlign.Start)
          .padding({ top: Space.xxs, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      }.width('100%').layoutWeight(1).align(Alignment.Top)
        .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
    }.width('100%').layoutWeight(1)
  }

  @Builder
  summaryCard() {
    Surface({ inset: Space.md }) {
      Column({ space: Space.xs }) {
        Row({ space: Space.xs }) {
          Tag({ text: this.status, tone: this.failed ? 'danger' : 'neutral' })
          Blank()
          if (this.duration.length > 0) {
            Text(this.duration).fontSize(Type.caption).fontColor(Palette.text2()).fontFeature('"tnum" 1')
          }
        }.width('100%')
        Text(this.date).fontSize(Type.label).lineHeight(Leading.label).fontColor(Palette.text1()).width('100%')
        if (this.appName.length > 0) {
          Text('来自 ' + this.appName).fontSize(Type.caption).lineHeight(Leading.caption)
            .fontColor(Palette.text2()).width('100%').maxLines(2).textOverflow({ overflow: TextOverflow.Ellipsis })
        }
      }.width('100%').alignItems(HorizontalAlign.Start)
    }
  }

  @Builder
  audioCard() {
    Surface({ inset: Space.md }) {
      Column({ space: Space.xs }) {
        Row({ space: Space.sm }) {
          Button({ type: ButtonType.Circle }) {
            SymbolGlyph(symbolOf(this.playing ? 'stop' : 'play')).fontSize(20).fontColor([Palette.accent()])
          }.width(48).height(48).backgroundColor(Palette.accentSoft())
            .stateEffect(false).scale({ x: this.press.value(), y: this.press.value() })
            .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event)).enabled(!this.busy)
            .accessibilityText(this.playing ? '停止播放' : '播放录音').onClick(() => this.onPlay())
          Column({ space: Space.xxs }) {
            Text(this.playing ? '正在播放' : '原始录音').fontSize(Type.label).fontWeight(FontWeight.Medium)
              .fontColor(Palette.text1()).width('100%')
            Text(this.duration.length > 0 ? this.duration + ' · 本机录音' : '本机录音')
              .fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
          }.layoutWeight(1).alignItems(HorizontalAlign.Start)
        }.width('100%')
        TextButton({ label: '重新转写', symbol: 'refresh', usable: !this.busy,
          onTap: () => this.onRetranscribe() })
      }.width('100%').alignItems(HorizontalAlign.Start)
    }
  }

  @Builder
  comparisonSection() {
    Column({ space: Space.sm }) {
      Row({ space: Space.xs }) {
        Text('转写与纠错对比').fontSize(Type.label).fontWeight(FontWeight.Medium)
          .fontColor(Palette.text2()).layoutWeight(1)
        TextButton({ label: this.expandedId === this.recordId ? '收起' : '展开',
          symbol: this.expandedId === this.recordId ? '' : 'chevron_down',
          onTap: () => this.toggleComparison() })
      }.width('100%')
      if (this.expandedId === this.recordId) {
        Column({ space: Space.sm }) {
        if (this.originalText.length > 0) {
          HistoryTextCard({ title: '原始转写', hint: '语音识别得到的原文', text: this.originalText,
            onCopy: () => this.onCopyOriginal() })
        }
        if (this.correctedText.length > 0 && this.correctedText !== this.originalText &&
          this.correctedText !== this.resultText()) {
          HistoryTextCard({ title: '纠错后文本', hint: '应用纠正规则后的文本', text: this.correctedText,
            onCopy: () => this.onCopyCorrected() })
        }
        }.width('100%').transition(TransitionEffect.OPACITY.combine(TransitionEffect.translate({ y: -8 }))
          .animation({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.EaseInOut }))
      }
    }.width('100%')
  }
}
