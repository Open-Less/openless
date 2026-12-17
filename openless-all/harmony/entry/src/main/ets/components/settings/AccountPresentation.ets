import { cardShadow, Palette, Radius, Type } from '../../common/Theme';
import { Group, PressFeedback } from '../Kit';
import { SettingsPress, rowScale } from './SettingsPress';
import { SettingsAvatar } from '../../data/SettingsAvatar';
import { symbolOf } from '../Icons';

@Component
struct AccountMark {
  @Prop @Watch('updateAvatar') avatarUrl: string = '';
  @State private bitmap: PixelMap | undefined = undefined;
  private active: boolean = false;

  aboutToAppear(): void {
    this.active = true;
    this.updateAvatar();
  }

  aboutToDisappear(): void {
    this.active = false;
  }

  private updateAvatar(): void {
    const url = this.avatarUrl;
    this.bitmap = SettingsAvatar.cached(url);
    if (this.bitmap || !url) return;
    SettingsAvatar.load(url).then((bitmap: PixelMap | undefined) => {
      if (this.active && this.avatarUrl === url) this.bitmap = bitmap;
    });
  }

  @Prop markSize: number = 58;
  @Prop loggedIn: boolean = false;

  build() {
    Stack() {
      if (this.loggedIn) {
        Image($r('app.media.account_github')).width(this.markSize / 2).height(this.markSize / 2)
          .objectFit(ImageFit.Contain).fillColor(Palette.text1()).accessibilityLevel('no')
        if (this.bitmap) {
          // Keep the packaged mark underneath while loading and on failure.
          Image(this.bitmap).syncLoad(true).width(this.markSize).height(this.markSize).objectFit(ImageFit.Cover)
            .borderRadius(this.markSize / 2).clip(true).backgroundColor(Color.Transparent)
            .accessibilityLevel('no').hitTestBehavior(HitTestMode.None)
        }
      } else {
        SymbolGlyph(symbolOf('person')).fontSize(this.markSize / 2).fontColor([Palette.icon1()])
          .accessibilityLevel('no')
      }
    }.width(this.markSize).height(this.markSize).borderRadius(this.markSize / 2).clip(true)
      .backgroundColor(this.loggedIn ? Color.Transparent : Palette.cardAlt())
  }
}

/** renderNav2SearchableBody: two genuinely different L1 account states. */
@Component
export struct SettingsAccountEntry {
  @State private feedback: PressFeedback = new PressFeedback();
  @Prop avatarUrl: string = '';
  @Prop loggedIn: boolean = false;
  @Prop name: string = '';
  @Prop syncLabel: string = '未开启';
  onTap: () => void = () => {};

  build() {
    Stack() {
      Column() {
        Button({ type: ButtonType.Normal }) {
          if (this.loggedIn) {
            Row({ space: 14 }) {
              AccountMark({ markSize: 58, loggedIn: true, avatarUrl: this.avatarUrl })
              Column({ space: 3 }) {
                Text(this.name).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis }).fontSize(20).fontWeight(650).fontColor(Palette.text1())
                Text('GitHub 已登录 · ' + this.syncLabel).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis }).fontSize(13.5).fontColor(Palette.text2())
              }.alignItems(HorizontalAlign.Start).layoutWeight(1)
              SymbolGlyph(symbolOf('chevron')).fontSize(12).fontColor([Palette.text3()])
            }.width('100%').scale(rowScale(this.feedback))
          } else {
            Row({ space: 12 }) {
              Stack() {
                SymbolGlyph(symbolOf('person')).fontSize(28).fontColor([Palette.accent()]).accessibilityLevel('no')
              }.width(40).height(40).borderRadius(Radius.control).backgroundColor($r('app.color.c_account_empty_tile'))
              Text('未登录 GitHub，仅在本机保存词典与风格')
                .fontSize(Type.label).fontWeight(600).fontColor(Palette.text1()).layoutWeight(1)
              Text('前往登录').fontSize(Type.caption).fontColor(Palette.accent()).fontWeight(600)
            }.width('100%').scale(rowScale(this.feedback))
          }
        }.width('100%').height(88).padding({ left: 16, right: 16, top: 14, bottom: 14 })
          .borderRadius(Radius.card).clip(true).attributeModifier(new SettingsPress(this.feedback, this.getUIContext()))
          .accessibilityText(this.loggedIn ? this.name + '，账户与云同步，' + this.syncLabel : '未登录，账户与云同步，前往登录')
          .onClick(() => this.onTap())
      }.width('100%').backgroundColor(Palette.card())
        .borderWidth('1px').borderColor(Palette.surfaceEdge()).borderRadius(Radius.card).clip(true)
    }.width('100%').borderRadius(Radius.card).clip(false).shadow(cardShadow())
  }
}

