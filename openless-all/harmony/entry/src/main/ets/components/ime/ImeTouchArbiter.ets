// Areas and window coordinates are in vp. Keep the down target through release,
// even when the T9 candidate rail changes the width of the grid.
import { pinyinAfter } from '../../inputmethod/PinyinSyllables'

interface KeyTarget {
  /** Unique registration id (a split thumb layout carries G/V twice). */
  id: string
  /** Semantic key code used for continuation/letter checks. */
  code: string
  area: Area
  press: (active: boolean, secondary: boolean) => void
  tap: () => void
  secondary: () => void
  hold?: () => void
  holdSecondary: boolean
  choice?: (phase: string, x: number, y: number) => void
}

class Contact {
  key: KeyTarget
  x: number
  y: number
  timer: number = -1
  multi: boolean = false
  held: boolean = false
  popup: boolean = false
  swipe: boolean = false
  done: boolean = false
  cancelled: boolean = false

  constructor(key: KeyTarget, point: TouchObject) {
    this.key = key
    this.x = point.windowX
    this.y = point.windowY
  }
}

// Frequent continuations only. An unknown or completed context is neutral.
function continuations(raw: string): string {
  const tail = raw.slice(-2).toLowerCase()
  if (['zh', 'ch', 'sh'].includes(tail)) return 'iaueo'
  if (['an', 'en', 'in', 'on'].includes(tail)) return 'g'
  const last = tail.slice(-1)
  if (!last) return ''
  if ('zcs'.includes(last)) return 'hiau'
  if ('jqx'.includes(last)) return 'iu'
  if ('gkh'.includes(last)) return 'uaeo'
  if ('bpmfdtnlryw'.includes(last)) return 'iaoue'
  if (last === 'a') return 'nio'
  if (last === 'i') return 'aneou'
  if (last === 'u') return 'aion'
  if (last === 'e') return 'ni'
  if (last === 'o') return 'nu'
  return ''
}

export class ImeTouchArbiter {
  private keys: Map<string, KeyTarget> = new Map()
  private active: Map<number, Contact> = new Map()
  private order: Contact[] = []

  register(code: string, area: Area, press: (active: boolean, secondary: boolean) => void,
    tap: () => void, secondary: () => void, hold?: () => void, holdSecondary: boolean = false,
    choice?: (phase: string, x: number, y: number) => void, id: string = ''): void {
    const keyId: string = id || code
    this.keys.set(keyId, { id: keyId, code, area, press, tap, secondary, hold, holdSecondary, choice })
  }

  unregister(id: string): void {
    this.keys.delete(id)
    if (this.order.some((c: Contact) => c.key.id === id)) this.cancel()
  }

  choosing(id: number): boolean {
    const c = this.active.get(id)
    return !!c && c.popup && !!c.key.choice
  }

  /** True while this pointer still owns a plain press with no popup/gesture taken. */
  pending(id: number): boolean {
    const c = this.active.get(id)
    return !!c && !c.done && !c.cancelled && !c.multi && !c.swipe && !c.popup && !c.held
  }

  /**
   * Overlay handwriting may only start on a single Latin letter key, mirroring
   * Android's ImeOverlayInkGate eligibility check.
   */
  letter(x: number, y: number): boolean {
    const key = this.hit(x, y, '')
    if (!key || key.code.length !== 1) return false
    return key.code >= 'a' && key.code <= 'z'
  }

