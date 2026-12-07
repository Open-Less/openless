import { accentShadow, Palette, Type } from '../../common/Theme';
import { activateOnKey, Group, PressFeedback } from '../Kit';
import { symbolOf } from '../Icons';

/** renderNav2SearchableBody: two genuinely different L1 account states. */
@Component
export struct SettingsAccountEntry {
  @State private press: PressFeedback = new PressFeedback();
  @Prop loggedIn: boolean = false;
  @Prop name: string = '';
  @Prop syncLabel: string = '未开启';
  onTap: () => void = () => {};

  build() {
    if (this.loggedIn) {
      Row({ space: 14 }) {
        Image('https://github.com/' + this.name + '.png?size=116')
          .alt($r('app.media.account_user')).width(58).height(58).borderRadius(29).objectFit(ImageFit.Cover)
        Column({ space: 3 }) {
          Text(this.name).fontSize(20).fontWeight(650).fontColor(Palette.text1())
          Text('GitHub 已登录 · ' + this.syncLabel).fontSize(13.5).fontColor(Palette.text2())
        }.alignItems(HorizontalAlign.Start).layoutWeight(1)
        SymbolGlyph(symbolOf('chevron')).fontSize(12).fontColor([Palette.text3()])
      }.width('100%').constraintSize({ minHeight: 88 })
        .padding({ left: 16, right: 16, top: 14, bottom: 14 })
        .backgroundColor(Palette.card()).borderRadius(24)
        .border({ width: 1, color: Palette.line() })
        .shadow({ radius: 10, color: $r('app.color.c_card_shadow'), offsetY: 2 })
        .scale({ x: this.press.scale, y: this.press.scale })
        .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, '', 0.985))
        .focusable(true).accessibilityText(this.name + '，账户与云同步，' + this.syncLabel)
        .onKeyEvent((event: KeyEvent) => activateOnKey(event, () => this.onTap()))
        .onClick(() => this.onTap())
    } else {
      Row({ space: 12 }) {
        Stack() {
          Image($r('app.media.account_user')).width(28).height(28).objectFit(ImageFit.Contain)
        }.width(40).height(40).borderRadius(12).backgroundColor($r('app.color.c_account_empty_tile'))
        Text('未登录 GitHub，仅在本机保存词典与风格')
          .fontSize(Type.label).fontWeight(600).fontColor(Palette.text1()).layoutWeight(1)
        Button('前往登录', { type: ButtonType.Normal })
          .fontSize(Type.caption).fontColor(Palette.accent()).fontWeight(600)
          .backgroundColor(Color.Transparent).padding({ left: 8, right: 8, top: 4, bottom: 4 })
          .borderRadius(100)
          .scale({ x: this.press.scale, y: this.press.scale })
          .onTouch((event: TouchEvent) => this.press.touch(this.getUIContext(), event, '', 0.96))
          .onClick(() => this.onTap())
      }.width('100%').padding({ left: 14, right: 14, top: 12, bottom: 12 })
        .backgroundColor($r('app.color.c_account_empty_surface')).borderRadius(22)
        .border({ width: 1, color: $r('app.color.c_account_empty_border') })
        .shadow({ radius: 16, color: $r('app.color.c_card_shadow'), offsetY: 4 })
        .focusable(true).accessibilityText('未登录，账户与云同步，前往登录')
        .onKeyEvent((event: KeyEvent) => activateOnKey(event, () => this.onTap()))
        .onClick(() => this.onTap())
    }
  }
}

/** renderAccountScreen inset-group: 8vp header gap, 16vp label inset, 24vp group radius. */
@Component
export struct AccountSection {
  @Prop title: string = '';
  @Prop footer: string = '';
  @BuilderParam content: () => void;

