import { ImeTheme } from '../../inputmethod/ImeTheme'
import { imeToolGlyph } from './ImeToolGlyphs'

/** Source coordinate grid every glyph in ImeToolGlyphs is authored on. */
const GLYPH_GRID: number = 24

/**
 * HM-U1/HM-X2: fraction of iconSize that the glyph's real ink bounding box
 * fills. The raw 24-unit grid has wildly different margins per glyph (e.g.
 * `square` only spans 7..17, so it used to render at 42% of the box), which
 * is why the icons still read as tiny no matter how large iconSize got.
 * Fitting the measured bounding box to 86% leaves room for the rounded
 * stroke at both badge and toolbar sizes while keeping a uniform
 * aspect ratio and clear, full glyphs on device.
 */
const GLYPH_FILL_RATIO: number = 0.86

// Keep tiny overlaid badges inside the fitted box and strengthen large outlines.
function toolStrokeVp(size: number): number {
  return Math.min(size * 0.12, Math.max(1.5, Math.min(1.8, size * 0.05625)))
}

class GlyphBounds {
  minX: number = 0
  maxX: number = 0
  minY: number = 0
  maxY: number = 0
  valid: boolean = false
}

function updateBounds(bounds: GlyphBounds, x: number, y: number): void {
  if (!bounds.valid) {
    bounds.minX = x
    bounds.maxX = x
    bounds.minY = y
    bounds.maxY = y
    bounds.valid = true
    return
  }
  if (x < bounds.minX) bounds.minX = x
  if (x > bounds.maxX) bounds.maxX = x
  if (y < bounds.minY) bounds.minY = y
  if (y > bounds.maxY) bounds.maxY = y
}

/** Number of scalar arguments in one group of the given path command. */
function glyphArgCount(upper: string): number {
  if (upper === 'H' || upper === 'V') return 1
  if (upper === 'C') return 6
  if (upper === 'S' || upper === 'Q') return 4
  if (upper === 'A') return 7
  if (upper === 'M' || upper === 'L' || upper === 'T') return 2
  return 0
}

/** Sample a quadratic Bezier so the measured box follows the real curve. */
function sampleQuadratic(bounds: GlyphBounds, x0: number, y0: number,
  cx: number, cy: number, x1: number, y1: number): void {
  const steps: number = 24
  for (let i = 0; i <= steps; i++) {
    const t: number = i / steps
    const inv: number = 1 - t
    const x: number = inv * inv * x0 + 2 * inv * t * cx + t * t * x1
    const y: number = inv * inv * y0 + 2 * inv * t * cy + t * t * y1
    updateBounds(bounds, x, y)
  }
}

/** Sample a cubic Bezier so the measured box follows the real curve. */
function sampleCubic(bounds: GlyphBounds, x0: number, y0: number,
  c1x: number, c1y: number, c2x: number, c2y: number, x1: number, y1: number): void {
  const steps: number = 24
  for (let i = 0; i <= steps; i++) {
    const t: number = i / steps
    const inv: number = 1 - t
    const a: number = inv * inv * inv
    const b: number = 3 * inv * inv * t
    const c: number = 3 * inv * t * t
    const d: number = t * t * t
    const x: number = a * x0 + b * c1x + c * c2x + d * x1
    const y: number = a * y0 + b * c1y + c * c2y + d * y1
    updateBounds(bounds, x, y)
  }
}

/**
 * Sample an SVG elliptical arc (endpoint parameterisation) after converting it
 * to center parameterisation. Endpoints alone are NOT enough: circles such as
 * `M3 12 A9 9 0 1 0 21 12 A9 9 0 1 0 3 12 Z` only expose y=12 at their
 * endpoints, so an endpoint-only box would have zero height and blow the
 * scale up to infinity.
 */
