import { inputSession as session } from '../../inputmethod/InputSession'
import { ClipboardEntry } from '../../inputmethod/ClipboardHistory'
import type { LiveSnippet } from '../../imeactor/ImeLiveController'

import { ImeTheme } from '../../inputmethod/ImeTheme'
@Component
export struct ImeClipboard {
  @State phrases: boolean = false
  @LocalStorageProp('clipboardItems') entries: ClipboardEntry[] = []
  @LocalStorageProp('clipboardStatus') status: string = ''
  @LocalStorageProp('clipboardPreviewText') preview: string = ''
  @LocalStorageProp('clipboardPreviewLease') lease: number = 0
  @LocalStorageProp('actorPro') config: string = '{}'
  aboutToAppear(): void { session.setClipboardPanelVisible(true) }
  aboutToDisappear(): void { session.setClipboardPanelVisible(false); session.cancelClipboardPreview(this.lease) }
  private snippets(): LiveSnippet[] {
    if (!this.config) return []
    return session.actorProConfig().snippets || []
  }
  @Builder actions(item: ClipboardEntry) {
    Row({ space: 12 }) {
      Text(item.pinned ? '取消置顶' : '置顶').onClick(() => session.pinClipboardItem(item.id))
      Text('复制').onClick(() => session.copyClipboardItem(item.id))
      Text('删除').fontColor('#D70015').onClick(() => session.deleteClipboardItem(item.id))
    }.padding(10)
  }
  build() {
    Column({ space: 6 }) {
      Row() {
        Stack({ alignContent: Alignment.Start }) {
          Row().width(84).height(30).backgroundColor('#1CC58E').borderRadius(16)
            .translate({ x: this.phrases ? 84 : 0 }).animation({ duration: 160 })
          Row() {
            ForEach(['剪贴板', '常用语'], (title: string, i: number) => {
              Text(title).width(84).height(32).textAlign(TextAlign.Center).fontSize(14)
                .fontColor(this.phrases === (i === 1) ? Color.White : ImeTheme.label)
                .onClick(() => { this.phrases = i === 1 })
            })
          }
        }.backgroundColor(ImeTheme.key).borderRadius(16)
        .gesture(PanGesture({ direction: PanDirection.Horizontal }).onActionEnd((e: GestureEvent) => {
          this.phrases = e.offsetX > 0
        }))
        Text(this.phrases ? '管理' : '读取').margin({ left: 14 }).onClick(() => {
          if (this.phrases) session.settings()
          else session.pasteClipboard(true)
        })
      }
      if (this.preview) {
        Text(this.preview).maxLines(3)
        Row({ space: 24 }) {
          Button('取消').backgroundColor(ImeTheme.functionKey).fontColor(ImeTheme.label).onClick(() => session.cancelClipboardPreview(this.lease))
          Button('粘贴').backgroundColor('#1CC58E').onClick(() => session.confirmClipboardPreview(this.lease))
        }
      } else {
        List({ space: 5 }) {
          if (this.phrases) {
            ForEach(this.snippets(), (s: LiveSnippet) => {
              ListItem() {
                Text(s.template).width('100%').padding(10).onClick(() => session.actorLiteral(s.template))
              }.backgroundColor(ImeTheme.key).borderRadius(8)
            })
            if (!this.snippets().length) { ListItem() { Text('暂无常用语') } }
          } else {
            ForEach(this.entries, (item: ClipboardEntry) => {
              ListItem() {
                Text((item.pinned ? '★ ' : '') + item.text).maxLines(2).padding(10).width('100%')
                  .onClick(() => session.pasteClipboardItem(item.id))
              }.backgroundColor(ImeTheme.key).borderRadius(8).swipeAction({ end: this.actions(item) })
            })
            if (!this.entries.length) { ListItem() { Text(this.status || '暂无剪贴板记录') } }
          }
        }.scrollBar(BarState.Off).layoutWeight(1).width('100%')
      }
    }.width('100%').height('100%')
  }
}
