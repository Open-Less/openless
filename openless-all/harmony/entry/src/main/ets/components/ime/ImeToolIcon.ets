import { ImeTheme } from '../../inputmethod/ImeTheme'
import { imeToolGlyph } from './ImeToolGlyphs'

/** Source coordinate grid every glyph in ImeToolGlyphs is authored on. */
const GLYPH_GRID: number = 24

/**
 * HM-T1: scale a 24-unit glyph path into a concrete vp box.
 *
 * Root cause of the "icon stays tiny" bug: the glyph commands are authored on a
 * fixed 24x24 grid, and the old Shape viewPort wrapper NEVER scaled them
 * because the inner Path carried an explicit .width(24)/.height(24) layout box.
 * Raising iconSize only grew the empty Shape container while the drawing stayed
 * pinned to 24 units (~18vp visible ink) — which is why bumps 21 -> 25 -> 28
 * were invisible on device.
 *
 * Rewriting the coordinates themselves by iconSize / 24 (including arc radii
 * rx/ry, and skipping the A-command rotation/flags which must stay verbatim)
 * guarantees the glyph genuinely scales with iconSize on every surface.
 */
function scaleGlyphCommands(commands: string, iconSize: number): string {
  const factor: number = iconSize / GLYPH_GRID
  if (!(factor > 0) || Math.abs(factor - 1) < 0.0001) return commands
  const tokens = commands.match(/[A-Za-z]|-?\d*\.?\d+/g)
  if (!tokens) return commands
  const parts: string[] = []
  let index: number = 0
  while (index < tokens.length) {
    const letter: string = tokens[index]
    index++
    parts.push(letter)
    const upper: string = letter.toUpperCase()
    if (upper === 'Z') continue
    // Scaling mask for one argument group of the current command.
    let group: number = 2
    let mask: boolean[] = [true, true]
    if (upper === 'H' || upper === 'V') {
      group = 1
      mask = [true]
    } else if (upper === 'C') {
      group = 6
      mask = [true, true, true, true, true, true]
    } else if (upper === 'S' || upper === 'Q') {
      group = 4
      mask = [true, true, true, true]
    } else if (upper === 'A') {
      // rx ry rotation large-arc-flag sweep-flag x y
      group = 7
      mask = [true, true, false, false, false, true, true]
    }
    let count: number = 0
    while (index < tokens.length) {
      const token: string = tokens[index]
      const value: number = Number(token)
      if (Number.isNaN(value)) break
      index++
      if (mask[count % group]) {
        parts.push(String(Math.round(value * factor * 100) / 100))
      } else {
        parts.push(token)
      }
      count++
    }
  }
  return parts.join(' ')
}

/**
 * One tool glyph. The 24-unit outline grid is scaled by
 * scaleGlyphCommands() into the requested iconSize, so the tool page tile,
 * the pinned header slot and the editor option all render the same drawing
 * at whatever size they need.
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
    Path()
      .width(this.iconSize)
      .height(this.iconSize)
      .commands(scaleGlyphCommands(imeToolGlyph(this.glyph), this.iconSize))
      .stroke(this.foreground ? this.foreground : (this.accent ? ImeTheme.accent : ImeTheme.label))
      // Stroke is expressed in the same target-vp space as the scaled path so
      // it grows proportionally with the icon instead of thinning out.
      .strokeWidth(Math.max(1.4, 1.6 * (this.iconSize / GLYPH_GRID)))
      .strokeLineCap(LineCapStyle.Round)
      .strokeLineJoin(LineJoinStyle.Round)
      .fill(Color.Transparent)
      .accessibilityLevel('no')
  }
}