/** renderAccountScreen inset-group: 8vp header gap, 16vp label inset, shared card radius. */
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
      Group() { this.content() }
      if (this.footer.length > 0) {
        Text(this.footer).fontSize(Type.caption).fontColor(Palette.text3()).width('100%').padding({ left: 16 })
      }
    }.width('100%')
  }
}

/** Plain-separator account row with an optional prototype vector. */
@Component
export struct AccountSettingRow {
  @State private feedback: PressFeedback = new PressFeedback();
  @Prop title: string = '';
  @Prop value: string = '';
  @Prop icon: Resource | undefined = undefined;
  @Prop dot: string = '';
  @Prop chevron: boolean = false;
  @Prop accent: boolean = false;
  @Prop showDivider: boolean = true;
  @Prop interactive: boolean = false;
  onTap: () => void = () => {};

  @Builder
  content() {
    Row({ space: 12 }) {
      if (this.icon !== undefined) {
        Image(this.icon).width(26).height(26).accessibilityLevel('no')
      }
      Text(this.title).fontSize(16).fontColor(this.accent ? Palette.accent() : Palette.text1()).layoutWeight(1)
      if (this.dot.length > 0) {
        Row().width(7).height(7).borderRadius(4).backgroundColor(this.dot).margin({ right: -6 })
      }
      if (this.value.length > 0) {
        Text(this.value).fontSize(Type.label).fontColor(Palette.text2()).textAlign(TextAlign.End)
          .constraintSize({ maxWidth: '55%' }).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      if (this.chevron) {
        SymbolGlyph(symbolOf('chevron')).fontSize(12).fontColor([Palette.text3()])
      }
    }.width('100%').constraintSize({ minHeight: 52 })
      .padding({ left: 16, right: 16, top: 12, bottom: 12 }).scale(rowScale(this.feedback))
  }

  build() {
    Column() {
      if (this.interactive) {
        Button({ type: ButtonType.Normal }) { this.content() }
          .width('100%').padding(0).borderRadius(0).attributeModifier(new SettingsPress(this.feedback, this.getUIContext()))
          .accessibilityText(this.title + ' ' + this.value).onClick(() => this.onTap())
      } else { this.content() }
      if (this.showDivider) {
        Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: 16 })
      }
    }.width('100%')
  }
}

/** renderAccountScreen: centered 84vp avatar and 22vp title, not a list profile row. */
@Component
export struct AccountHero {
  @Prop avatarUrl: string = '';
  @Prop loggedIn: boolean = false;
  @Prop name: string = '';

  build() {
    Stack() {
      Column() {
        AccountMark({ markSize: 84, loggedIn: this.loggedIn, avatarUrl: this.avatarUrl }).margin({ bottom: 12 })
        Text(this.loggedIn ? this.name : '欢迎使用 OpenLess')
          .fontSize(22).fontWeight(600).fontColor(Palette.text1()).textAlign(TextAlign.Center)
        Text(this.loggedIn ? 'GitHub 已验证 · 重启保持登录' : '登录 GitHub 开启跨设备云同步')
          .fontSize(Type.label).fontColor(Palette.text2()).textAlign(TextAlign.Center).margin({ top: 4 })
      }.width('100%').padding({ left: 16, right: 16, top: 24, bottom: 24 }).borderRadius(Radius.card).clip(true)
        .linearGradient({ angle: 135, colors: [[Palette.accentSoft(), 0], [Palette.card(), 1]] })
        .border({ width: 1, color: Palette.line() })
    }.width('100%').borderRadius(Radius.card).clip(false).shadow(cardShadow())
  }
}
