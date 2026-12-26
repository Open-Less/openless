import { Leading, Palette, Radius, Size, Space, Type } from '../../common/Theme';
import { symbolOf } from '../Icons';
import { PressFeedback, stopButtonKeyBubbling } from '../Kit';
import { SettingsPress, rowScale } from './SettingsPress';

/**
 * iOS settings rows that the shared kit does not cover.
 *
 * Every component here is presentational: values arrive as `@Prop`, actions leave
 * through a callback. No backend state, preference document or Api call is held
 * here, so the page stays the single owner of data.
 */

/**
 * `AccountProfileHeader(compact:)` from iOS: a 44pt avatar, the account name in
 * headline weight and a secondary status line. Not a navigation link on Harmony,
 * where cloud backup has no separate account screen.
 */
@Component
export struct SettingsProfileRow {
  @State private feedback: PressFeedback = new PressFeedback();
  @Prop symbol: string = 'person';
  @Prop title: string;
  @Prop status: string = '';
  @Prop showDivider: boolean = false;
  onTap: () => void = () => {
  };

  build() {
    Column() {
      Button({ type: ButtonType.Normal }) {
      Row({ space: Space.sm }) {
        Stack() {
          SymbolGlyph(symbolOf(this.symbol))
            .fontSize(Size.icon)
            .fontColor([Palette.accent()])
            .scale({ x: this.feedback.iconScale(), y: this.feedback.iconScale() })
            .animation({ duration: 140, curve: Curve.EaseOut })
        }
        .width(Size.touch)
        .height(Size.touch)
        .backgroundColor(Palette.accentSoft())
        .borderRadius(Radius.pill)
        .border({ width: 0.5, color: Palette.line() })

        Column({ space: 2 }) {
          Text(this.title)
            .fontSize(Type.cardTitle)
            .lineHeight(Leading.cardTitle)
            .fontWeight(FontWeight.Medium)
            .fontColor(Palette.text1())
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
          if (this.status.length > 0) {
            Text(this.status)
              .fontSize(Type.caption)
              .lineHeight(Leading.caption)
              .fontColor(Palette.text2())
              .maxLines(2)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
      }
      .width('100%')
      .constraintSize({ minHeight: 56 }).scale(rowScale(this.feedback))
      .padding({ left: Space.md, right: Space.md, top: Space.xs, bottom: Space.xs })
      }
      .width('100%').padding(0)
      .attributeModifier(new SettingsPress(this.feedback, this.getUIContext()))
      .accessibilityText(this.title + (this.status.length > 0 ? '，' + this.status : ''))
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => this.onTap())

      if (this.showDivider) {
        Divider()
          .color(Palette.line())
          .strokeWidth(0.5)
          .margin({ left: Space.md + Size.touch + Space.sm })
      }
    }
    .width('100%')
  }
}

/**
 * A plain action row, the way iOS renders `Button("配置翻译")` inside a Section:
 * accent label, 44pt tall, hairline separator. No icon tile, because iOS action
 * rows are text-only; data rows keep their 28pt tile.
 */
@Component
export struct SettingsActionRow {
  @State private feedback: PressFeedback = new PressFeedback();
  @Prop label: string;
  @Prop value: string = '';
  @Prop tone: string = 'accent';
  @Prop usable: boolean = true;
  @Prop showDivider: boolean = true;
  onTap: () => void = () => {
  };

  private ink(): Resource {
    if (!this.usable) return Palette.text3();
    if (this.tone === 'quiet') return Palette.text2();
    return Palette.accent();
  }

  build() {
    Column() {
      Button({ type: ButtonType.Normal }) {
        Row({ space: Space.sm }) {
          Text(this.label)
            .fontSize(Type.body).lineHeight(Leading.body).fontColor(this.ink())
            .layoutWeight(1).maxLines(2).textOverflow({ overflow: TextOverflow.Ellipsis })
          if (this.value.length > 0) {
            Text(this.value).fontSize(Type.label).lineHeight(Leading.label).fontColor(Palette.text2())
              .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
          }
        }
        .width('100%').constraintSize({ minHeight: Size.touch })
        .padding({ left: Space.md, right: Space.md }).scale(rowScale(this.feedback))
      }
      .width('100%').padding(0).enabled(this.usable)
      .attributeModifier(new SettingsPress(this.feedback, this.getUIContext()))
      .accessibilityText(this.label + (this.value.length > 0 ? '，' + this.value : ''))
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => { if (this.usable) this.onTap(); })

      if (this.showDivider) {
        Divider()
          .color(Palette.line())
          .strokeWidth(0.5)
          .margin({ left: Space.md })
      }
    }
    .width('100%')
  }
}

