import { Palette, Type, cardShadow } from '../../common/Theme';

/**
 * Independent blank typing test for the in-app keyboard.
 *
 * Contract (checked by scripts/test-settings-typing-test.mjs):
 * - LOCAL ONLY: the text lives in the single `@State draft`; this component
 *   imports no persistence, network, clipboard or permission APIs and has no
 *   submit/send/upload path. Do not add `Store`/`Api`/`preferences`/`pasteboard`
 *   or any save call here.
 * - EPHEMERAL: `clearDraft()` runs on `aboutToDisappear`, on the explicit
 *   清空试打 button, when the draft is cleared, and its `onSubmit` only
 *   dismisses focus — it never sends. Re-entering the page starts blank.
 * - FOCUS: the `…-focus` button and tapping the box both call
 *   `requestKeyboardFocus()`, which requests focus on
 *   `settings-typing-test-input` (the same getUIContext().getFocusController()
 *   mechanism the working settings search uses). The search box being
 *   unavailable does not block this entry: it is reachable from the keyboard
 *   settings page itself, with no dependency on the root search.
 */
@Component
export struct SettingsTypingTest {
  @State private draft: string = '';
  @State private focused: boolean = false;

  aboutToDisappear(): void {
    this.clearDraft();
  }

  private requestKeyboardFocus(): void {
    this.getUIContext().getFocusController().requestFocus('settings-typing-test-input');
  }

  private clearDraft(): void {
    this.draft = '';
    this.focused = false;
  }

  build() {
    Column({ space: 8 }) {
      Row({ space: 8 }) {
        Text('空白试打').fontSize(Type.body).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
        Blank().layoutWeight(1)
        Button('聚焦试打', { type: ButtonType.Capsule }).height(34).padding({ left: 14, right: 14 })
          .id('settings-typing-test-focus')
          .backgroundColor(Palette.bgElevated()).fontColor(Palette.text1()).fontSize(Type.label)
          .border({ width: 0.5, color: Palette.lineStrong() })
          .accessibilityText('聚焦空白试打框')
          .onClick(() => this.requestKeyboardFocus())
      }.width('100%').alignItems(VerticalAlign.Center)

      TextArea({ text: this.draft, placeholder: '点这里试打（本地空白框，不保存、不发送）' })
        .id('settings-typing-test-input')
        .focusable(true)
        .width('100%').height(96).padding(10).fontSize(16)
        .borderRadius(12)
        .caretStyle({ width: 1.5, color: Palette.accent() })
        .fontColor(Palette.text1()).placeholderColor(Palette.text2())
        .backgroundColor(Palette.bgElevated())
        .border({ width: this.focused ? 1 : 0.75, color: this.focused ? Palette.accent() : Palette.line() })
        .shadow(cardShadow())
        .accessibilityText('空白试打框')
        .onFocus(() => { this.focused = true; })
        .onBlur(() => { this.focused = false; })
        .onChange((value: string) => { this.draft = value; })
        .onSubmit(() => { this.getUIContext().getFocusController().clearFocus(); })

      Row({ space: 8 }) {
        Text('退出清空 · 不保存 · 不发送 · 不联网').fontSize(Type.caption).fontColor(Palette.text2())
        Blank().layoutWeight(1)
        Button('清空试打', { type: ButtonType.Capsule }).height(34).padding({ left: 14, right: 14 })
          .id('settings-typing-test-clear')
          .backgroundColor(Palette.bgElevated()).fontColor(Palette.text1()).fontSize(Type.label)
          .border({ width: 0.5, color: Palette.lineStrong() })
          .accessibilityText('清空空白试打')
          .enabled(this.draft.length > 0)
          .onClick(() => {
            this.clearDraft();
            this.requestKeyboardFocus();
          })
      }.width('100%').alignItems(VerticalAlign.Center)
    }.width('100%').padding({ left: 16, right: 16, top: 12, bottom: 12 })
  }
}