function sampleArc(bounds: GlyphBounds, x1: number, y1: number,
  rxIn: number, ryIn: number, rotationDeg: number,
  largeArc: boolean, sweep: boolean, x2: number, y2: number): void {
  let rx: number = Math.abs(rxIn)
  let ry: number = Math.abs(ryIn)
  if (rx < 0.0001 || ry < 0.0001) {
    updateBounds(bounds, x2, y2)
    return
  }
  if (Math.abs(x1 - x2) < 0.0001 && Math.abs(y1 - y2) < 0.0001) {
    updateBounds(bounds, x1, y1)
    return
  }
  const phi: number = rotationDeg * Math.PI / 180
  const cosPhi: number = Math.cos(phi)
  const sinPhi: number = Math.sin(phi)
  const dx2: number = (x1 - x2) / 2
  const dy2: number = (y1 - y2) / 2
  const x1p: number = cosPhi * dx2 + sinPhi * dy2
  const y1p: number = -sinPhi * dx2 + cosPhi * dy2
  const lambda: number = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry)
  if (lambda > 1) {
    const grow: number = Math.sqrt(lambda)
    rx *= grow
    ry *= grow
  }
  const rx2: number = rx * rx
  const ry2: number = ry * ry
  const x1p2: number = x1p * x1p
  const y1p2: number = y1p * y1p
  const denom: number = rx2 * y1p2 + ry2 * x1p2
  let coef: number = 0
  if (denom > 0.0000001) {
    let num: number = rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2
    if (num < 0) num = 0
    const sign: number = largeArc !== sweep ? 1 : -1
    coef = sign * Math.sqrt(num / denom)
  }
  const cxp: number = coef * (rx * y1p / ry)
  const cyp: number = coef * (-ry * x1p / rx)
  const cx: number = cosPhi * cxp - sinPhi * cyp + (x1 + x2) / 2
  const cy: number = sinPhi * cxp + cosPhi * cyp + (y1 + y2) / 2
  const ux: number = (x1p - cxp) / rx
  const uy: number = (y1p - cyp) / ry
  const vx: number = (-x1p - cxp) / rx
  const vy: number = (-y1p - cyp) / ry
  const theta1: number = Math.atan2(uy, ux)
  let delta: number = Math.atan2(ux * vy - uy * vx, ux * vx + uy * vy)
  if (!sweep && delta > 0) delta -= Math.PI * 2
  if (sweep && delta < 0) delta += Math.PI * 2
  const steps: number = 32
  for (let i = 0; i <= steps; i++) {
    const angle: number = theta1 + delta * (i / steps)
    const cosA: number = Math.cos(angle)
    const sinA: number = Math.sin(angle)
    const px: number = cx + cosPhi * rx * cosA - sinPhi * ry * sinA
    const py: number = cy + sinPhi * rx * cosA + cosPhi * ry * sinA
    updateBounds(bounds, px, py)
  }
}