  build() {
    Column({ space: 8 }) {
      if (this.title.length > 0) {
        Text(this.title).fontSize(Type.caption).fontWeight(500).fontColor(Palette.text2())
          .width('100%').padding({ left: 16 })
      }
      Group({ radius: 24 }) { this.content() }
      if (this.footer.length > 0) {
        Text(this.footer).fontSize(Type.caption).fontColor(Palette.text3()).width('100%').padding({ left: 16 })
      }
    }.width('100%')
  }
}

/** Prototype plain-separator list row with the exact extracted duotone icon. */
@Component
export struct AccountSettingRow {
  @State private press: PressFeedback = new PressFeedback();
  @Prop title: string = '';
  @Prop value: string = '';
  @Prop icon: Resource | undefined = undefined;
  @Prop chevron: boolean = false;
  @Prop accent: boolean = false;
  @Prop showDivider: boolean = true;
  @Prop interactive: boolean = false;
  onTap: () => void = () => {};

  build() {
    Column() {
      Row({ space: 12 }) {
        if (this.icon !== undefined) {
          Image(this.icon).width(26).height(26).objectFit(ImageFit.Contain)
        }
        Text(this.title).fontSize(16).fontColor(this.accent ? Palette.accent() : Palette.text1()).layoutWeight(1)
        if (this.value.length > 0) {
          Text(this.value).fontSize(Type.label).fontColor(Palette.text2()).textAlign(TextAlign.End)
            .constraintSize({ maxWidth: '55%' }).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        }
        if (this.chevron) {
          SymbolGlyph(symbolOf('chevron')).fontSize(12).fontColor([Palette.text3()])
        }
      }.width('100%').constraintSize({ minHeight: 52 })
        .padding({ left: 16, right: 16, top: 12, bottom: 12 })
        .scale({ x: this.press.scale, y: this.press.scale })
        .onTouch((event: TouchEvent) => { if (this.interactive) this.press.touch(this.getUIContext(), event, '', 0.985); })
        .focusable(this.interactive).accessibilityText(this.title + ' ' + this.value)
        .onKeyEvent((event: KeyEvent) => { if (this.interactive) activateOnKey(event, () => this.onTap()); })
        .onClick(() => { if (this.interactive) this.onTap(); })
      if (this.showDivider) {
        Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: 16 })
      }
    }.width('100%')
  }
}

/** renderAccountScreen: centered 84vp avatar and 22vp title, not a list profile row. */
@Component
export struct AccountHero {
  @Prop loggedIn: boolean = false;
  @Prop name: string = '';

  build() {
    Column() {
      Stack() {
        if (this.loggedIn) {
          Image('https://github.com/' + this.name + '.png?size=168')
            .alt($r('app.media.account_user')).width(84).height(84).borderRadius(42).objectFit(ImageFit.Cover)
        } else {
          Image($r('app.media.account_user')).width(42).height(42).objectFit(ImageFit.Contain)
        }
      }.width(84).height(84).borderRadius(42)
        .backgroundColor(this.loggedIn ? Palette.accent() : Palette.cardAlt()).margin({ bottom: 12 })
        .shadow(this.loggedIn ? accentShadow() : { radius: 0, color: Color.Transparent })
      Text(this.loggedIn ? this.name : '欢迎使用 OpenLess')
        .fontSize(22).fontWeight(600).fontColor(Palette.text1()).textAlign(TextAlign.Center)
      Text(this.loggedIn ? 'GitHub 已验证 · 重启保持登录' : '登录 GitHub 开启跨设备云同步')
        .fontSize(Type.label).fontColor(Palette.text2()).textAlign(TextAlign.Center).margin({ top: 4 })
    }.width('100%').padding({ left: 16, right: 16, top: 24, bottom: 24 }).borderRadius(24)
      .linearGradient({ angle: 135, colors: [[Palette.accentSoft(), 0], [Palette.card(), 1]] })
      .border({ width: 1, color: Palette.line() })
      .shadow({ radius: 10, color: $r('app.color.c_card_shadow'), offsetY: 2 })
  }
}