  private hit(x: number, y: number, draft: string): KeyTarget | undefined {
    // Android ImeDynamicHitField port (bounded power field), adapted to the
    // registered Area boxes: visual = Area itself, raw/base = the 6/8 vp
    // gutter expansion that already defined this arbiter's hit. Three tiers,
    // in Android order: (1) raw expanded hit, (2) protected cores -- every
    // non-letter core, then every letter core (centre 60% of the cap) --
    // precede every weighted score, (3) neighbours within the envelope
    // compete on dist^2 - weight. Weight comes from the syllable-continuation
    // prior (pinyinAfter, uniform over the allowed set, exactly Android
    // publishPinyin) as (ln p - mean) clamped to [-2,2] times w^2 * 0.08,
    // then scaled per neighbour pair so no relative shift exceeds
    // 2 * min(w) * 0.035 (Android MAX_SHIFT .035). With no syllable prior the
    // legacy two-char continuations table is the fallback, now gated by the
    // same neighbour/envelope rules instead of the bare constant 0.16.
    // Split layouts: the registration id prefix ('R:' on the right half,
    // ''/'L:' on the left) is the cluster; correction never crosses it.
    const MAX_SHIFT: number = 0.035
    const isLetter = (key: KeyTarget): boolean => key.code.length === 1 && key.code >= 'a' && key.code <= 'z'
    const clusterOf = (key: KeyTarget): string => key.id.startsWith('R:') ? 'R' : 'L'
    const boxOf = (key: KeyTarget): number[] => {
      const a = key.area
      return [Number(a.globalPosition.x), Number(a.globalPosition.y), Number(a.width), Number(a.height)]
    }
    const inBox = (key: KeyTarget, padX: number, padY: number): boolean => {
      const b: number[] = boxOf(key)
      return b[2] > 0 && b[3] > 0 && x >= b[0] - padX && x < b[0] + b[2] + padX && y >= b[1] - padY && y < b[1] + b[3] + padY
    }
    const inCore = (key: KeyTarget): boolean => {
      const b: number[] = boxOf(key)
      return b[2] > 0 && b[3] > 0 && Math.abs(x - b[0] - b[2] / 2) < b[2] * 0.3 && Math.abs(y - b[1] - b[3] / 2) < b[3] * 0.3
    }
    // Tier 1: raw = nearest expanded hit (legacy normalized distance).
    let rawKey: KeyTarget | undefined = undefined
    let rawScore: number = Number.MAX_VALUE
    this.keys.forEach((key: KeyTarget) => {
      const b: number[] = boxOf(key)
      const w: number = b[2], h: number = b[3]
      if (w <= 0 || h <= 0) return
      const dx: number = Math.abs(x - b[0] - w / 2)
      const dy: number = Math.abs(y - b[1] - h / 2)
      // 6/8 vp gutters plus at most 3 vp inside the adjacent cap.
      if (dx > w / 2 + 9 || dy > h / 2 + 11) return
      const distance: number = dx * dx / (w * w) + dy * dy / (h * h)
      if (distance < rawScore) { rawKey = key; rawScore = distance }
    })
    if (!rawKey) return undefined
    const raw: KeyTarget = rawKey
    if (!isLetter(raw)) return raw
    // Tier 2: protected cores precede every weighted score.
    let coreKey: KeyTarget | undefined = undefined
    this.keys.forEach((key: KeyTarget) => { if (!coreKey && !isLetter(key) && inCore(key)) coreKey = key })
    if (coreKey) return coreKey
    this.keys.forEach((key: KeyTarget) => { if (!coreKey && isLetter(key) && inCore(key)) coreKey = key })
    if (coreKey) return coreKey
    // Tier 3: neighbour competition under the bounded power field.
    const rawText: string = draft
    const allowed: Set<string> = pinyinAfter(rawText)
    const weights: Map<string, number> = new Map<string, number>()
    const priorValid: boolean = (() => {
      const letters: KeyTarget[] = []
      this.keys.forEach((key: KeyTarget) => { if (isLetter(key)) letters.push(key) })
      if (allowed.size === 0 || letters.length === 0) return false
      const logs: Map<string, number> = new Map<string, number>()
      let sum: number = 0
      for (const key of letters) {
        const p: number = allowed.has(key.code) ? 1 / allowed.size : 0.0001
        const v: number = Math.log(Math.max(p, 0.0001))
        logs.set(key.id, v); sum += v
      }
      const distinct: Set<number> = new Set<number>()
      logs.forEach((v: number) => distinct.add(v))
      if (distinct.size <= 1) return false
      const mean: number = sum / letters.length
      for (const key of letters) {
        const b: number[] = boxOf(key)
        const c: number = Math.max(-2, Math.min(2, logs.get(key.id)! - mean))
        weights.set(key.id, c * b[2] * b[2] * 0.08)
      }
      return true
    })()
    const neighbours = (a: KeyTarget, b: KeyTarget): boolean => {
      if (clusterOf(a) !== clusterOf(b)) return false
      const ba: number[] = boxOf(a), bb: number[] = boxOf(b)
      const cxA: number = ba[0] + ba[2] / 2, cyA: number = ba[1] + ba[3] / 2
      const cxB: number = bb[0] + bb[2] / 2, cyB: number = bb[1] + bb[3] / 2
      const ddx: number = cxA - cxB, ddy: number = cyA - cyB
      const dist: number = Math.sqrt(ddx * ddx + ddy * ddy)
      return dist <= Math.max(ba[2], bb[2]) * 1.65 && Math.abs(cyA - cyB) <= Math.max(ba[3], bb[3]) * 1.6
    }
    const dist2 = (key: KeyTarget): number => {
      const b: number[] = boxOf(key)
      const ddx: number = x - b[0] - b[2] / 2
      const ddy: number = y - b[1] - b[3] / 2
      return ddx * ddx + ddy * ddy
    }
    if (priorValid) {
      // Android neighbour-pair scaling: relative shift <= 2 * delta.
      let scale: number = 1
      const letters: KeyTarget[] = []
      this.keys.forEach((key: KeyTarget) => { if (isLetter(key)) letters.push(key) })
      for (const a of letters) for (const b of letters) {
        if (!(a.id < b.id) || !neighbours(a, b)) continue
        const ba: number[] = boxOf(a), bb: number[] = boxOf(b)
        const ddx: number = (ba[0] + ba[2] / 2) - (bb[0] + bb[2] / 2)
        const ddy: number = (ba[1] + ba[3] / 2) - (bb[1] + bb[3] / 2)
        const dist: number = Math.sqrt(ddx * ddx + ddy * ddy)
        const delta: number = Math.min(ba[2], bb[2]) * MAX_SHIFT
        const diff: number = Math.abs((weights.get(a.id) || 0) - (weights.get(b.id) || 0))
        if (diff > 0) scale = Math.min(scale, 2 * dist * delta / diff)
      }
      if (scale < 1) weights.forEach((v: number, k: string) => weights.set(k, v * scale))
      let best: KeyTarget = raw
      let bestScore: number = dist2(raw) - (weights.get(raw.id) || 0)
      this.keys.forEach((cell: KeyTarget) => {
        if (!isLetter(cell) || !neighbours(raw, cell)) return
        const envelope: number = Math.min(boxOf(cell)[2], boxOf(raw)[2]) * MAX_SHIFT
        if (!inBox(cell, envelope, envelope)) return
        const nextScore: number = dist2(cell) - (weights.get(cell.id) || 0)
        if (nextScore < bestScore || (nextScore === bestScore && best.id !== raw.id && cell.id < best.id)) { best = cell; bestScore = nextScore }
      })
      return best
    }
    // Fallback: legacy continuations, gated by neighbour + envelope.
    const next: string = continuations(rawText)
    if (next.length === 0) return raw
    const likely = (key: KeyTarget): boolean => key.code.split('').some((s: string) => next.includes(s))
    let best: KeyTarget = raw
    let bestScore: number = rawScore - (likely(raw) ? 0.16 : 0)
    this.keys.forEach((cell: KeyTarget) => {
      if (!isLetter(cell) || !neighbours(raw, cell)) return
      const envelope: number = Math.min(boxOf(cell)[2], boxOf(raw)[2]) * MAX_SHIFT
      if (!inBox(cell, envelope, envelope)) return
      const b: number[] = boxOf(cell)
      const dx: number = Math.abs(x - b[0] - b[2] / 2)
      const dy: number = Math.abs(y - b[1] - b[3] / 2)
      const distance: number = dx * dx / (b[2] * b[2]) + dy * dy / (b[3] * b[3]) - (likely(cell) ? 0.16 : 0)
      if (distance < bestScore) { best = cell; bestScore = distance }
    })
    return best
  }

