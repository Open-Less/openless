import { PressFeedback } from '../Kit';

/** Only the content rebounds. The full-bleed fill stays clipped by the section. */
export function rowScale(feedback: PressFeedback): ScaleOptions {
  const scale = AppStorage.get<boolean>('reduceMotion') ? 1 : feedback.scale;
  return { x: scale, y: scale };
}

export class SettingsPress implements AttributeModifier<ButtonAttribute> {
  private feedback: PressFeedback;
  private ui: UIContext;

  constructor(feedback: PressFeedback, ui: UIContext) {
    this.feedback = feedback;
    this.ui = ui;
  }

  applyNormalAttribute(button: ButtonAttribute): void {
    button.stateEffect(false).hoverEffect(HoverEffect.None)
      .backgroundColor(this.feedback.rowColor())
      .onHover((inside: boolean) => this.feedback.hover(this.ui, inside))
      .onTouch((event: TouchEvent) => this.feedback.touch(this.ui, event, '', 0.992, true));
  }
}
