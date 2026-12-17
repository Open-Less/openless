import { PressFeedback } from '../Kit';

/** Apply feedback to the actual hit target, not its parent or divider. */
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
      .scale({ x: this.feedback.scale, y: this.feedback.scale })
      .onHover((inside: boolean) => this.feedback.hover(this.ui, inside))
      .onTouch((event: TouchEvent) => this.feedback.touch(this.ui, event));
  }
}