  private down(p: TouchObject, raw: string, multi: boolean, delay: number, symbols: boolean): void {
    if (this.active.has(p.id)) return
    const key = this.hit(p.windowX, p.windowY, raw)
    if (!key) return
    const c = new Contact(key, p)
    c.multi = multi || this.active.size > 0
    this.active.forEach((other: Contact) => {
      if (other.popup && other.key.choice) {
        other.key.choice('cancel', 0, 0)
        other.cancelled = true
      }
      if (other.swipe) {
        other.popup = false
        other.swipe = false
        other.key.press(true, false)
      }
      other.multi = true
      clearTimeout(other.timer)
    })
    this.active.set(p.id, c)
    this.order.push(c)
    key.press(true, false)
    const hold = key.hold
    if (!c.multi && (hold || key.choice || (symbols && key.holdSecondary))) {
      c.timer = setTimeout(() => {
        if (this.active.get(p.id) !== c || c.multi || c.swipe) return
        if (hold) {
          c.held = true
          hold()
        } else {
          // Preview until release so a cancelled press never types a symbol.
          c.popup = true
          c.swipe = true
          c.key.press(true, true)
          c.key.choice?.('open', c.x, c.y)
        }
      }, Math.max(200, Math.min(1000, delay)))
    }
  }

  private release(id: number, c: Contact): void {
    clearTimeout(c.timer)
    this.active.delete(id)
    c.done = true
    if (!this.order.some((other: Contact) => !other.done && other.key.id === c.key.id)) {
      c.key.press(false, false)
    }
    // Overlapping taps can lift in reverse order, including two on the same key.
    while (this.order.length && this.order[0].done) {
      const first = this.order.shift()!
      if (first.held || first.cancelled) continue
      if (first.swipe) first.key.secondary()
      else first.key.tap()
    }
  }

