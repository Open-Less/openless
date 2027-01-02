import { inputSession as session } from '../../inputmethod/InputSession'
import { ClipboardEntry } from '../../inputmethod/ClipboardHistory'
import { ClipboardSuggestion } from '../../inputmethod/FrontendPolicy'
import type { LiveSnippet } from '../../imeactor/ImeLiveController'
import { ImePhraseCatalog } from '../../imeactor/ImePhraseCatalog'
import { BusinessError } from '@kit.BasicServicesKit'

import { ImeTheme } from '../../inputmethod/ImeTheme'
import { HEADER_HEIGHT } from '../../inputmethod/KeyboardMetrics'
import { IME_TOOLBAR_SLOTS } from '../../inputmethod/ImeTools'
interface RemovalAction { value: string; action: () => void }
// Path.commands is px while the authored grids and Path boxes below are vp,
// so commands are scaled by vp2px(1) (same trick as ImeHeaderBar).
function scaleClipboardPathCommands(commands: string, scale: number): string {
  const tokens = commands.match(/[A-Za-z]|-?\d*\.?\d+/g)
  if (!tokens) return commands
  const out: string[] = []
  for (const token of tokens) {
    if (/^[A-Za-z]$/.test(token)) out.push(token)
    else {
      const rounded: number = Math.round(Number(token) * scale * 100) / 100
      out.push(String(rounded === 0 ? 0 : rounded))
    }
  }
  return out.join(' ')
}
interface RemovalPrompt {
  title: string
  message: string
  cancel: () => void
  primaryButton: RemovalAction
  secondaryButton: RemovalAction
}
@Component
export struct ImeClipboard {
  @State private removalPrompt: RemovalPrompt | undefined = undefined
  @Link panel: string
  @State phrases: boolean = false
  @LocalStorageProp('clipboardGranted') granted: boolean = false
  @LocalStorageProp('clipboardAutoRead') autoRead: boolean = true
  @LocalStorageProp('clipboardItems') entries: ClipboardEntry[] = []
  @LocalStorageProp('clipboardSuggestions') suggestions: ClipboardSuggestion[] = []
  @LocalStorageProp('fullAccess') access: boolean = false
  @LocalStorageProp('editorVerified') verified: boolean = false
  @LocalStorageProp('password') password: boolean = true
  @LocalStorageProp('privacyRestricted') restricted: boolean = true
  @LocalStorageProp('clipboardHistoryReady') clipboardHistoryReady: boolean = false
  private frontendEpoch: number = 0
  private removalSeq: number = 0
  // Active removal-confirmation token (0 = none). A dialog callback may act
  // only while its request id is still the pending one; cancel/dismiss,
  // a superseding request, leaving the page, or an editor/history change
  // all make it stale.
  private pendingRemovalSeq: number = 0
  @LocalStorageProp('clipboardStatus') status: string = ''
  @LocalStorageProp('clipboardPreviewText') preview: string = ''
  @LocalStorageProp('clipboardPreviewLease') lease: number = 0
  @LocalStorageProp('actorPro') config: string = '{}'
  aboutToAppear(): void {
    // A permission request starts EntryAbility and takes focus from the editor.
    // Only an explicit tap may leave the keyboard to request long-term access.
    session.setClipboardPanelVisible(true)
  }
  aboutToDisappear(): void { this.frontendEpoch++; this.pendingRemovalSeq = 0; this.removalPrompt = undefined; session.setClipboardPanelVisible(false); session.cancelClipboardPreview(this.lease) }
  private settlePendingRemoval(seq: number): void {
    if (this.pendingRemovalSeq === seq) { this.pendingRemovalSeq = 0; this.removalPrompt = undefined }
  }
  private consumePendingRemoval(seq: number, frontend: number, historyEpoch: number, editorEpoch: number): boolean {
    if (seq === 0 || this.pendingRemovalSeq !== seq) return false
    // Settle before checking: any duplicate/late callback is dead from here.
    this.pendingRemovalSeq = 0
    this.removalPrompt = undefined
    // Pinned at ask time: page lifetime, clipboard-history generation,
    // editor/session binding (session.bindingVersion() = generation, bumped
    // by both attach and detach), history readiness and current panel.
    // Strictly the clipboard panel only: unbound (undefined) and every
    // other panel (incl. '' back and '常用语') reject, as does switching
    // to the phrases sub-tab while the dialog shows.
    return this.frontendEpoch === frontend && session.clipboardHistoryEpoch() === historyEpoch &&
      session.bindingVersion() === editorEpoch && this.clipboardHistoryReady &&
      this.panel === '剪贴板' && !this.phrases
  }
  private confirmClipboardRemoval(id?: string): void {
    if (!this.clipboardHistoryReady) return
    if (this.panel !== '剪贴板' || this.phrases) return
    const single = id !== undefined
    // Snapshot the target IDs now: single delete pins only that id; clear
    // pins only ids present now, so rows added while the dialog shows are
    // never removed by this request.
    const ids: string[] = single ? [id as string] : this.entries.map((item: ClipboardEntry) => item.id)
    if (!ids.length || (single && !ids[0])) return
    const frontend = this.frontendEpoch
    const historyEpoch = session.clipboardHistoryEpoch()
    const editorEpoch = session.bindingVersion()
    const seq = (this.removalSeq || 0) + 1
    this.removalSeq = seq
    this.pendingRemovalSeq = seq
    // Generic copy only: the dialog never shows any clipboard text.
    // Cancel/dismiss settle the pending token, so a confirm callback
    // arriving afterwards on the same dialog is rejected.
    this.removalPrompt = {
      title: single ? '删除这条记录？' : '清空全部记录？',
      message: '删除后无法恢复。',
      cancel: () => this.settlePendingRemoval(seq),
      primaryButton: { value: '取消', action: () => this.settlePendingRemoval(seq) },
      secondaryButton: {
        value: single ? '删除' : '清空',
        action: () => {
          if (!this.consumePendingRemoval(seq, frontend, historyEpoch, editorEpoch)) return
          if (single) session.deleteClipboardItem(ids[0])
          else session.clearClipboardHistory(ids.slice())
        }
      }
    }
  }
  private snippets(): LiveSnippet[] {
    if (!this.config) return []
    return ImePhraseCatalog.filter(session.actorProConfig().snippets || [], '')
  }
  @Builder actions(item: ClipboardEntry) {
    Row({ space: 12 }) {
      Text(item.pinned ? '取消置顶' : '置顶').onClick(() => session.pinClipboardItem(item.id))
      Text('复制').onClick(() => session.copyClipboardItem(item.id))
      Text('删除').fontColor(ImeTheme.error).onClick(() => this.confirmClipboardRemoval(item.id))
    }.padding(10)
  }
  @Builder removalOverlay(prompt: RemovalPrompt) {
    Stack({ alignContent: Alignment.Center }) {
      Row().width('100%').height('100%').backgroundColor('#66000000')
        .accessibilityLevel('no').onClick(prompt.cancel)
      Column({ space: 8 }) {
        Text(prompt.title).fontSize(16).fontWeight(FontWeight.Medium).fontColor(ImeTheme.label)
        Text(prompt.message).fontSize(13).fontColor(ImeTheme.secondary)
        Row({ space: 12 }) {
          Button(prompt.primaryButton.value).layoutWeight(1).height(40).backgroundColor(ImeTheme.functionKey)
            .fontColor(ImeTheme.label).onClick(prompt.primaryButton.action)
          Button(prompt.secondaryButton.value).layoutWeight(1).height(40).backgroundColor(ImeTheme.error)
            .fontColor(Color.White).onClick(prompt.secondaryButton.action)
        }.width('100%')
      }.width('92%').constraintSize({ maxWidth: 320 }).padding(12).borderRadius(16)
        .backgroundColor(ImeTheme.key).onClick(() => {})
    }.width('100%').height('100%')
  }
  build() {
    Stack({ alignContent: Alignment.Center }) {
      this.clipboardBody()
      if (this.removalPrompt) { this.removalOverlay(this.removalPrompt) }
    }.width('100%').height('100%').clip(true)
  }
  @Builder clipboardBody() {
    Column({ space: 6 }) {
      // Android centres the 34 dp tab capsule between the header controls and
      // reserves the trailing edge for the phrase add button.
      Row() {
        // Match the brand and collapse slot centres in ImeHeaderBar.
        Stack({ alignContent: Alignment.Center }) {
          Stack({ alignContent: Alignment.Center }) {
            Path().width(30).height(30).translate({ y: 3 })
              .commands(scaleClipboardPathCommands('M19.7 5.8 L10.5 15 L19.7 24.2', this.getUIContext().vp2px(1)))
              .stroke(ImeTheme.label).strokeWidth(3).strokeLineCap(LineCapStyle.Round)
              .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
          }.width(38).height(38).accessibilityText('返回键盘').onClick(() => { this.panel = '' })
        }.layoutWeight(1).height(38)
        Stack({ alignContent: Alignment.Center }) {
          Stack({ alignContent: Alignment.Start }) {
            Row().width(84).height(30).backgroundColor(ImeTheme.key).borderRadius(14)
              .translate({ x: this.phrases ? 84 : 0 }).animation({ duration: 160 })
            Row() {
              ForEach(['剪贴板', '常用语'], (title: string, i: number) => {
                Text(title).width(84).height(30).textAlign(TextAlign.Center).fontSize(14)
                  .fontColor(this.phrases === (i === 1) ? ImeTheme.label : ImeTheme.secondary)
                  .onClick(() => { this.phrases = i === 1 })
              })
            }
          }.backgroundColor(ImeTheme.functionKey).borderRadius(17).padding(2)
          .gesture(PanGesture({ direction: PanDirection.Horizontal }).onActionEnd((e: GestureEvent) => {
            if (Math.abs(e.offsetX) >= 12) this.phrases = e.offsetX < 0
          }))
        }.layoutWeight(IME_TOOLBAR_SLOTS).height(38)
        Stack({ alignContent: Alignment.Center }) {
          if (this.phrases) {
            // Same 38vp slot as the back button; a stroked '+' drawn as a
            // centred Path (24-unit grid in a 24vp box) instead of the font
            // glyph, so ink is centred in the box like the header chevrons.
            // The plus is a two-stroke path on the shared 24-unit grid.
            Stack({ alignContent: Alignment.Center }) {
              Path().width(24).height(24)
                .commands(scaleClipboardPathCommands('M12 5 V19 M5 12 H19', this.getUIContext().vp2px(1)))
                .stroke(ImeTheme.label).strokeWidth(2.4).strokeLineCap(LineCapStyle.Round)
                .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
            }.width(38).height(38).accessibilityText('新增常用语').onClick(() => session.settings())
          } else {
            Text('清空').fontSize(14).fontColor(ImeTheme.error).width(38).height(38)
              .textAlign(TextAlign.Center).visibility(this.entries.length ? Visibility.Visible : Visibility.Hidden)
              .accessibilityText('清空剪贴板记录')
              .onClick(() => this.confirmClipboardRemoval())
          }
        }.layoutWeight(1).height(38)
      }.width('100%').height(HEADER_HEIGHT).alignItems(VerticalAlign.Center)
        .padding({ left: 1, right: 1 })
      if (!this.phrases && !this.preview && (!this.granted || !this.autoRead)) {
        Row({ space: 16 }) {
          if (this.autoRead && !this.granted && this.access && this.verified && !this.password && !this.restricted) {
            Button('前往授权自动读取').fontSize(13).height(36)
              .onClick(() => session.authorizeClipboard())
          }
        // Keep the system permission control unmodified and away from the tab hit area.
        PasteButton({ icon: PasteIconStyle.LINES, text: PasteDescription.PASTE, buttonType: ButtonType.Capsule })
          .onClick((e: ClickEvent, result: PasteButtonOnClickResult, error?: BusinessError<void>) => {
            const detail = error && error.message ? error.message : ''
            session.grantClipboardFromPasteButton(result === PasteButtonOnClickResult.SUCCESS, detail)
          })
        }
      }
      if (this.preview) {
        Text(this.preview).maxLines(3).fontColor(ImeTheme.label).width('96%').padding(12).backgroundColor(ImeTheme.key).borderRadius(12)
        Row({ space: 24 }) {
          Button('取消').backgroundColor(ImeTheme.functionKey).fontColor(ImeTheme.label).onClick(() => session.cancelClipboardPreview(this.lease))
          Button('粘贴').backgroundColor(ImeTheme.accent).onClick(() => session.confirmClipboardPreview(this.lease))
        }
      } else {
        List({ space: 7 }) {
          if (this.phrases) {
            ForEach(this.snippets(), (s: LiveSnippet) => {
              ListItem() {
                Column({ space: 3 }) {
                  Text((s.pinned ? '↑  ' : '') + (s.category ? s.category + ' · ' : '') + s.trigger)
                    .fontSize(12).fontColor(ImeTheme.secondary).maxLines(1).width('100%')
                  Text(s.template).width('100%').fontSize(16).fontColor(ImeTheme.label)
                }.width('100%').padding({ left: 12, right: 12, top: 6, bottom: 6 })
                  .constraintSize({ minHeight: 48 }).onClick(() => session.actorLiteral(ImePhraseCatalog.expand(s.template)))
              }.backgroundColor(ImeTheme.key).borderRadius(9)
            }, (s: LiveSnippet) => JSON.stringify([s.trigger, s.template, s.category, s.pinned]))
            if (!this.snippets().length) { ListItem() { Text('暂无常用语') } }
          } else {
            if (this.access && this.verified && !this.password && !this.restricted) {
              ForEach(this.suggestions.filter((row: ClipboardSuggestion) => row.kind === 'parcel' || row.kind === 'url'),
                (row: ClipboardSuggestion) => {
                  ListItem() {
                    Text('粘贴' + row.label).fontSize(14).fontColor(ImeTheme.accent)
                      .width('100%').height(44).padding({ left: 12, right: 12 })
                      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
                      .onClick(() => session.useClipboardSuggestion(row.id))
                  }.backgroundColor(ImeTheme.key).borderRadius(9)
                }, (row: ClipboardSuggestion) => row.id)
            }
            ForEach(this.entries, (item: ClipboardEntry) => {
              ListItem() {
                Text((item.pinned ? '↑  ' : '') + item.text).maxLines(3).fontSize(16).fontColor(ImeTheme.label).textOverflow({ overflow: TextOverflow.Ellipsis })
                  .padding({ left: 12, right: 12, top: 10, bottom: 10 }).width('100%')
                  .constraintSize({ minHeight: 48 })
                  .onClick(() => session.pasteClipboardItem(item.id))
              }.backgroundColor(ImeTheme.key).borderRadius(16)
                .swipeAction({ end: this.actions(item), edgeEffect: SwipeEdgeEffect.Spring })
            }, (item: ClipboardEntry) => item.id + ':' + (item.pinned ? '1' : '0'))
            if (!this.entries.length) {
              ListItem() {
                Text(this.status ? this.status : (this.granted && this.autoRead ? '暂无剪贴板记录' : '暂无剪贴板记录，复制文字后点上方「粘贴」读取'))
                  .fontSize(14).fontColor(ImeTheme.secondary).width('100%').textAlign(TextAlign.Center).padding(16)
              }
            }
          }
        }.scrollBar(BarState.Off).layoutWeight(1).width('88.9%')
          .constraintSize({ maxWidth: 620 })
          .edgeEffect(EdgeEffect.Spring, { alwaysEnabled: true })
          .friction(0.65)
      }
    }.width('100%').height('100%')
      .enabled(!this.removalPrompt).accessibilityLevel(this.removalPrompt ? 'no-hide-descendants' : 'auto')
  }
}