/**
 * Destructive row: iOS renders a destructive `Button` of an inset-grouped list as
 * centred red text. The page keeps the confirmation sheet, this row only asks.
 */
@Component
export struct SettingsDangerRow {
  @State private feedback: PressFeedback = new PressFeedback();
  @Prop label: string;
  @Prop usable: boolean = true;
  @Prop showDivider: boolean = false;
  onTap: () => void = () => {
  };

  build() {
    Column() {
      Button({ type: ButtonType.Normal }) {
        Text(this.label).fontSize(Type.body).lineHeight(Leading.body)
          .fontColor(this.usable ? Palette.danger() : Palette.text3())
          .textAlign(TextAlign.Center).width('100%').maxLines(2).scale(rowScale(this.feedback))
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .width('100%').constraintSize({ minHeight: Size.touch })
      .padding({ left: Space.md, right: Space.md }).enabled(this.usable)
      .attributeModifier(new SettingsPress(this.feedback, this.getUIContext()))
      .accessibilityText(this.label)
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => { if (this.usable) this.onTap(); })

      if (this.showDivider) {
        Divider()
          .color(Palette.line())
          .strokeWidth(0.5)
          .margin({ left: Space.md })
      }
    }
    .width('100%')
  }
}

/**
 * Microphone level test: the real input meter (`micLevel` storage link) next to
 * the row that starts and stops the monitor. The level is a prop, the toggle is a
 * callback; the monitor itself stays in the page.
 */
@Component
export struct SettingsMeterRow {
  @State private feedback: PressFeedback = new PressFeedback();
  @Prop title: string;
  @Prop hint: string = '';
  @Prop label: string = '';
  @Prop level: number = 0;
  @Prop testing: boolean = false;
  @Prop showDivider: boolean = true;
  onTap: () => void = () => {
  };

  build() {
    Column() {
      Button({ type: ButtonType.Normal }) {
      Row({ space: Space.sm }) {
        Column({ space: 2 }) {
          Text(this.title)
            .fontSize(Type.body)
            .lineHeight(Leading.body)
            .fontColor(Palette.text1())
          if (this.hint.length > 0) {
            Text(this.hint)
              .fontSize(Type.caption)
              .lineHeight(Leading.caption)
              .fontColor(Palette.text2())
              .maxLines(2)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)

        if (this.testing) {
          Progress({ value: Math.min(1, Math.max(0, this.level)), total: 1, type: ProgressType.Linear })
            .width(96).height(6).color(Palette.accent()).backgroundColor(Palette.control())
            .style({ strokeWidth: 6 }).accessibilityText('麦克风输入电平')
        }

        if (this.label.length > 0) {
          Text(this.label)
            .fontSize(Type.label)
            .lineHeight(Leading.label)
            .fontWeight(FontWeight.Medium)
            .fontColor(Palette.accent())
        }
      }
      .width('100%')
      .constraintSize({ minHeight: Size.touch }).scale(rowScale(this.feedback))
      .padding({ left: Space.md, right: Space.md, top: Space.xs, bottom: Space.xs })
      }
      .width('100%').padding(0)
      .attributeModifier(new SettingsPress(this.feedback, this.getUIContext()))
      .accessibilityText([this.title, this.hint, this.label].filter((text: string) => text.length > 0).join('，'))
      .onKeyEvent((event: KeyEvent) => stopButtonKeyBubbling(event))
      .onClick(() => this.onTap())

      if (this.showDivider) {
        Divider()
          .color(Palette.line())
          .strokeWidth(0.5)
          .margin({ left: Space.md })
      }
    }
    .width('100%')
  }
}