  cancel(): void {
    this.active.forEach((c: Contact) => {
      clearTimeout(c.timer)
      if (c.popup) c.key.choice?.('cancel', 0, 0)
      c.key.press(false, false)
    })
    this.active.clear()
    this.order = []
  }

  touch(e: TouchEvent, raw: string, threshold: number, delay: number = 350): void {
    if (e.type === TouchType.Cancel) {
      if (!e.changedTouches.length) this.cancel()
      else e.changedTouches.forEach((point: TouchObject) => {
        const contact = this.active.get(point.id)
        if (contact) {
          if (contact.popup) contact.key.choice?.('cancel', 0, 0)
          contact.cancelled = true
          this.release(point.id, contact)
        }
      })
      return
    }
    e.changedTouches.forEach((p: TouchObject) => {
      if (e.type === TouchType.Down) {
        this.down(p, raw, e.touches.length > 1, delay, threshold > 0)
        return
      }
      const c = this.active.get(p.id)
      if (!c) return
      if (c.popup) c.key.choice?.('move', p.windowX, p.windowY)
      const dx = Math.abs(p.windowX - c.x), up = c.y - p.windowY
      if (dx > 8 || Math.abs(up) > 8) clearTimeout(c.timer)
      if (!c.popup && !c.multi && !c.held && threshold > 0) {
        const swipe = up >= threshold && up > dx * 1.4
        if (swipe !== c.swipe && (swipe || up < threshold * 0.55)) {
          c.swipe = swipe
          c.key.press(true, swipe)
        }
      }
      if (e.type === TouchType.Up) this.release(p.id, c)
    })
  }
}