/** Measure the real ink bounds (including curve and arc bulges) of a glyph. */
function measureGlyphBounds(tokens: string[]): GlyphBounds {
  const bounds: GlyphBounds = new GlyphBounds()
  let index: number = 0
  let curX: number = 0
  let curY: number = 0
  let startX: number = 0
  let startY: number = 0
  let prevCubicCtrlX: number = 0
  let prevCubicCtrlY: number = 0
  let prevWasCubic: boolean = false
  while (index < tokens.length) {
    const letter: string = tokens[index]
    index++
    const upper: string = letter.toUpperCase()
    if (upper === 'Z') {
      curX = startX
      curY = startY
      prevWasCubic = false
      continue
    }
    const group: number = glyphArgCount(upper)
    if (group <= 0) continue
    let groupIndex: number = 0
    while (index < tokens.length) {
      const peek: number = Number(tokens[index])
      if (Number.isNaN(peek)) break
      const args: number[] = []
      let complete: boolean = true
      for (let k = 0; k < group; k++) {
        if (index >= tokens.length) {
          complete = false
          break
        }
        const value: number = Number(tokens[index])
        if (Number.isNaN(value)) {
          complete = false
          break
        }
        args.push(value)
        index++
      }
      if (!complete || args.length < group) break
      if (upper === 'M') {
        if (groupIndex === 0) {
          startX = args[0]
          startY = args[1]
        }
        curX = args[0]
        curY = args[1]
        updateBounds(bounds, curX, curY)
        prevWasCubic = false
      } else if (upper === 'H') {
        curX = args[0]
        updateBounds(bounds, curX, curY)
        prevWasCubic = false
      } else if (upper === 'V') {
        curY = args[0]
        updateBounds(bounds, curX, curY)
        prevWasCubic = false
      } else if (upper === 'L' || upper === 'T') {
        curX = args[0]
        curY = args[1]
        updateBounds(bounds, curX, curY)
        prevWasCubic = false
      } else if (upper === 'C') {
        sampleCubic(bounds, curX, curY, args[0], args[1], args[2], args[3], args[4], args[5])
        prevCubicCtrlX = args[2]
        prevCubicCtrlY = args[3]
        prevWasCubic = true
        curX = args[4]
        curY = args[5]
      } else if (upper === 'S') {
        const c1x: number = prevWasCubic ? (2 * curX - prevCubicCtrlX) : curX
        const c1y: number = prevWasCubic ? (2 * curY - prevCubicCtrlY) : curY
        sampleCubic(bounds, curX, curY, c1x, c1y, args[0], args[1], args[2], args[3])
        prevCubicCtrlX = args[0]
        prevCubicCtrlY = args[1]
        prevWasCubic = true
        curX = args[2]
        curY = args[3]
      } else if (upper === 'Q') {
        sampleQuadratic(bounds, curX, curY, args[0], args[1], args[2], args[3])
        prevWasCubic = false
        curX = args[2]
        curY = args[3]
      } else if (upper === 'A') {
        sampleArc(bounds, curX, curY, args[0], args[1], args[2],
          args[3] !== 0, args[4] !== 0, args[5], args[6])
        prevWasCubic = false
        curX = args[5]
        curY = args[6]
      }
      groupIndex++
    }
  }
  return bounds
}

/** Keep emitted coordinates compact and deterministic. */
function formatGlyphNumber(value: number): string {
  const rounded: number = Math.round(value * 100) / 100
  return String(rounded === 0 ? 0 : rounded)
}

/**
 * HM-U1/HM-X4: fit a glyph's measured bounding box into the target box and
 * center it geometrically.
 *
 * ArkUI Path.commands coordinates are in **px** while the component's
 * width/height are vp, so callers pass vp2px(iconSize) here; fitting into the
 * unconverted vp number made the whole glyph render ~1/density in the box's
 * top-left corner (and the vp stroke looked over-thick/black on top of it).
 * We measure the real ink bounds — sampling arcs and Beziers, not just
 * endpoints/control points — then uniformly scale the larger dimension to 86%
 * of the box and translate the bounds center onto the box center. Arc radii
 * scale with the same factor; rotation and arc flags stay verbatim.
 */
