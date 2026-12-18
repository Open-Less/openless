import { ImeTheme } from '../../inputmethod/ImeTheme'
import { imeToolGlyph } from './ImeToolGlyphs'

/**
 * One tool glyph. The 24-unit outline grid is scaled by the Shape viewPort, so
 * the tool page tile, the pinned header slot and the editor option all render
 * the same drawing at whatever cap size they need.
 */
@Component
export struct ImeToolIcon {
  @Prop glyph: string = ''
  @Prop iconSize: number = 22
  @Prop accent: boolean = false
  // Explicit foreground wins over the accent/label pair (e.g. white glyph on
  // the voice panel's accent disc). Empty string keeps the previous behaviour.
  @Prop foreground: string = ''

  build() {
    Shape() {
      Path()
        .width(24)
        .height(24)
        .commands(imeToolGlyph(this.glyph))
        .stroke(this.foreground ? this.foreground : (this.accent ? ImeTheme.accent : ImeTheme.label))
        // HM-Q2: stroke grows with the slot so the enlarged header glyph
        // (TOOLBAR_ICON 25vp, was 21vp) keeps its drawn weight instead of
        // thinning out as the viewBox scales up.
        .strokeWidth(1.6 * Math.max(0.85, this.iconSize / 22))
        .strokeLineCap(LineCapStyle.Round)
        .strokeLineJoin(LineJoinStyle.Round)
        .fill(Color.Transparent)
    }
    .viewPort({ x: 0, y: 0, width: 24, height: 24 })
    .width(this.iconSize)
    .height(this.iconSize)
    .accessibilityLevel('no')
  }
}
