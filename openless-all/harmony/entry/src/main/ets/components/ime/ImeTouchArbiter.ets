// Areas and window coordinates are in vp. Keep the down target through release,
// even when the T9 candidate rail changes the width of the grid.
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

  private hit(x: number, y: number, raw: string): KeyTarget | undefined {
    const next = continuations(raw)
    let best: KeyTarget | undefined = undefined
    let score = Number.MAX_VALUE
    this.keys.forEach((key: KeyTarget) => {
      const a = key.area
      const w = Number(a.width), h = Number(a.height)
      const dx = Math.abs(x - Number(a.globalPosition.x) - w / 2)
      const dy = Math.abs(y - Number(a.globalPosition.y) - h / 2)
      // 6/8 vp gutters plus at most 3 vp inside the adjacent cap.
      if (w <= 0 || h <= 0 || dx > w / 2 + 9 || dy > h / 2 + 11) return
      const likely = next.length > 0 && key.code.split('').some((s: string) => next.includes(s))
      const distance = dx * dx / (w * w) + dy * dy / (h * h) - (likely ? 0.16 : 0)
      if (distance < score) {
        best = key
        score = distance
      }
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