function scaleGlyphCommands(commands: string, boxPx: number): string {
  const tokens = commands.match(/[A-Za-z]|-?\d*\.?\d+/g)
  if (!tokens) return commands
  const bounds: GlyphBounds = measureGlyphBounds(tokens)
  if (!bounds.valid) return commands
  const width: number = bounds.maxX - bounds.minX
  const height: number = bounds.maxY - bounds.minY
  const extent: number = Math.max(width, height)
  if (!(extent > 0.0001) || !(boxPx > 0)) return commands
  const scale: number = (boxPx * GLYPH_FILL_RATIO) / extent
  const offsetX: number = boxPx / 2 - (bounds.minX + width / 2) * scale
  const offsetY: number = boxPx / 2 - (bounds.minY + height / 2) * scale
  const parts: string[] = []
  let index: number = 0
  while (index < tokens.length) {
    const letter: string = tokens[index]
    index++
    parts.push(letter)
    const upper: string = letter.toUpperCase()
    if (upper === 'Z') continue
    const group: number = glyphArgCount(upper)
    if (group <= 0) continue
    while (index < tokens.length) {
      const peek: number = Number(tokens[index])
      if (Number.isNaN(peek)) break
      const args: number[] = []
      let complete: boolean = true
      for (let k = 0; k < group; k++) {
        if (index >= tokens.length) {
          complete = false
          break
        }
        const value: number = Number(tokens[index])
        if (Number.isNaN(value)) {
          complete = false
          break
        }
        args.push(value)
        index++
      }
      if (!complete || args.length < group) break
      if (upper === 'H') {
        parts.push(formatGlyphNumber(args[0] * scale + offsetX))
      } else if (upper === 'V') {
        parts.push(formatGlyphNumber(args[0] * scale + offsetY))
      } else if (upper === 'A') {
        // A: rx ry x-axis-rotation large-arc-flag sweep-flag x y
        parts.push(formatGlyphNumber(Math.abs(args[0]) * scale))
        parts.push(formatGlyphNumber(Math.abs(args[1]) * scale))
        parts.push(formatGlyphNumber(args[2]))
        parts.push(args[3] !== 0 ? '1' : '0')
        parts.push(args[4] !== 0 ? '1' : '0')
        parts.push(formatGlyphNumber(args[5] * scale + offsetX))
        parts.push(formatGlyphNumber(args[6] * scale + offsetY))
      } else if (upper === 'M' || upper === 'L' || upper === 'T' ||
        upper === 'C' || upper === 'S' || upper === 'Q') {
        for (let k = 0; k + 1 < group; k += 2) {
          parts.push(formatGlyphNumber(args[k] * scale + offsetX))
          parts.push(formatGlyphNumber(args[k + 1] * scale + offsetY))
        }
      }
    }
  }
  return parts.join(' ')
}

/**
 * One tool glyph. The 24-unit outline grid is measured and re-fitted by
 * scaleGlyphCommands() into the requested iconSize, so the tool page tile,
 * the pinned header slot and the editor option all render the same drawing
 * at whatever size they need without baked-in grid padding.
 */
@Component
export struct ImeToolIcon {
  @Prop glyph: string = ''
  @Prop iconSize: number = 22
  @Prop accent: boolean = false
  // Explicit foreground wins over the accent/label pair (e.g. white glyph on
  // the voice panel's accent disc). Empty string keeps the previous behaviour.
  @Prop foreground: ResourceColor = ''

  build() {
    if (this.glyph === 'settings') {
      SymbolGlyph($r('sys.symbol.gearshape')).fontSize(`${this.iconSize}vp`)
        .fontColor([this.foreground ? this.foreground : (this.accent ? ImeTheme.accent : ImeTheme.secondary)])
        .accessibilityLevel('no')
    } else {
      Path()
        .width(this.iconSize)
        .height(this.iconSize)
        // Path.commands is px, so convert the vp box before generating the fitted,
        // geometrically centred path (component width/height stay vp).
        .commands(scaleGlyphCommands(imeToolGlyph(this.glyph), this.getUIContext().vp2px(this.iconSize)))
        // HM-X4: default ink is the theme's secondary gray (not near-black label),
        // explicit foreground and the accent highlight keep their precedence.
        .stroke(this.foreground ? this.foreground : (this.accent ? ImeTheme.accent : ImeTheme.secondary))
        .strokeWidth(this.glyph === 'quickTools' ? Math.min(2.2, this.iconSize * 0.12) : toolStrokeVp(this.iconSize))
        .strokeLineCap(LineCapStyle.Round)
        .strokeLineJoin(LineJoinStyle.Round)
        .fill(Color.Transparent)
        .accessibilityLevel('no')
    }
  }
}
