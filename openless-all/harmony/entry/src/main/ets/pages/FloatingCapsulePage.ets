import { PcActions } from '../common/PcActions';
import { Leading, Palette, Radius, Space, Type } from '../common/Theme';
import { symbolOf } from '../components/Icons';
import { IconButton, notify } from '../components/Kit';

/** Shares transient voice state with Index; it never starts a second backend. */
@Entry
@Component
struct FloatingCapsulePage {
  @StorageLink('dictPhase') phase: string = 'idle';
  @StorageLink('dictLevel') level: number = 0;
  @StorageLink('dictError') error: string = '';
  @StorageLink('dictTranscript') transcript: string = '';
  @StorageLink('capsuleTranscriptEnabled') transcriptEnabled: boolean = true;
  @StorageLink('capsuleTranscriptFontSize') transcriptFontSize: number = 14;

  private status(): string {
    if (this.phase === 'starting') return '准备录音…';
    if (this.phase === 'recording') return '正在聆听';
    if (this.phase === 'processing') return '正在转写…';
    if (this.phase === 'cancelling') return '正在取消…';
    if (this.error.length > 0) return '听写失败 · 请在主窗口查看';
    if (this.transcript.length > 0) return '听写完成';
    return '听写悬浮窗';
  }

  build() {
    Column({ space: Space.xxs }) {
      Row({ space: Space.xs }) {
        Button({ type: ButtonType.Circle }) {
          SymbolGlyph(symbolOf(this.phase === 'recording' ? 'stop' : 'mic'))
            .fontSize(Type.section)
            .fontColor([this.phase === 'recording' ? Palette.danger() : Palette.accent()])
        }
        .width(44)
        .height(44)
        .backgroundColor(this.phase === 'recording' ? Palette.dangerSoft() : Palette.accentSoft())
        .enabled(this.phase === 'idle' || this.phase === 'recording')
        .accessibilityText(this.phase === 'recording' ? '结束听写' : '开始听写')
        .onClick(() => {
          PcActions.toggleDictation().catch((error: Error) => notify(error.message));
        })
        Column({ space: Space.xxs }) {
          Text(this.status()).fontSize(Type.label).lineHeight(Leading.label)
            .fontColor(Palette.text1()).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
          if (this.phase === 'recording') {
            Progress({ value: Math.max(0, Math.min(1, this.level)) * 100, total: 100, type: ProgressType.Linear })
              .width('100%').color(Palette.danger()).backgroundColor(Palette.dangerSoft())
          }
        }
        .layoutWeight(1)
        .alignItems(HorizontalAlign.Start)
        IconButton({ symbol: 'close', onTap: () => {
          PcActions.setCapsuleVisible(false).catch(() => notify('无法隐藏听写悬浮窗'));
        } })
      }
      .width('100%')
      if (this.transcriptEnabled && this.transcript.length > 0) {
        Text(this.transcript).fontSize(this.transcriptFontSize)
          .fontColor(Palette.text2()).maxLines(2).textOverflow({ overflow: TextOverflow.Ellipsis })
          .width('100%')
      }
    }
    .id('floating-dictation-capsule')
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .padding(Space.sm)
    .backgroundColor(Palette.bgElevated())
    .borderRadius(Radius.card)
    .border({ width: 0.5, color: Palette.line() })
  }
}
