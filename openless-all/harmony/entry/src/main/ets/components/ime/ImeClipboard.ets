import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { ClipboardEntry } from '../../inputmethod/ClipboardHistory'
import { ClipboardSuggestion } from '../../inputmethod/FrontendPolicy'
import type { LiveSnippet } from '../../imeactor/ImeLiveController'
import { ImePhraseCatalog } from '../../imeactor/ImePhraseCatalog'
import { BusinessError } from '@kit.BasicServicesKit'

import { ImeTheme } from '../../inputmethod/ImeTheme'
import { HEADER_HEIGHT } from '../../inputmethod/KeyboardMetrics'
// READ_PASTEBOARD 是 user_grant 受限权限：module.json5 声明与签名 Profile 的
// ACL 只让其可被申请，必须由 UIAbility 弹出系统授权框。IME 扩展没有 UIAbility
// 上下文，因此首次打开面板且未获长期授权时经 EntryAbility 申请一次；授权后
// watchClipboard 才会自动读取并展示全部历史。拒绝时仍保留 PasteButton 兜底。
let clipboardPermissionRequested: boolean = false
@Component
export struct ImeClipboard {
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
    session.setClipboardPanelVisible(true)
    if (imeStorage.get<boolean>('clipboardGranted') === true) { clipboardPermissionRequested = false; return }
    if (!this.autoRead || imeStorage.get<boolean>('fullAccess') !== true || clipboardPermissionRequested) return
    clipboardPermissionRequested = true
    session.authorizeClipboard()
  }
  aboutToDisappear(): void { this.frontendEpoch++; this.pendingRemovalSeq = 0; session.setClipboardPanelVisible(false); session.cancelClipboardPreview(this.lease) }
  private settlePendingRemoval(seq: number): void {
    if (this.pendingRemovalSeq === seq) { this.pendingRemovalSeq = 0 }
  }
  private consumePendingRemoval(seq: number, frontend: number, historyEpoch: number, editorEpoch: number): boolean {
    if (seq === 0 || this.pendingRemovalSeq !== seq) return false
    // Settle before checking: any duplicate/late callback is dead from here.
    this.pendingRemovalSeq = 0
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
    this.getUIContext().showAlertDialog({
      title: single ? '删除这条记录？' : '清空全部记录？',
      message: '删除后无法恢复。',
      autoCancel: true,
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
    })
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
  build() {
    Column({ space: 6 }) {
      // Android centres the 34 dp tab capsule between the header controls and
      // reserves the trailing edge for the phrase add button.
      Row() {
        Text('‹').fontSize('30vp').fontColor(ImeTheme.label).width(38).height(38)
          .textAlign(TextAlign.Center).accessibilityText('返回键盘').onClick(() => { this.panel = '' })
        Blank()
        // The capsule owns the key background; the accent pill slides underneath
        // the two labels, so the labels must be built after the pill.
        Stack({ alignContent: Alignment.Start }) {
          Row().width(84).height(30).backgroundColor(ImeTheme.accent).borderRadius(14)
            .translate({ x: this.phrases ? 84 : 0 }).animation({ duration: 160 })
          Row() {
            ForEach(['剪贴板', '常用语'], (title: string, i: number) => {
              Text(title).width(84).height(30).textAlign(TextAlign.Center).fontSize(14)
                .fontColor(this.phrases === (i === 1) ? Color.White : ImeTheme.label)
                .onClick(() => { this.phrases = i === 1 })
            })
          }
        }.backgroundColor(ImeTheme.key).borderRadius(17).padding(2)
        .gesture(PanGesture({ direction: PanDirection.Horizontal }).onActionEnd((e: GestureEvent) => {
          this.phrases = e.offsetX > 0
        }))
        Blank()
        Text(this.phrases ? '＋' : (this.entries.length ? '清空' : '')).fontSize(14).fontColor(ImeTheme.error).visibility(this.phrases ? Visibility.Hidden : Visibility.Visible)
          .accessibilityText(this.entries.length ? '清空剪贴板记录' : '')
          .onClick(() => this.confirmClipboardRemoval())
        Text(this.phrases ? '＋' : '').fontSize(20).fontColor(ImeTheme.label).width(38).height(38)
          .textAlign(TextAlign.Center)
          .accessibilityText(this.phrases ? '新增常用语' : '')
          .onClick(() => { if (this.phrases) session.settings() })
      }.width('100%').height(HEADER_HEIGHT).alignItems(VerticalAlign.Center)
      if (!this.phrases && !this.preview && (!this.granted || !this.autoRead)) {
        // Keep the system permission control unmodified and away from the tab hit area.
        PasteButton({ icon: PasteIconStyle.LINES, text: PasteDescription.PASTE, buttonType: ButtonType.Capsule })
          .onClick((e: ClickEvent, result: PasteButtonOnClickResult, error?: BusinessError<void>) => {
            const detail = error && error.message ? error.message : ''
            session.grantClipboardFromPasteButton(result === PasteButtonOnClickResult.SUCCESS, detail)
          })
      }
      if (this.preview) {
        Text(this.preview).maxLines(3)
        Row({ space: 24 }) {
          Button('取消').backgroundColor(ImeTheme.functionKey).fontColor(ImeTheme.label).onClick(() => session.cancelClipboardPreview(this.lease))
          Button('粘贴').backgroundColor(ImeTheme.accent).onClick(() => session.confirmClipboardPreview(this.lease))
        }
      } else {
        List({ space: 5 }) {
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
                Text((item.pinned ? '↑  ' : '') + item.text).maxLines(2).fontSize(16)
                  .padding({ left: 12, right: 12, top: 6, bottom: 6 }).width('100%')
                  .constraintSize({ minHeight: 48 })
                  .onClick(() => session.pasteClipboardItem(item.id))
              }.backgroundColor(ImeTheme.key).borderRadius(9).swipeAction({ end: this.actions(item) })
            }, (item: ClipboardEntry) => item.id + ':' + (item.pinned ? '1' : '0'))
            if (!this.entries.length) {
              ListItem() {
                Text(this.status ? this.status : (this.granted && this.autoRead ? '暂无剪贴板记录' : '暂无剪贴板记录，复制文字后点上方「粘贴」读取'))
              }
            }
          }
        }.scrollBar(BarState.Off).layoutWeight(1).width('100%')
      }
    }.width('100%').height('100%')
  }
}
