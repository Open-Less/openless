import { Palette } from '../../common/Theme';

// renderHelpScreen / renderReleaseNotesScreen / renderPrivacyScreen.
@Component
export struct SettingsInfo {
  @Prop route: string = '';

  @Builder
  help(icon: Resource, title: string, body: string) {
    Column({ space: 6 }) {
      Row({ space: 10 }) {
        Stack() {
          Image(icon).width(15).height(15).fillColor(Palette.accent())
        }.width(29).height(29).borderRadius(8).backgroundColor(Palette.accentSoft())
        Text(title).fontSize(15).fontWeight(600).fontColor(Palette.text1())
      }
      Text(body).fontSize(15).fontColor(Palette.text2())
    }.width('100%').alignItems(HorizontalAlign.Start).padding(16)
    .backgroundColor(Palette.card()).borderRadius(24).border({ width: 1, color: Palette.surfaceEdge() })
    .shadow({ radius: 10, offsetY: 2, color: '#0C0F172A' })
  }

  @Builder
  item(icon: Resource, label: string, first: boolean = false) {
    if (!first) {
      Divider().strokeWidth(0.5).color(Palette.line()).opacity(0.55).margin({ left: 16 })
    }
    Row({ space: 8 }) {
      Image(icon).width(this.route === 'settings-about' ? 15 : 16).aspectRatio(1).fillColor(Palette.text1())
      Text(label).fontSize(this.route === 'settings-about' ? 15 : 17).fontColor(Palette.text1()).layoutWeight(1)
    }.width('100%').constraintSize({ minHeight: 52 }).padding({ left: 16, right: 16, top: 12, bottom: 12 })
  }

  build() {
    Column({ space: this.route === 'settings-help' ? 20 : 8 }) {
      if (this.route === 'settings-help') {
        this.help($r('app.media.info_keyboard'), '开启键盘', '系统设置中启用键盘与完全访问。')
        this.help($r('app.media.info_sparkles'), '风格与翻译', '在风格页切换润色或目标语言。')
        this.help($r('app.media.info_book'), '历史与词典', '自动保留转写记录与常用词条。')
      } else {
        if (this.route === 'settings-about') {
          Text('OpenLess · 0.1.0').fontSize(13).fontWeight(FontWeight.Medium).letterSpacing(-0.13)
            .fontColor(Palette.text2()).margin({ left: 16 })
        }
        Column() {
          if (this.route === 'settings-about') {
            this.item($r('app.media.info_waveform'), '离线语音与全拼键盘', true)
            this.item($r('app.media.info_sparkles'), '风格润色与实时翻译')
            this.item($r('app.media.info_book'), '个人词典与加密同步')
          } else {
            this.item($r('app.media.info_micoutline'), '仅主动录音时采集', true)
            this.item($r('app.media.info_copy'), '不主动读取剪贴板')
            this.item($r('app.media.info_keyboard'), '不上传日常打字内容')
          }
        }.width('100%').backgroundColor(Palette.card()).borderRadius(24)
        .border({ width: 1, color: Palette.surfaceEdge() })
        .shadow({ radius: 10, offsetY: 2, color: '#0C0F172A' })
      }
    }.width('100%').alignItems(HorizontalAlign.Start).padding({ top: 12 })
  }
}
