import { inputSession as session } from '../../inputmethod/InputSession'

@Component
export struct ImeKey {
  @Prop label: string = ''
  @Prop hint: string = ''
  @Prop labelSize: number = 18
  @Prop weight: number = 1
  @Prop color: string = '#FFFFFF'
  @Prop hold: string = ''
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @State pressed: boolean = false
  tap: () => void = () => {}
  private timer: number = -1
  private consumed: boolean = false
  private start: number = 0

  private finish(cancel: boolean): void {
    clearTimeout(this.timer)
    if (!this.pressed) return
    this.pressed = false
    if (this.consumed && this.hold === 'voice') {
      if (cancel) session.cancelVoiceHold()
      else session.releaseVoiceHold()
    } else if (!cancel && !this.consumed) this.tap()
  }

  aboutToDisappear(): void { this.finish(true) }

  private touch(e: TouchEvent): void {
    if (e.type === TouchType.Down) {
      if (this.pressed || !e.touches.length) return
      this.start = e.touches[0].windowY
      this.pressed = true
      this.consumed = false
      if (this.hold) {
        this.timer = setTimeout(() => {
          this.consumed = true
          if (this.hold === 'voice') session.startVoice(true)
          else session.actorLiteral(this.hold)
        }, this.hold === 'voice' ? 250 : 400)
      }
    } else if (e.type === TouchType.Move && this.pressed && this.hint && this.swipe && !this.consumed &&
      e.touches.length && this.start - e.touches[0].windowY > 16) {
      this.consumed = true
      clearTimeout(this.timer)
      session.insertSymbol(this.hint)
    } else if (e.type === TouchType.Up || e.type === TouchType.Cancel) this.finish(e.type === TouchType.Cancel)
  }

  build() {
    Column() {
      if (this.hint) {
        Text(this.hint).fontSize('11vp').maxLines(1).minFontSize('8vp').maxFontSize('11vp').fontColor('#454D58').height('35%')
      }
      Text(this.label).fontSize(`${this.labelSize}vp`).fontColor('#171C24').maxLines(1)
        .minFontSize('10vp').maxFontSize(`${this.labelSize}vp`).layoutWeight(1)
    }.height('100%').layoutWeight(this.weight).borderRadius(6).clip(true)
    .backgroundColor(this.pressed ? '#B3C5D8' : this.color).onTouch((e: TouchEvent) => this.touch(e))
  }
}

@Component
export struct ImeBottomRow {
  @Link panel: string
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('enterLabel') enter: string = '换行'
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @Prop h: number = 44
  build() {
    Row({ space: 4 }) {
      ImeKey({ label: '符', color: '#CFD5DE', tap: () => { this.panel = '符号' } })
      ImeKey({ label: '123', labelSize: 15, color: '#CFD5DE', tap: () => { this.panel = '数字' } })
      ImeKey({ label: this.zh ? '，' : ',', tap: () => session.insertSymbol(this.zh ? '，' : ',') })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: 14, weight: 2.8, hold: 'voice', tap: () => session.space() })
      ImeKey({ label: this.zh ? '。' : '.', tap: () => session.insertSymbol(this.zh ? '。' : '.') })
      ImeKey({ label: this.zh ? '中' : 'EN', weight: 1.1, color: '#CFD5DE', tap: () => session.toggleLanguage() })
      ImeKey({ label: this.enter, labelSize: 16, weight: 1.6, color: '#A7D6FF', tap: () => session.enter() })
    }.width('100%').height(this.h)
  }
}
