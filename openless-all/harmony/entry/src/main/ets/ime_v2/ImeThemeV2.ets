import { ImeTheme } from '../inputmethod/ImeTheme'

export enum ImeKeyTone {
  Primary,
  Function,
  Enter,
  Return
}

/** Geometry in vp; text sizes are converted to explicit vp at the render boundary. */
export class ImeThemeV2 extends ImeTheme {
  static readonly surface: Resource = ImeTheme.keyboard
  static readonly onAccent: Resource = $r('app.color.ime_accent_foreground')
  static readonly headerHeight: number = 44
  static readonly rowHeight: number = 46
  static readonly keyRadius: number = 6
  static readonly keyFont: number = 20
  static readonly candidateFont: number = 18
  static readonly hintFont: number = 11
  static readonly menuFont: number = 14
  static readonly holdDelay: number = 500
  static readonly swipeDistance: number = 26
  static readonly referenceWidth: number = 360
  static readonly referenceHeight: number = 300

  static fill(tone: ImeKeyTone): Resource {
    switch (tone) {
      case ImeKeyTone.Enter:
      case ImeKeyTone.Return:
        return ImeTheme.accent
      case ImeKeyTone.Function:
        return ImeTheme.functionKey
      default:
        return ImeTheme.key
    }
  }

  static ink(tone: ImeKeyTone): Resource {
    return tone === ImeKeyTone.Enter || tone === ImeKeyTone.Return ?
      ImeThemeV2.onAccent : ImeTheme.label
  }

  static clamp(value: number, low: number, high: number): number {
    return Math.max(low, Math.min(high, value))
  }

  static gap(panelWidth: number): number {
    return Math.max(3.5, panelWidth / 125)
  }

  static ratio(panelWidth: number, panelHeight: number): number {
    const horizontal = panelWidth > 0 ? panelWidth / ImeThemeV2.referenceWidth : 1
    const vertical = panelHeight > 0 ? panelHeight / ImeThemeV2.referenceHeight : 1
    return ImeThemeV2.clamp(Math.min(horizontal, vertical), 0.72, 1.25)
  }

  // Measured keyboard body excludes the candidate bar and bottom inset.
  static bodyScale(width: number, height: number): number {
    return ImeThemeV2.clamp(Math.min(width / 380, height / 220), 0.58, 1.15)
  }

  static font(base: number, factor: number = 1): string {
    return `${Math.round(base * factor * 10) / 10}vp`
  }

  static keySize(preference: number, factor: number): string {
    const size = [20, 22, 24, 26].includes(preference) ? preference : ImeThemeV2.keyFont
    return ImeThemeV2.font(size, factor)
  }

  static candidateSize(level: number, factor: number): string {
    const step = level === 0 || level === 2 ? level - 1 : 0
    return ImeThemeV2.font(ImeThemeV2.candidateFont + step * 2, factor)
  }

  static toolbarRatio(panelWidth: number): number {
    return panelWidth > 0 ? Math.min(1, panelWidth / ImeThemeV2.referenceWidth) : 1
  }

  static toolColumns(panelWidth: number): number {
    return panelWidth - 20 >= 8 * 44 + 7 * 12 ? 8 : 4
  }

  static toolSide(panelWidth: number, columns: number): number {
    const usable = panelWidth - 20 - (columns - 1) * 12
    return ImeThemeV2.clamp(usable / columns, 0, 62)
  }

  static holdMs(delay: number): number {
    return delay > 0 ? ImeThemeV2.clamp(delay, 200, 1000) : ImeThemeV2.holdDelay
  }

  static upward(dx: number, dy: number, threshold: number): boolean {
    return -dy > Math.max(8, threshold) && -dy >= 0.45 * Math.abs(dx)
  }

  /** Keep the transient hint within the panel, even on an edge key. */
  static hintOffset(keyLeft: number, keyWidth: number, panelWidth: number, hintWidth: number): number {
    const centered = keyLeft + (keyWidth - hintWidth) / 2
    return ImeThemeV2.clamp(centered, 0, panelWidth - hintWidth) - keyLeft
  }

  static hintTop(keyTop: number, bodyTop: number, bodyHeight: number, hintHeight: number): number {
    const top = keyTop - hintHeight - 4
    return ImeThemeV2.clamp(top, -bodyTop, bodyHeight - hintHeight) - keyTop
  }
}
