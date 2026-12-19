import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { ClipboardEntry } from '../../inputmethod/ClipboardHistory'
import type { LiveSnippet } from '../../imeactor/ImeLiveController'
import { BusinessError } from '@kit.BasicServicesKit'

import { ImeTheme } from '../../inputmethod/ImeTheme'
// READ_PASTEBOARD 是 user_grant 受限权限：module.json5 声明与签名 Profile 的
// ACL 只让其可被申请，必须由 UIAbility 弹出系统授权框。IME 扩展没有 UIAbility
// 上下文，因此首次打开面板且未获长期授权时经 EntryAbility 申请一次；授权后
// watchClipboard 才会自动读取并展示全部历史。拒绝时仍保留 PasteButton 兜底。
let clipboardPermissionRequested: boolean = false
@Component
export struct ImeClipboard {
  @State phrases: boolean = false
  @LocalStorageProp('clipboardGranted') granted: boolean = false
  @LocalStorageProp('clipboardAutoRead') autoRead: boolean = true
  @LocalStorageProp('clipboardItems') entries: ClipboardEntry[] = []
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
  aboutToDisappear(): void { session.setClipboardPanelVisible(false); session.cancelClipboardPreview(this.lease) }
  private snippets(): LiveSnippet[] {
    if (!this.config) return []
    return session.actorProConfig().snippets || []
  }
  /** 修剪「同步中」文案：状态栏已报告无文字或读取失败时，不再自称同步中。 */
  private autoSyncLabel(): string {
    if (this.status.includes('没有文字')) return '剪贴板暂无文字，复制后自动同步'
    if (this.status.includes('无法读取') || this.status.includes('未取得') ||
      this.status.includes('不允许读取') || this.status.includes('不可用')) return '剪贴板自动同步暂不可用，详见下方提示'
    return '剪贴板自动同步中'
  }
  @Builder actions(item: ClipboardEntry) {
    Row({ space: 12 }) {
      Text(item.pinned ? '取消置顶' : '置顶').onClick(() => session.pinClipboardItem(item.id))
      Text('复制').onClick(() => session.copyClipboardItem(item.id))
      Text('删除').fontColor(ImeTheme.error).onClick(() => session.deleteClipboardItem(item.id))
    }.padding(10)
  }
  build() {
    Column({ space: 6 }) {
      // Android centres the 34 dp tab capsule between the header controls and
      // reserves the trailing edge for the phrase add button.
      Row() {
        // 已获批长期 READ_PASTEBOARD 且自动读取开启时靠 watchClipboard 静默监听；
        // 否则保留系统安全控件：点按即拿本次前台会话临时读权限
        // （PasteButtonOnClickResult SUCCESS=0），回调里立刻 getData。
        // 安全控件样式受系统校验，禁止覆盖 height/font/padding 等样式。
        if (this.granted && this.autoRead) {
          Text(this.autoSyncLabel()).fontSize(13).fontColor(ImeTheme.label)
            .accessibilityText(this.autoSyncLabel())
        } else {
          PasteButton({ icon: PasteIconStyle.LINES, text: PasteDescription.PASTE, buttonType: ButtonType.Capsule })
            .onClick((e: ClickEvent, result: PasteButtonOnClickResult, error?: BusinessError<void>) => {
              // error.code 2 = 安全控件样式/可见性校验失败等；把原因透出到状态栏。
              const detail = error && error.message ? error.message : '';
              session.grantClipboardFromPasteButton(result === PasteButtonOnClickResult.SUCCESS, detail)
            })
        }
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
        Text(this.phrases ? '＋' : '').fontSize(20).fontColor(ImeTheme.label).width(36).height(34)
          .textAlign(TextAlign.Center)
          .accessibilityText(this.phrases ? '新增常用语' : '')
          .onClick(() => { if (this.phrases) session.settings() })
      }.width('100%').height(42).alignItems(VerticalAlign.Center)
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
                Text(s.template).width('100%').fontSize(16).padding({ left: 12, right: 12, top: 6, bottom: 6 })
                  .constraintSize({ minHeight: 48 }).onClick(() => session.actorLiteral(s.template))
              }.backgroundColor(ImeTheme.key).borderRadius(9)
            }, (s: LiveSnippet) => s.trigger + ':' + s.template)
            if (!this.snippets().length) { ListItem() { Text('暂无常用语') } }
          } else {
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
                Text(this.status ? this.status : (this.granted && this.autoRead
                  ? '暂无剪贴板记录，复制文字后自动读取'
                  : '暂无剪贴板记录，复制文字后点上方「粘贴」读取'))
              }
            }
          }
        }.scrollBar(BarState.Off).layoutWeight(1).width('100%')
      }
    }.width('100%').height('100%')
  }
}
