import SwiftUI
import UIKit

// MARK: - Kubai Icons (MIT, kubai-icons@0.18.1, icons.kubai.design)
// Auto-generated from official MIT kubai-icons line (24x24) & duotone (16x16) definitions.
// Static CGPaths are parsed once and cached in memory for zero per-frame allocation.

enum KubaiIconName: String, CaseIterable, Hashable, Sendable {
  case chart, clock, book, sparkles, sparkle, sliders, grid, translate
  case mic, keyboard, keyboardPlus, globe, refresh, copy, check, checkCircle
  case search, plus, minus, leaf, chevR, chevL, chevD, chevU, more
  case brush, person, userCheck, help, notes, shield, doc, braces
  case waveform, cpu, tap, speaker, pip, updown, panels
  case play, stop, share, wand, trash, xmark, extLink, drag, undo, info, calendar, listCheck, alert
  case cloud, cloudUpload, lock, unlock, key, server, settings, pencil

  var fallbackSymbol: String {
    switch self {
    case .chart: "chart.bar.xaxis"
    case .clock: "clock"
    case .book: "character.book.closed"
    case .sparkles: "sparkles"
    case .sparkle: "sparkle"
    case .sliders: "slider.horizontal.3"
    case .grid: "square.grid.2x2"
    case .translate: "character.bubble"
    case .mic: "mic"
    case .keyboard: "keyboard"
    case .keyboardPlus: "keyboard.badge.ellipsis"
    case .globe: "globe"
    case .refresh: "arrow.clockwise"
    case .copy: "doc.on.doc"
    case .check: "checkmark"
    case .checkCircle: "checkmark.circle"
    case .search: "magnifyingglass"
    case .plus: "plus"
    case .minus: "minus"
    case .leaf: "leaf"
    case .chevR: "chevron.right"
    case .chevL: "chevron.left"
    case .chevD: "chevron.down"
    case .chevU: "chevron.up"
    case .more: "ellipsis"
    case .brush: "paintbrush"
    case .person: "person.crop.circle"
    case .userCheck: "person.crop.circle.badge.checkmark"
    case .help: "questionmark.circle"
    case .notes: "list.bullet.rectangle"
    case .shield: "lock.shield"
    case .doc: "doc.text"
    case .braces: "curlybraces"
    case .waveform: "waveform"
    case .cpu: "cpu"
    case .tap: "hand.tap"
    case .speaker: "speaker.wave.2"
    case .pip: "pip"
    case .updown: "arrow.up.and.down"
    case .panels: "rectangle.grid.1x2"
    case .play: "play.fill"
    case .stop: "stop.fill"
    case .share: "square.and.arrow.up"
    case .wand: "wand.and.stars"
    case .trash: "trash"
    case .xmark: "xmark"
    case .extLink: "arrow.up.right"
    case .drag: "line.3.horizontal"
    case .undo: "arrow.uturn.backward"
    case .info: "info.circle"
    case .calendar: "calendar"
    case .listCheck: "checklist"
    case .alert: "exclamationmark.circle"
    case .cloud: "icloud"
    case .cloudUpload: "icloud.and.arrow.up"
    case .lock: "lock"
    case .unlock: "lock.open"
    case .key: "key"
    case .server: "server.rack"
    case .settings: "gearshape"
    case .pencil: "pencil"
    }
  }

  static func fromSymbol(_ symbol: String) -> KubaiIconName? {
    switch symbol {
    case "chart.bar.xaxis", "chart.bar": .chart
    case "clock", "clock.arrow.circlepath": .clock
    case "character.book.closed", "text.book.closed": .book
    case "sparkles": .sparkles
    case "sparkle": .sparkle
    case "slider.horizontal.3": .sliders
    case "square.grid.2x2": .grid
    case "character.bubble": .translate
    case "mic", "mic.fill", "mic.circle": .mic
    case "keyboard": .keyboard
    case "keyboard.badge.ellipsis": .keyboardPlus
    case "globe": .globe
    case "arrow.clockwise": .refresh
    case "doc.on.doc": .copy
    case "checkmark": .check
    case "checkmark.circle": .checkCircle
    case "magnifyingglass": .search
    case "plus": .plus
    case "minus": .minus
    case "leaf", "leaf.fill": .leaf
    case "chevron.right": .chevR
    case "chevron.left": .chevL
    case "chevron.down": .chevD
    case "chevron.up": .chevU
    case "ellipsis", "ellipsis.circle": .more
    case "paintbrush": .brush
    case "person", "person.fill", "person.crop.circle": .person
    case "person.crop.circle.badge.checkmark": .userCheck
    case "questionmark.circle": .help
    case "list.bullet.rectangle": .notes
    case "lock.shield": .shield
    case "doc.text": .doc
    case "curlybraces": .braces
    case "waveform", "waveform.path": .waveform
    case "cpu": .cpu
    case "hand.tap": .tap
    case "speaker.wave.2": .speaker
    case "pip": .pip
    case "arrow.up.and.down": .updown
    case "rectangle.grid.1x2": .panels
    case "play.fill": .play
    case "stop.fill": .stop
    case "square.and.arrow.up": .share
    case "wand.and.stars": .wand
    case "trash": .trash
    case "xmark": .xmark
    case "arrow.up.right": .extLink
    case "line.3.horizontal": .drag
    case "arrow.uturn.backward": .undo
    case "info.circle": .info
    case "calendar": .calendar
    case "checklist": .listCheck
    case "exclamationmark.circle", "exclamationmark.triangle": .alert
    case "icloud", "cloud": .cloud
    case "icloud.and.arrow.up": .cloudUpload
    case "lock", "lock.fill": .lock
    case "lock.open": .unlock
    case "key", "key.fill": .key
    case "server.rack": .server
    case "gearshape", "gear": .settings
    case "pencil", "square.and.pencil": .pencil
    default: nil
    }
  }
}

enum KubaiDuotoneIconName: String, CaseIterable, Hashable, Sendable {
  case user, userCheck, cloud, lock, brush, appearance, globe, waveform
  case mic, wand, sparkles, keyboard, keyboardPlus, sliders, panelBottom
  case help, notes, shield, doc, braces, settings, refresh, key, server, trash, check
  case alert, search, clock
}

// MARK: - Cached SVG Path Parser (Supports M/L/H/V/C/S/Q/A/Z)

private nonisolated enum SVGPathCache {
  private static let lock = NSLock()
  nonisolated(unsafe) private static var cache: [String: CGPath] = [:]

  static func cgPath(for d: String) -> CGPath {
    lock.lock()
    if let existing = cache[d] {
      lock.unlock()
      return existing
    }
    lock.unlock()
    let built = parse(d)
    lock.lock()
    cache[d] = built
    lock.unlock()
    return built
  }

  private static func parse(_ d: String) -> CGPath {
    let path = CGMutablePath()
    let scalars = Array(d.unicodeScalars)
    var i = 0
    let n = scalars.count

    func skipSep() {
      while i < n {
        let c = scalars[i]
        if c == " " || c == "," || c == "\n" || c == "\t" || c == "\r" { i += 1 } else { break }
      }
    }
    func isCommand(_ c: UnicodeScalar) -> Bool {
      (c >= "A" && c <= "Z") || (c >= "a" && c <= "z")
    }
    func nextNumber() -> CGFloat? {
      skipSep()
      guard i < n else { return nil }
      let start = i
      if scalars[i] == "+" || scalars[i] == "-" { i += 1 }
      var hasDigits = false
      while i < n && scalars[i] >= "0" && scalars[i] <= "9" { i += 1; hasDigits = true }
      if i < n && scalars[i] == "." {
        i += 1
        while i < n && scalars[i] >= "0" && scalars[i] <= "9" { i += 1; hasDigits = true }
      }
      if hasDigits && i < n && (scalars[i] == "e" || scalars[i] == "E") {
        let ePos = i
        i += 1
        if i < n && (scalars[i] == "+" || scalars[i] == "-") { i += 1 }
        var expDigits = false
        while i < n && scalars[i] >= "0" && scalars[i] <= "9" { i += 1; expDigits = true }
        if !expDigits { i = ePos }
      }
      guard hasDigits else { i = start; return nil }
      let str = String(String.UnicodeScalarView(scalars[start..<i]))
      return Double(str).map { CGFloat($0) }
    }
    func nextFlag() -> Bool? {
      skipSep()
      guard i < n else { return nil }
      if scalars[i] == "0" { i += 1; return false }
      if scalars[i] == "1" { i += 1; return true }
      return nil
    }

    var cmd: UnicodeScalar = "M"
    var cur = CGPoint.zero
    var startPt = CGPoint.zero
    var lastCtrl: CGPoint? = nil
    var lastCmd: UnicodeScalar = " "

    outer: while i < n {
      skipSep()
      if i >= n { break }
      let iterStart = i
      if isCommand(scalars[i]) {
        cmd = scalars[i]
        i += 1
      }
      let rel = cmd >= "a" && cmd <= "z"
      let upper = UnicodeScalar(String(cmd).uppercased())!
      switch upper {
      case "M":
        guard let x = nextNumber(), let y = nextNumber(), x.isFinite, y.isFinite else { break outer }
        let pt = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
        path.move(to: pt)
        cur = pt; startPt = pt; lastCtrl = nil
        cmd = rel ? "l" : "L"
      case "L":
        guard let x = nextNumber(), let y = nextNumber(), x.isFinite, y.isFinite else { break outer }
        let pt = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
        path.addLine(to: pt)
        cur = pt; lastCtrl = nil
      case "H":
        guard let x = nextNumber(), x.isFinite else { break outer }
        let pt = CGPoint(x: rel ? cur.x + x : x, y: cur.y)
        path.addLine(to: pt)
        cur = pt; lastCtrl = nil
      case "V":
        guard let y = nextNumber(), y.isFinite else { break outer }
        let pt = CGPoint(x: cur.x, y: rel ? cur.y + y : y)
        path.addLine(to: pt)
        cur = pt; lastCtrl = nil
      case "C":
        guard let x1 = nextNumber(), let y1 = nextNumber(),
              let x2 = nextNumber(), let y2 = nextNumber(),
              let x = nextNumber(), let y = nextNumber(),
              x1.isFinite, y1.isFinite, x2.isFinite, y2.isFinite, x.isFinite, y.isFinite else { break outer }
        let c1 = rel ? CGPoint(x: cur.x + x1, y: cur.y + y1) : CGPoint(x: x1, y: y1)
        let c2 = rel ? CGPoint(x: cur.x + x2, y: cur.y + y2) : CGPoint(x: x2, y: y2)
        let pt = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
        path.addCurve(to: pt, control1: c1, control2: c2)
        cur = pt; lastCtrl = c2
      case "S":
        guard let x2 = nextNumber(), let y2 = nextNumber(),
              let x = nextNumber(), let y = nextNumber(),
              x2.isFinite, y2.isFinite, x.isFinite, y.isFinite else { break outer }
        let c1: CGPoint
        if (lastCmd == "C" || lastCmd == "S"), let lc = lastCtrl {
          c1 = CGPoint(x: 2 * cur.x - lc.x, y: 2 * cur.y - lc.y)
        } else {
          c1 = cur
        }
        let c2 = rel ? CGPoint(x: cur.x + x2, y: cur.y + y2) : CGPoint(x: x2, y: y2)
        let pt = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
        path.addCurve(to: pt, control1: c1, control2: c2)
        cur = pt; lastCtrl = c2
      case "Q":
        guard let x1 = nextNumber(), let y1 = nextNumber(),
              let x = nextNumber(), let y = nextNumber(),
              x1.isFinite, y1.isFinite, x.isFinite, y.isFinite else { break outer }
        let c1 = rel ? CGPoint(x: cur.x + x1, y: cur.y + y1) : CGPoint(x: x1, y: y1)
        let pt = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
        path.addQuadCurve(to: pt, control: c1)
        cur = pt; lastCtrl = c1
      case "A":
        guard let rxIn = nextNumber(), let ryIn = nextNumber(),
              let rotDeg = nextNumber(), let largeArc = nextFlag(), let sweep = nextFlag(),
              let x = nextNumber(), let y = nextNumber(),
              rxIn.isFinite, ryIn.isFinite, rotDeg.isFinite, x.isFinite, y.isFinite else { break outer }
        let pt = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
        addSVGArc(to: path, from: cur, to: pt, rx: abs(rxIn), ry: abs(ryIn), xAxisRotationDeg: rotDeg, largeArc: largeArc, sweep: sweep)
        cur = pt; lastCtrl = nil
      case "Z":
        path.closeSubpath()
        cur = startPt; lastCtrl = nil
        if i == iterStart { break outer }
        skipSep()
        if i < n && !isCommand(scalars[i]) { break outer }
      default:
        break outer
      }
      if i == iterStart { break outer }
      lastCmd = upper
    }
    return path.copy() ?? path
  }

  /// W3C SVG 1.1 F.6.5 endpoint-to-center elliptical arc converted cleanly to cubic Beziers.
  private static func addSVGArc(
    to path: CGMutablePath,
    from p1: CGPoint,
    to p2: CGPoint,
    rx rx0: CGFloat,
    ry ry0: CGFloat,
    xAxisRotationDeg: CGFloat,
    largeArc: Bool,
    sweep: Bool
  ) {
    guard p1 != p2 else { return }
    guard rx0 > 1e-6 && ry0 > 1e-6 else { path.addLine(to: p2); return }
    let phi = xAxisRotationDeg * .pi / 180.0
    let cosPhi = cos(phi), sinPhi = sin(phi)
    let dx2 = (p1.x - p2.x) * 0.5
    let dy2 = (p1.y - p2.y) * 0.5
    let x1p = cosPhi * dx2 + sinPhi * dy2
    let y1p = -sinPhi * dx2 + cosPhi * dy2
    var rx = rx0, ry = ry0
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry)
    if lambda > 1.0 {
      let s = sqrt(lambda)
      rx *= s; ry *= s
    }
    let rx2 = rx * rx, ry2 = ry * ry, x1p2 = x1p * x1p, y1p2 = y1p * y1p
    let num = max(0, rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2)
    let den = max(1e-9, rx2 * y1p2 + ry2 * x1p2)
    let sign: CGFloat = (largeArc == sweep) ? -1.0 : 1.0
    let coef = sign * sqrt(num / den)
    let cxp = coef * (rx * y1p / ry)
    let cyp = coef * -(ry * x1p / rx)
    let cx = cosPhi * cxp - sinPhi * cyp + (p1.x + p2.x) * 0.5
    let cy = sinPhi * cxp + cosPhi * cyp + (p1.y + p2.y) * 0.5
    func angle(_ ux: CGFloat, _ uy: CGFloat, _ vx: CGFloat, _ vy: CGFloat) -> CGFloat {
      let dot = ux * vx + uy * vy
      let len = max(1e-9, sqrt(ux * ux + uy * uy) * sqrt(vx * vx + vy * vy))
      var a = acos(min(1, max(-1, dot / len)))
      if ux * vy - uy * vx < 0 { a = -a }
      return a
    }
    let ux = (x1p - cxp) / rx, uy = (y1p - cyp) / ry
    let vx = (-x1p - cxp) / rx, vy = (-y1p - cyp) / ry
    let theta1 = angle(1, 0, ux, uy)
    var dTheta = angle(ux, uy, vx, vy)
    if !sweep && dTheta > 0 { dTheta -= 2 * .pi }
    if sweep && dTheta < 0 { dTheta += 2 * .pi }
    let segs = max(1, Int(ceil(abs(dTheta) / (.pi / 2.0))))
    let delta = dTheta / CGFloat(segs)
    let t = (4.0 / 3.0) * tan(delta / 4.0)
    var a = theta1
    for _ in 0..<segs {
      let aNext = a + delta
      let cos1 = cos(a), sin1 = sin(a)
      let cos2 = cos(aNext), sin2 = sin(aNext)
      func mapPt(_ ex: CGFloat, _ ey: CGFloat) -> CGPoint {
        CGPoint(x: cosPhi * (rx * ex) - sinPhi * (ry * ey) + cx, y: sinPhi * (rx * ex) + cosPhi * (ry * ey) + cy)
      }
      let c1 = mapPt(cos1 - t * sin1, sin1 + t * cos1)
      let c2 = mapPt(cos2 + t * sin2, sin2 - t * cos2)
      let endPt = mapPt(cos2, sin2)
      path.addCurve(to: endPt, control1: c1, control2: c2)
      a = aNext
    }
  }
}

// MARK: - Kubai Line Icon View (24x24 Animated Linear Vector)

private struct KubaiLineLayerSpec: Sendable {
  let key: String
  let d: String
  let fill: Bool
  let secondary: Bool
  let hidden: Bool
  let butt: Bool
  let halfScale: Bool
}

private nonisolated struct CachedSVGShape: Shape {
  let d: String
  let viewBoxSize: CGFloat
  let halfScale: Bool
  nonisolated func path(in rect: CGRect) -> Path {
    let s = min(rect.width, rect.height) / viewBoxSize
    var transform = CGAffineTransform(scaleX: s, y: s)
    if halfScale {
      let c = viewBoxSize * 0.5
      transform = CGAffineTransform(translationX: c, y: c)
        .scaledBy(x: 0.5, y: 0.5)
        .translatedBy(x: -c, y: -c)
        .concatenating(transform)
    }
    let cg = SVGPathCache.cgPath(for: d)
    if let scaled = cg.copy(using: &transform) {
      return Path(scaled)
    }
    return Path(cg)
  }
}

/// Crisp Kubai Line 24x24 vector icon with triggerable semantic motion (tap / tab select / action).
struct KubaiIconView: View {
  let name: KubaiIconName
  var size: CGFloat = 20
  var strokeWidth: CGFloat = 1.85
  var color: Color = .primary
  var secondaryColor: Color? = nil
  var trigger: Int = 0

  @State private var pulseActive = false
  @State private var pulsePhase: Int = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.pageEnterPulse) private var pageEnterPulse

  init(
    _ name: KubaiIconName,
    size: CGFloat = 20,
    strokeWidth: CGFloat = 1.85,
    color: Color = .primary,
    secondaryColor: Color? = nil,
    trigger: Int = 0
  ) {
    self.name = name
    self.size = size
    self.strokeWidth = strokeWidth
    self.color = color
    self.secondaryColor = secondaryColor
    self.trigger = trigger
  }

  var body: some View {
    let layers = KubaiLineCatalog.layers(for: name)
    let scale = size / 24.0
    let lineWidth = strokeWidth * scale
    ZStack {
      ForEach(Array(layers.enumerated()), id: \.offset) { idx, layer in
        if !layer.hidden {
          let tint = layer.secondary ? (secondaryColor ?? color) : color
          layerView(layer, tint: tint, lineWidth: lineWidth, index: idx)
        }
      }
    }
    .frame(width: size, height: size)
    .scaleEffect(wholeIconScale)
    .rotationEffect(wholeIconRotation)
    .offset(wholeIconOffset)
    .onChange(of: trigger) { _ in playPulse() }
    .onChange(of: pageEnterPulse) { _ in playPulse() }
    .accessibilityHidden(true)
  }

  @ViewBuilder
  private func layerView(_ layer: KubaiLineLayerSpec, tint: Color, lineWidth: CGFloat, index: Int) -> some View {
    let shape = CachedSVGShape(d: layer.d, viewBoxSize: 24.0, halfScale: layer.halfScale)
    let rendered = Group {
      if layer.fill {
        shape.fill(tint)
      } else {
        shape.stroke(tint, style: StrokeStyle(lineWidth: lineWidth, lineCap: layer.butt ? .butt : .round, lineJoin: .round))
      }
    }
    rendered
      .scaleEffect(x: layerScaleX(layer.key, index: index), y: layerScaleY(layer.key, index: index), anchor: layerAnchor(layer.key))
      .rotationEffect(layerRotation(layer.key), anchor: layerAnchor(layer.key))
      .offset(layerOffset(layer.key, index: index))
      .opacity(layerOpacity(layer.key, index: index))
  }

  private func playPulse() {
    guard !reduceMotion else { return }
    pulsePhase &+= 1
    let current = pulsePhase
    withAnimation(ProductMotion.confirm) {
      pulseActive = true
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + ProductMotion.durationSmIn) {
      guard pulsePhase == current else { return }
      withAnimation(ProductMotion.settle) {
        pulseActive = false
      }
    }
  }

  private var wholeIconScale: CGFloat {
    guard pulseActive else { return 1.0 }
    switch name {
    case .sparkles, .sparkle, .check, .checkCircle, .shield: return 1.12
    case .refresh: return 0.94
    default: return 1.0
    }
  }

  private var wholeIconRotation: Angle {
    guard pulseActive else { return .zero }
    switch name {
    case .plus, .xmark, .settings: return .degrees(90)
    case .refresh: return .degrees(360)
    case .undo: return .degrees(-24)
    case .wand, .leaf: return .degrees(-10)
    default: return .zero
    }
  }

  private var wholeIconOffset: CGSize {
    guard pulseActive else { return .zero }
    switch name {
    case .search: return CGSize(width: 1.4, height: -1.4)
    case .chevR: return CGSize(width: 2.0, height: 0)
    case .chevL: return CGSize(width: -2.0, height: 0)
    case .chevD: return CGSize(width: 0, height: 1.8)
    case .chevU: return CGSize(width: 0, height: -1.8)
    case .play: return CGSize(width: 1.5, height: 0)
    default: return .zero
    }
  }

  private func layerAnchor(_ key: String) -> UnitPoint {
    switch (name, key) {
    case (.chart, "b0"), (.chart, "b1"), (.chart, "b2"): return .bottom
    case (.trash, "lid"): return .topTrailing
    case (.book, _): return .center
    default: return .center
    }
  }

  private func layerScaleX(_ key: String, index: Int) -> CGFloat {
    guard pulseActive else { return 1.0 }
    if name == .book && (key == "book" || key == "spine") { return 0.88 }
    if name == .globe && (key == "west" || key == "east") { return 0.55 }
    return 1.0
  }

  private func layerScaleY(_ key: String, index: Int) -> CGFloat {
    guard pulseActive else { return 1.0 }
    switch (name, key) {
    case (.chart, "b0"): return 0.55
    case (.chart, "b1"): return 1.18
    case (.chart, "b2"): return 0.72
    case (.waveform, _): return 0.72
    default: return 1.0
    }
  }

  private func layerRotation(_ key: String) -> Angle {
    guard pulseActive else { return .zero }
    switch (name, key) {
    case (.clock, "min"), (.clock, "hour"): return .degrees(-180)
    case (.clock, "arc"), (.clock, "head"): return .degrees(-20)
    case (.trash, "lid"): return .degrees(-14)
    case (.keyboardPlus, "badge"): return .degrees(90)
    case (.help, "hook"), (.help, "dot"): return .degrees(12)
    default: return .zero
    }
  }

  private func layerOffset(_ key: String, index: Int) -> CGSize {
    guard pulseActive else { return .zero }
    let s = size / 24.0
    switch (name, key) {
    case (.sliders, "k1"): return CGSize(width: -5.5 * s, height: 0)
    case (.sliders, "k2"): return CGSize(width: 5.5 * s, height: 0)
    case (.copy, "front"): return CGSize(width: 1.2 * s, height: 1.2 * s)
    case (.copy, "back"): return CGSize(width: -1.0 * s, height: -1.0 * s)
    case (.trash, "lid"): return CGSize(width: 0, height: -1.5 * s)
    case (.person, "head"), (.userCheck, "head"): return CGSize(width: 0, height: -1.4 * s)
    case (.braces, "left"): return CGSize(width: -1.2 * s, height: 0)
    case (.braces, "right"): return CGSize(width: 1.2 * s, height: 0)
    case (.share, "arrow"): return CGSize(width: 0, height: -1.6 * s)
    default: return .zero
    }
  }

  private func layerOpacity(_ key: String, index: Int) -> Double {
    guard pulseActive else { return 1.0 }
    if name == .more && (key == "d0" || key == "d1" || key == "d2") {
      return index == 1 ? 0.35 : 1.0
    }
    return 1.0
  }

  /// Renders the vector icon as a crisp UIImage for UIKit controls such as `UIMenu` or `UISearchTextField`.
  static func uiImage(
    _ name: KubaiIconName,
    size: CGFloat = 24,
    strokeWidth: CGFloat = 1.85,
    color: UIColor = .label,
    secondaryColor: UIColor? = nil,
    renderingMode: UIImage.RenderingMode = .alwaysTemplate,
    motionProgress: CGFloat = 0
  ) -> UIImage {
    let format = UIGraphicsImageRendererFormat()
    format.opaque = false
    let renderer = UIGraphicsImageRenderer(size: CGSize(width: size, height: size), format: format)
    let layers = KubaiLineCatalog.layers(for: name)
    let scale = size / 24.0
    let image = renderer.image { ctx in
      let cg = ctx.cgContext
      cg.setLineJoin(.round)
      cg.setLineWidth(strokeWidth * scale)
      let turningPage = name == .book && motionProgress > 0 && motionProgress < 1
      for layer in layers where !layer.hidden || (turningPage && layer.key == "leaf1") {
        let tint = layer.secondary ? (secondaryColor ?? color) : color
        var transform = CGAffineTransform(scaleX: scale, y: scale)
        if layer.halfScale {
          transform = CGAffineTransform(translationX: 12, y: 12)
            .scaledBy(x: 0.5, y: 0.5)
            .translatedBy(x: -12, y: -12)
            .concatenating(transform)
        }
        let p = SVGPathCache.cgPath(for: layer.d)
        let scaled = p.copy(using: &transform) ?? p
        cg.saveGState()
        if motionProgress > 0 {
          cg.concatenate(dockMotion(name, key: layer.key, progress: motionProgress, scale: scale))
          if layer.key == "leaf1" && turningPage {
            cg.setAlpha(sin(.pi * motionProgress))
          }
        }
        cg.addPath(scaled)
        if layer.fill {
          cg.setFillColor(tint.cgColor)
          cg.fillPath()
        } else {
          cg.setLineCap(layer.butt ? .butt : .round)
          cg.setStrokeColor(tint.cgColor)
          cg.strokePath()
        }
        cg.restoreGState()
      }
    }
    return image.withRenderingMode(renderingMode)
  }

  /// Native tap versions of Kubai's line-icon motions, using the same named vector layers.
  private static func dockMotion(_ name: KubaiIconName, key: String, progress: CGFloat, scale: CGFloat) -> CGAffineTransform {
    let ease = progress * progress * (3 - 2 * progress)
    let pulse = sin(.pi * ease)
    func around(_ x: CGFloat, _ y: CGFloat, _ change: CGAffineTransform) -> CGAffineTransform {
      CGAffineTransform(translationX: -x * scale, y: -y * scale)
        .concatenating(change)
        .concatenating(CGAffineTransform(translationX: x * scale, y: y * scale))
    }

    switch (name, key) {
    case (.clock, "min"), (.clock, "hour"):
      return around(12, 12.375, CGAffineTransform(rotationAngle: -2 * .pi * ease))
    case (.clock, "arc"), (.clock, "head"):
      return around(12.25, 12.375, CGAffineTransform(rotationAngle: -.pi / 7 * pulse)
        .scaledBy(x: 1 - 0.06 * pulse, y: 1 - 0.06 * pulse))
    case (.chart, "b0"), (.chart, "b1"), (.chart, "b2"):
      let delay = key == "b0" ? 0.0 : key == "b1" ? 0.12 : 0.24
      let phase = max(0, min(1, (progress - delay) / (0.76)))
      return around(12, 17, CGAffineTransform(scaleX: 1, y: 1 - 0.85 * sin(.pi * phase)))
    case (.book, "leaf1"):
      return around(12, 12, CGAffineTransform(scaleX: cos(.pi * ease), y: 1))
    case (.sliders, "k1"):
      return CGAffineTransform(translationX: -7.7 * pulse * scale, y: 0)
    case (.sliders, "k2"):
      return CGAffineTransform(translationX: 7.7 * pulse * scale, y: 0)
    case (.sparkles, "big"):
      return around(11, 13, CGAffineTransform(scaleX: 1 - 0.18 * pulse, y: 1 - 0.18 * pulse))
    case (.sparkles, "small"):
      return around(19, 5, CGAffineTransform(rotationAngle: .pi / 4 * pulse)
        .scaledBy(x: 1 + 0.18 * pulse, y: 1 + 0.18 * pulse))
    case (.grid, "t0"), (.grid, "t1"), (.grid, "t2"), (.grid, "t3"):
      return around(key == "t0" || key == "t2" ? 7 : 17, key == "t0" || key == "t1" ? 7 : 17,
                    CGAffineTransform(scaleX: 1 - 0.24 * pulse, y: 1 - 0.24 * pulse))
    case (.translate, "A"):
      return CGAffineTransform(translationX: pulse * scale, y: -pulse * scale)
    case (.translate, _):
      return CGAffineTransform(translationX: -pulse * scale, y: pulse * scale)
    default:
      return .identity
    }
  }
}

// MARK: - Kubai Duotone Icon View (16x16 Animated Two-Tone for Settings & Account)

private struct KubaiDuotoneLayerSpec: Sendable {
  let key: String
  let d: String
  let secondaryTone: Bool
  let strokeWidth: CGFloat?
  let clipPath: String?
  let cutoutPaths: [String]
}

/// Authentic Kubai Duotone 16x16 two-tone solid animated icon (icons.kubai.design).
/// Animates once on tap-enter (`trigger`) and once again on back/undo (`returnTrigger`).
struct KubaiDuotoneIconView: View {
  let name: KubaiDuotoneIconName
  var size: CGFloat = 28
  var color: Color = AppDesign.accent
  var trigger: Int = 0
  var returnTrigger: Int = 0

  @State private var phase: CGFloat = 0
  @State private var animToken: Int = 0
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    _ name: KubaiDuotoneIconName,
    size: CGFloat = 28,
    color: Color = AppDesign.accent,
    trigger: Int = 0,
    returnTrigger: Int = 0
  ) {
    self.name = name
    self.size = size
    self.color = color
    self.trigger = trigger
    self.returnTrigger = returnTrigger
  }

  private var secondaryColor: Color {
    color.opacity(colorScheme == .dark ? 0.44 : 0.36)
  }

  var body: some View {
    let layers = KubaiDuotoneCatalog.layers(for: name)
    let scale = size / 16.0
    ZStack {
      ForEach(Array(layers.enumerated()), id: \.offset) { idx, layer in
        duotoneLayer(layer, scale: scale, index: idx)
      }
    }
    .frame(width: size, height: size)
    .compositingGroup()
    .onChange(of: trigger) { _ in play(enter: true) }
    .onChange(of: returnTrigger) { _ in play(enter: false) }
    .accessibilityHidden(true)
  }

  @ViewBuilder
  private func duotoneLayer(_ layer: KubaiDuotoneLayerSpec, scale: CGFloat, index: Int) -> some View {
    let tint = layer.secondaryTone ? secondaryColor : color
    let shape = CachedSVGShape(d: layer.d, viewBoxSize: 16.0, halfScale: false)
    let base = Group {
      if let sw = layer.strokeWidth {
        shape.stroke(tint, style: StrokeStyle(lineWidth: sw * scale, lineCap: .round, lineJoin: .round))
      } else {
        shape.fill(tint)
      }
    }
    let clipped = Group {
      if let clipD = layer.clipPath {
        base.clipShape(CachedSVGShape(d: clipD, viewBoxSize: 16.0, halfScale: false))
      } else {
        base
      }
    }
    let masked = Group {
      if !layer.cutoutPaths.isEmpty {
        clipped.mask {
          ZStack {
            Rectangle().fill(.white)
            ForEach(Array(layer.cutoutPaths.enumerated()), id: \.offset) { _, cutD in
              CachedSVGShape(d: cutD, viewBoxSize: 16.0, halfScale: false)
                .fill(.black)
                .blendMode(.destinationOut)
            }
          }
          .compositingGroup()
        }
      } else {
        clipped
      }
    }
    masked
      .scaleEffect(x: duotoneScaleX(layer.key, index: index), y: duotoneScaleY(layer.key, index: index))
      .rotationEffect(duotoneRotation(layer.key, index: index))
      .offset(duotoneOffset(layer.key, scale: scale, index: index))
  }

  private func play(enter: Bool) {
    guard !reduceMotion else { return }
    animToken &+= 1
    let tok = animToken
    let peak: CGFloat = enter ? 1.0 : 0.82
    let upDur: Double = enter ? ProductMotion.durationMd : ProductMotion.durationSmIn
    let downDur: Double = enter ? ProductMotion.durationMd : ProductMotion.durationSmIn
    withAnimation(ProductMotion.overshoot(upDur)) {
      phase = peak
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + upDur * 0.92) {
      guard animToken == tok else { return }
      withAnimation(ProductMotion.easeOutStrong(downDur)) {
        phase = 0
      }
    }
  }

  private func duotoneScaleX(_ key: String, index: Int) -> CGFloat {
    guard phase > 0.001 else { return 1.0 }
    if name == .globe && (key == "1" || key == "2") { return 1.0 - 0.48 * phase }
    return 1.0 + (name == .shield && index == 0 ? 0.04 * phase : 0)
  }

  private func duotoneScaleY(_ key: String, index: Int) -> CGFloat {
    guard phase > 0.001 else { return 1.0 }
    if name == .waveform && index > 0 { return 1.0 - (index % 2 == 0 ? 0.32 : -0.14) * phase }
    if name == .sparkles && index == 0 { return 1.0 + 0.12 * phase }
    return 1.0
  }

  private func duotoneRotation(_ key: String, index: Int) -> Angle {
    guard phase > 0.001 else { return .zero }
    switch name {
    case .appearance where key == "1": return .degrees(Double(180 * phase))
    case .settings: return .degrees(Double(90 * phase))
    case .wand where index == 0: return .degrees(Double(-10 * phase))
    case .wand where index > 0: return .degrees(Double(45 * phase))
    case .help where index > 0: return .degrees(Double(-16 * phase))
    case .keyboardPlus where key == "badge": return .degrees(Double(90 * phase))
    case .refresh: return .degrees(Double(180 * phase))
    case .trash where index == 0: return .degrees(Double(-10 * phase))
    default: return .zero
    }
  }

  private func duotoneOffset(_ key: String, scale: CGFloat, index: Int) -> CGSize {
    guard phase > 0.001 else { return .zero }
    switch name {
    case .user, .userCheck:
      return CGSize(width: 0, height: (index == 0 ? -1.1 : -0.45) * phase * scale)
    case .sliders:
      if key == "1" { return CGSize(width: -2.4 * phase * scale, height: 0) }
      if key == "2" { return CGSize(width: 2.4 * phase * scale, height: 0) }
      return .zero
    case .keyboard, .keyboardPlus:
      return index > 0 && key != "badge" ? CGSize(width: 0, height: 0.65 * phase * scale) : .zero
    case .braces, .doc:
      if index == 1 { return CGSize(width: -0.6 * phase * scale, height: 0) }
      if index == 2 { return CGSize(width: 0.6 * phase * scale, height: 0) }
      return .zero
    case .cloud:
      return CGSize(width: (index == 0 ? 0.6 : -0.4) * phase * scale, height: 0)
    case .lock where index == 0:
      return CGSize(width: 0, height: -0.9 * phase * scale)
    case .notes where index > 0:
      return CGSize(width: 0.5 * phase * scale, height: 0)
    case .brush:
      return CGSize(width: 0.6 * phase * scale, height: -0.6 * phase * scale)
    default:
      return .zero
    }
  }
}

// MARK: - Generated Kubai Line Catalog (MIT)

private enum KubaiLineCatalog {
  static func layers(for name: KubaiIconName) -> [KubaiLineLayerSpec] {
    switch name {
    case .chart:
      return [
        .init(key: "axis", d: "M4 20L20 20", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "b0", d: "M7 17L7 11", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "b1", d: "M12 17L12 3", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
        .init(key: "b2", d: "M17 17L17 8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .clock:
      return [
        .init(key: "arc", d: "M4.764 10.369A7.75 7.75 0 1 1 6.77 17.855", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "head", d: "M3.518 7.098L4.764 10.369L8.035 9.123", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "min", d: "M12 12.375L12 8.125", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "hour", d: "M12 12.375L15.312 14.287", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .book:
      return [
        .init(key: "book", d: "M12 9A3 3 0 0 1 15 6H19.5A1.5 1.5 0 0 1 21 7.5V15.5A1.5 1.5 0 0 1 19.5 17H15A3 3 0 0 0 12 20A3 3 0 0 0 9 17H4.5A1.5 1.5 0 0 1 3 15.5V7.5A1.5 1.5 0 0 1 4.5 6H9A3 3 0 0 1 12 9Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "spine", d: "M12 9L12 20", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "leaf1", d: "M12 9A3 3 0 0 1 15 6H19.5A1.5 1.5 0 0 1 21 7.5V15.5A1.5 1.5 0 0 1 19.5 17H15A3 3 0 0 0 12 20Z", fill: false, secondary: false, hidden: true, butt: false, halfScale: false),
        .init(key: "leaf2", d: "M12 9A3 3 0 0 1 15 6H19.5A1.5 1.5 0 0 1 21 7.5V15.5A1.5 1.5 0 0 1 19.5 17H15A3 3 0 0 0 12 20Z", fill: false, secondary: false, hidden: true, butt: false, halfScale: false),
      ]
    case .sparkles:
      return [
        .init(key: "big", d: "M9.441 8.114C10.084 5.831 10.319 5 11 5C11.681 5 11.916 5.831 12.559 8.114L13.154 10.224C13.211 10.424 13.25 10.565 13.343 10.657C13.435 10.75 13.576 10.789 13.776 10.846L15.886 11.441C18.169 12.084 19 12.319 19 13C19 13.681 18.169 13.916 15.886 14.559L13.776 15.154C13.576 15.211 13.435 15.25 13.343 15.343C13.25 15.435 13.211 15.576 13.154 15.776L12.559 17.886C11.916 20.169 11.681 21 11 21C10.319 21 10.084 20.169 9.441 17.886L8.846 15.776C8.789 15.576 8.75 15.435 8.657 15.343C8.565 15.25 8.424 15.211 8.224 15.154L6.114 14.559C3.831 13.916 3 13.681 3 13C3 12.319 3.831 12.084 6.114 11.441L8.224 10.846C8.424 10.789 8.565 10.75 8.657 10.657C8.75 10.565 8.789 10.424 8.846 10.224Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "small", d: "M18.396 3.148C18.646 2.314 18.739 2 19 2C19.261 2 19.354 2.314 19.604 3.148L19.835 3.923C19.858 4 19.875 4.054 19.91 4.09C19.946 4.125 20 4.142 20.077 4.165L20.852 4.396C21.686 4.646 22 4.739 22 5C22 5.261 21.686 5.354 20.852 5.604L20.077 5.835C20 5.858 19.946 5.875 19.91 5.91C19.875 5.946 19.858 6 19.835 6.077L19.604 6.852C19.354 7.686 19.261 8 19 8C18.739 8 18.646 7.686 18.396 6.852L18.165 6.077C18.142 6 18.125 5.946 18.09 5.91C18.054 5.875 18 5.858 17.923 5.835L17.148 5.604C16.314 5.354 16 5.261 16 5C16 4.739 16.314 4.646 17.148 4.396L17.923 4.165C18 4.142 18.054 4.125 18.09 4.09C18.125 4.054 18.142 4 18.165 3.923Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .sparkle:
      return [
        .init(key: "star", d: "M12 3.5Q13.8 10.2 20.5 12Q13.8 13.8 12 20.5Q10.2 13.8 3.5 12Q10.2 10.2 12 3.5Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .sliders:
      return [
        .init(key: "t1", d: "M4 7L20 7", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "t2", d: "M4 17L20 17", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k1", d: "M13.25 7A2.75 2.75 0 1 1 18.75 7A2.75 2.75 0 1 1 13.25 7Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k2", d: "M5.25 17A2.75 2.75 0 1 1 10.75 17A2.75 2.75 0 1 1 5.25 17Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .grid:
      return [
        .init(key: "t0", d: "M4 5.8C4 5.057 4 4.586 4.293 4.293C4.586 4 5.057 4 5.8 4L8.2 4C8.943 4 9.414 4 9.707 4.293C10 4.586 10 5.057 10 5.8L10 8.2C10 8.943 10 9.414 9.707 9.707C9.414 10 8.943 10 8.2 10L5.8 10C5.057 10 4.586 10 4.293 9.707C4 9.414 4 8.943 4 8.2Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "t1", d: "M14 5.8C14 5.057 14 4.586 14.293 4.293C14.586 4 15.057 4 15.8 4L18.2 4C18.943 4 19.414 4 19.707 4.293C20 4.586 20 5.057 20 5.8L20 8.2C20 8.943 20 9.414 19.707 9.707C19.414 10 18.943 10 18.2 10L15.8 10C15.057 10 14.586 10 14.293 9.707C14 9.414 14 8.943 14 8.2Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "t2", d: "M4 15.8C4 15.057 4 14.586 4.293 14.293C4.586 14 5.057 14 5.8 14L8.2 14C8.943 14 9.414 14 9.707 14.293C10 14.586 10 15.057 10 15.8L10 18.2C10 18.943 10 19.414 9.707 19.707C9.414 20 8.943 20 8.2 20L5.8 20C5.057 20 4.586 20 4.293 19.707C4 19.414 4 18.943 4 18.2Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "t3", d: "M14 15.8C14 15.057 14 14.586 14.293 14.293C14.586 14 15.057 14 15.8 14L18.2 14C18.943 14 19.414 14 19.707 14.293C20 14.586 20 15.057 20 15.8L20 18.2C20 18.943 20 19.414 19.707 19.707C19.414 20 18.943 20 18.2 20L15.8 20C15.057 20 14.586 20 14.293 19.707C14 19.414 14 18.943 14 18.2Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .translate:
      return [
        .init(key: "dot", d: "M9 3L9 6", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "bar", d: "M3 6L15 6", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "pie", d: "M12.5 6C11 9.5 8 13.6 3.25 16.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "na", d: "M5.75 9.5L11 14.75", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "A", d: "M12.5 21L16.75 11L21 21M14.2 17L19.3 17", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .mic:
      return [
        .init(key: "body", d: "M9 6.2A3 3 0 0 1 15 6.2V11A3 3 0 0 1 9 11Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "stand", d: "M19 10.6A7 7 0 0 1 5 10.6", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "foot", d: "M12 17.6L12 21M9 21L15 21", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .keyboard:
      return [
        .init(key: "frame", d: "M3 9Q3 6 6 6H18Q21 6 21 9V15Q21 18 18 18H6Q3 18 3 15Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k0", d: "M5.8 10A0.95 0.95 0 1 1 7.7 10A0.95 0.95 0 1 1 5.8 10Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k1", d: "M9.3 10A0.95 0.95 0 1 1 11.2 10A0.95 0.95 0 1 1 9.3 10Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k2", d: "M12.8 10A0.95 0.95 0 1 1 14.7 10A0.95 0.95 0 1 1 12.8 10Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k3", d: "M16.3 10A0.95 0.95 0 1 1 18.2 10A0.95 0.95 0 1 1 16.3 10Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "space", d: "M8 14.2L16 14.2", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .keyboardPlus:
      return [
        .init(key: "frame", d: "M11.8 18H6Q3 18 3 15V9Q3 6 6 6H18Q21 6 21 9V10.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k0", d: "M5.8 10A0.95 0.95 0 1 1 7.7 10A0.95 0.95 0 1 1 5.8 10Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k1", d: "M9.3 10A0.95 0.95 0 1 1 11.2 10A0.95 0.95 0 1 1 9.3 10Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k2", d: "M12.8 10A0.95 0.95 0 1 1 14.7 10A0.95 0.95 0 1 1 12.8 10Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "k3", d: "M16.3 10A0.95 0.95 0 1 1 18.2 10A0.95 0.95 0 1 1 16.3 10Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "space", d: "M7.8 14.2L11.8 14.2", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "badge", d: "M18 12.8L18 19.2M14.8 16L21.2 16", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .globe:
      return [
        .init(key: "ring", d: "M3.5 12A8.5 8.5 0 1 1 20.5 12A8.5 8.5 0 1 1 3.5 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "west", d: "M12 3.5A4.2 8.5 0 0 0 12 20.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "east", d: "M12 3.5A4.2 8.5 0 0 1 12 20.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "equator", d: "M3.5 12L20.5 12", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .refresh:
      return [
        .init(key: "arc", d: "M19.471 13.05A7.75 7.75 0 1 1 16.195 6.027", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "head", d: "M15.047 2.72L16.195 6.027L12.889 7.175", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .copy:
      return [
        .init(key: "back", d: "M4 8.05C4 6.378 4 5.318 4.659 4.659C5.318 4 6.378 4 8.05 4L10.95 4C12.622 4 13.682 4 14.341 4.659C15 5.318 15 6.378 15 8.05L15 10.95C15 12.622 15 13.682 14.341 14.341C13.682 15 12.622 15 10.95 15L8.05 15C6.378 15 5.318 15 4.659 14.341C4 13.682 4 12.622 4 10.95Z", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
        .init(key: "front", d: "M9 13.05C9 11.378 9 10.318 9.659 9.659C10.318 9 11.378 9 13.05 9L15.95 9C17.622 9 18.682 9 19.341 9.659C20 10.318 20 11.378 20 13.05L20 15.95C20 17.622 20 18.682 19.341 19.341C18.682 20 17.622 20 15.95 20L13.05 20C11.378 20 10.318 20 9.659 19.341C9 18.682 9 17.622 9 15.95Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .check:
      return [
        .init(key: "check", d: "M4 11.785L9.617 17.402L20 5.998", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .checkCircle:
      return [
        .init(key: "ring", d: "M3 12A9 9 0 1 1 21 12A9 9 0 1 1 3 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "check", d: "M7.652 12.385L10.705 15.438L16.348 9.24", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .search:
      return [
        .init(key: "lens", d: "M4 10A6 6 0 1 1 16 10A6 6 0 1 1 4 10Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "handle", d: "M14.243 14.243L20 20", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .plus:
      return [
        .init(key: "plus", d: "M12 4L12 20M4 12L20 12", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .leaf:
      return [
        .init(key: "blade", d: "M7 17C6.5 9 11.5 4.5 19.5 4.5C19.5 12.5 15 17 7 17Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "stem", d: "M4.2 19.8L13.5 10.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .chevR:
      return [
        .init(key: "chev", d: "M9.5 18L15.5 12L9.5 6", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .chevL:
      return [
        .init(key: "chev", d: "M14.5 6L8.5 12L14.5 18", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .chevD:
      return [
        .init(key: "chev", d: "M6 9.5L12 15.5L18 9.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .chevU:
      return [
        .init(key: "chev", d: "M18 14.5L12 8.5L6 14.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .more:
      return [
        .init(key: "d0", d: "M3 12A2 2 0 1 1 7 12A2 2 0 1 1 3 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d1", d: "M10 12A2 2 0 1 1 14 12A2 2 0 1 1 10 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d2", d: "M17 12A2 2 0 1 1 21 12A2 2 0 1 1 17 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .brush:
      return [
        .init(key: "ring", d: "M3.5 12A8.5 8.5 0 1 1 20.5 12A8.5 8.5 0 1 1 3.5 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "half", d: "M12 3.5L12 20.5M4.5 8.5L12 8.5M3.6 12L12 12M4.5 15.5L12 15.5", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .person:
      return [
        .init(key: "ring", d: "M3 12A9 9 0 1 1 21 12A9 9 0 1 1 3 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "head", d: "M9.5 9A2.5 2.5 0 1 1 14.5 9A2.5 2.5 0 1 1 9.5 9Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "body", d: "M6.343 19A6 6 0 0 1 17.657 19", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .userCheck:
      return [
        .init(key: "head", d: "M8.125 7.5A3.875 3.875 0 1 1 15.875 7.5A3.875 3.875 0 1 1 8.125 7.5Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "body", d: "M11.501 20L6.111 20C5.497 20 5 19.503 5 18.889C5 16.741 6.741 15 8.889 15", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "badge", d: "M14 17.15L15.95 19.1L20 15.1", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .help:
      return [
        .init(key: "ring", d: "M3.5 12A8.5 8.5 0 1 1 20.5 12A8.5 8.5 0 1 1 3.5 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "hook", d: "M9.585 8.453A2.5 2.5 0 1 1 12 11.6V12.8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "dot", d: "M10.9 16.5A1.1 1.1 0 1 1 13.1 16.5A1.1 1.1 0 1 1 10.9 16.5Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .notes:
      return [
        .init(key: "box", d: "M5 6.3Q5 3.5 7.8 3.5H16.2Q19 3.5 19 6.3V17.7Q19 20.5 16.2 20.5H7.8Q5 20.5 5 17.7Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "l1", d: "M9 8.5L15 8.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "l2", d: "M9 12L15 12", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "l3", d: "M9 15.5L12.6 15.5", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .shield:
      return [
        .init(key: "body", d: "M12 3.5L18.8 6.2V11.4Q18.6 17.2 12 20.5Q5.4 17.2 5.2 11.4V6.2Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "check", d: "M8.8 11.8L11.1 14.1L15.4 9.6", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .doc:
      return [
        .init(key: "box", d: "M5 6.3Q5 3.5 7.8 3.5H16.2Q19 3.5 19 6.3V17.7Q19 20.5 16.2 20.5H7.8Q5 20.5 5 17.7Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "lt", d: "M10.25 9.2L8.3 12L10.25 14.8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "gt", d: "M13.75 9.2L15.7 12L13.75 14.8", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .braces:
      return [
        .init(key: "left", d: "M10 4H9A2 2 0 0 0 7 6V9A3 3 0 0 1 4 12A3 3 0 0 1 7 15V18A2 2 0 0 0 9 20H10", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "right", d: "M14 4H15A2 2 0 0 1 17 6V9A3 3 0 0 0 20 12A3 3 0 0 0 17 15V18A2 2 0 0 1 15 20H14", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .waveform:
      return [
        .init(key: "b0", d: "M4.5 10L4.5 14", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "b1", d: "M8.2 7.5L8.2 16.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "b2", d: "M12 4.5L12 19.5", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
        .init(key: "b3", d: "M15.8 7.5L15.8 16.5", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "b4", d: "M19.5 10L19.5 14", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .cpu:
      return [
        .init(key: "chip", d: "M6.5 8.7Q6.5 6.5 8.7 6.5H15.3Q17.5 6.5 17.5 8.7V15.3Q17.5 17.5 15.3 17.5H8.7Q6.5 17.5 6.5 15.3Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "core", d: "M10 10.8Q10 10 10.8 10H13.2Q14 10 14 10.8V13.2Q14 14 13.2 14H10.8Q10 14 10 13.2Z", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
        .init(key: "pins", d: "M9.5 3.8V6.5M14.5 3.8V6.5M9.5 17.5V20.2M14.5 17.5V20.2M3.8 9.5H6.5M3.8 14.5H6.5M17.5 9.5H20.2M17.5 14.5H20.2", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .tap:
      return [
        .init(key: "phone", d: "M7.2 6Q7.2 3.5 9.7 3.5H14.3Q16.8 3.5 16.8 6V18Q16.8 20.5 14.3 20.5H9.7Q7.2 20.5 7.2 18Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "island", d: "M10.5 7L13.5 7", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "v1", d: "M3.5 9L3.5 15", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
        .init(key: "v2", d: "M20.5 9L20.5 15", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .speaker:
      return [
        .init(key: "cone", d: "M4 9.5H8L12.2 6V18L8 14.5H4Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "w1", d: "M15.4 9.2A3.6 3.6 0 0 1 15.4 14.8", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
        .init(key: "w2", d: "M17.8 7.2A6.2 6.2 0 0 1 17.8 16.8", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .pip:
      return [
        .init(key: "screen", d: "M3.2 8Q3.2 5.2 6 5.2H18Q20.8 5.2 20.8 8V16Q20.8 18.8 18 18.8H6Q3.2 18.8 3.2 16Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "pip", d: "M11.4 12.2Q11.4 11 12.6 11H16.4Q17.6 11 17.6 12.2V14.4Q17.6 15.6 16.4 15.6H12.6Q11.4 15.6 11.4 14.4Z", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .updown:
      return [
        .init(key: "a1", d: "M8 19.5L8 4.5M4.8 7.8L8 4.5L11.2 7.8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "a2", d: "M16 4.5L16 19.5M12.8 16.2L16 19.5L19.2 16.2", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .panels:
      return [
        .init(key: "box", d: "M3.5 7.6Q3.5 5 6.1 5H17.9Q20.5 5 20.5 7.6V16.4Q20.5 19 17.9 19H6.1Q3.5 19 3.5 16.4Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "h", d: "M4 14.5L20 14.5", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .play:
      return [
        .init(key: "tri", d: "M7.5 5.8L18.5 12L7.5 18.2Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .stop:
      return [
        .init(key: "sq", d: "M6.5 8.7Q6.5 6.5 8.7 6.5H15.3Q17.5 6.5 17.5 8.7V15.3Q17.5 17.5 15.3 17.5H8.7Q6.5 17.5 6.5 15.3Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .share:
      return [
        .init(key: "arrow", d: "M12 14.2V4.5M8.5 8L12 4.5L15.5 8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "tray", d: "M6 12.2V18Q6 20 8 20H16Q18 20 18 18V12.2", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .wand:
      return [
        .init(key: "stick", d: "M3.3 20.7L13.75 10.25M16.25 7.75L20.7 3.3", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "s1", d: "M5.66 5.497C6.213 4.095 6.456 3.48 7 3.48C7.544 3.48 7.787 4.095 8.34 5.497L8.386 5.614L8.503 5.66C9.905 6.213 10.52 6.456 10.52 7C10.52 7.544 9.905 7.787 8.503 8.34L8.386 8.386L8.34 8.503C7.787 9.905 7.544 10.52 7 10.52C6.456 10.52 6.213 9.905 5.66 8.503L5.614 8.386L5.497 8.34C4.095 7.787 3.48 7.544 3.48 7C3.48 6.456 4.095 6.213 5.497 5.66L5.614 5.614Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "s2", d: "M16.538 16.538C16.713 16.095 16.956 15.48 17.5 15.48C18.044 15.48 18.287 16.095 18.462 16.538L18.462 16.538L18.462 16.538C18.905 16.713 19.52 16.956 19.52 17.5C19.52 18.044 18.905 18.287 18.462 18.462L18.462 18.462L18.462 18.462C18.287 18.905 18.044 19.52 17.5 19.52C16.956 19.52 16.713 18.905 16.538 18.462L16.538 18.462L16.538 18.462C16.095 18.287 15.48 18.044 15.48 17.5C15.48 16.956 16.095 16.713 16.538 16.538L16.538 16.538Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .trash:
      return [
        .init(key: "can", d: "M6 10V18.75A2.25 2.25 0 0 0 8.25 21H15.75A2.25 2.25 0 0 0 18 18.75V10", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "r1", d: "M10 12.9L10 17.3", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "r2", d: "M14 12.9L14 17.3", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "lid", d: "M9 6V4A1 1 0 0 1 10 3H14A1 1 0 0 1 15 4V6M5 6L19 6", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .xmark:
      return [
        .init(key: "x", d: "M6 6L18 18M18 6L6 18", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .extLink:
      return [
        .init(key: "arrow", d: "M11 13L20 4M14.343 4L20 4L20 9.657", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .drag:
      return [
        .init(key: "bars", d: "M5 8H19M5 12H19M5 16H19", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .undo:
      return [
        .init(key: "arc", d: "M20.081 16.761A7.75 7.75 0 1 0 4.919 16.761", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "head", d: "M7.268 14.166L4.919 16.761L2.324 14.413", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .info:
      return [
        .init(key: "ring", d: "M3.5 12A8.5 8.5 0 1 1 20.5 12A8.5 8.5 0 1 1 3.5 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "dot", d: "M10.9 8.2A1.1 1.1 0 1 1 13.1 8.2A1.1 1.1 0 1 1 10.9 8.2Z", fill: true, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "stem", d: "M12 11.5L12 16.8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .calendar:
      return [
        .init(key: "box", d: "M4 10.3C4 7.7 4 6.05 5.025 5.025C6.05 4 7.7 4 10.3 4L13.7 4C16.3 4 17.95 4 18.975 5.025C20 6.05 20 7.7 20 10.3L20 13.7C20 16.3 20 17.95 18.975 18.975C17.95 20 16.3 20 13.7 20L10.3 20C7.7 20 6.05 20 5.025 18.975C4 17.95 4 16.3 4 13.7Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "band", d: "M5 8L19 8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d0", d: "M6.88 11.96A1.1199999999999999 1.1199999999999999 0 1 1 9.12 11.96A1.1199999999999999 1.1199999999999999 0 1 1 6.88 11.96Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d1", d: "M10.88 11.96A1.1199999999999999 1.1199999999999999 0 1 1 13.12 11.96A1.1199999999999999 1.1199999999999999 0 1 1 10.88 11.96Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d2", d: "M14.88 11.96A1.1199999999999999 1.1199999999999999 0 1 1 17.12 11.96A1.1199999999999999 1.1199999999999999 0 1 1 14.88 11.96Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d3", d: "M6.88 16.04A1.1199999999999999 1.1199999999999999 0 1 1 9.12 16.04A1.1199999999999999 1.1199999999999999 0 1 1 6.88 16.04Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d4", d: "M10.88 16.04A1.1199999999999999 1.1199999999999999 0 1 1 13.12 16.04A1.1199999999999999 1.1199999999999999 0 1 1 10.88 16.04Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d5", d: "M14.88 16.04A1.1199999999999999 1.1199999999999999 0 1 1 17.12 16.04A1.1199999999999999 1.1199999999999999 0 1 1 14.88 16.04Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .listCheck:
      return [
        .init(key: "c1", d: "M4 7L5.7 8.7L8.4 4.8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "c2", d: "M4 17L5.7 18.7L8.4 14.8", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "l0", d: "M12 4L20 4", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "l1", d: "M12 9L20 9", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "l2", d: "M12 14L20 14", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "l3", d: "M12 19L20 19", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .alert:
      return [
        .init(key: "ring", d: "M3.5 12A8.5 8.5 0 1 1 20.5 12A8.5 8.5 0 1 1 3.5 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "stem", d: "M12 7.5L12 13", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
        .init(key: "dot", d: "M10.9 16.4A1.1 1.1 0 1 1 13.1 16.4A1.1 1.1 0 1 1 10.9 16.4Z", fill: true, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .cloud:
      return [
        .init(key: "cloud", d: "M7.1 19A4.1 4.1 0 0 1 6.702 10.819A5.9 5.9 0 1 1 18.274 12.267A3.4 3.4 0 0 1 17.6 19Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .cloudUpload:
      return [
        .init(key: "cloud", d: "M3.549 15.95A4.1 4.1 0 0 1 6.702 9.819A5.9 5.9 0 1 1 18.274 11.267A3.4 3.4 0 0 1 20.544 16.3", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "arrow", d: "M12 21L12 12M8 16L12 12L16 16", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .lock:
      return [
        .init(key: "shackle", d: "M8 11V7A4 4 0 0 1 16 7V11", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "body", d: "M5 16C5 14.171 5 12.757 5.879 11.879C6.757 11 8.171 11 10 11L14 11C15.829 11 17.243 11 18.121 11.879C19 12.757 19 14.171 19 16L19 16C19 17.829 19 19.243 18.121 20.121C17.243 21 15.829 21 14 21L10 21C8.171 21 6.757 21 5.879 20.121C5 19.243 5 17.829 5 16Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "hole", d: "M12 14.9L12 17.175", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .unlock:
      return [
        .init(key: "shackle-open", d: "M8 11V7A4 4 0 0 1 16 7V8.3", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "body", d: "M5 16C5 14.171 5 12.757 5.879 11.879C6.757 11 8.171 11 10 11L14 11C15.829 11 17.243 11 18.121 11.879C19 12.757 19 14.171 19 16L19 16C19 17.829 19 19.243 18.121 20.121C17.243 21 15.829 21 14 21L10 21C8.171 21 6.757 21 5.879 20.121C5 19.243 5 17.829 5 16Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "hole", d: "M12 14.9L12 17.175", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .key:
      return [
        .init(key: "bow", d: "M9.5 9A5.5 5.5 0 1 1 20.5 9A5.5 5.5 0 1 1 9.5 9Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "hole", d: "M14.15 8.25A1.6 1.6 0 1 1 17.35 8.25A1.6 1.6 0 1 1 14.15 8.25Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "shaft", d: "M11.111 12.889L2.272 21.728M4.747 19.253L6.338 20.844M6.868 17.132L8.459 18.723", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .server:
      return [
        .init(key: "rack", d: "M4 9.4C4 7.171 4 5.757 4.879 4.879C5.757 4 7.171 4 9.4 4L14.6 4C16.829 4 18.243 4 19.121 4.879C20 5.757 20 7.171 20 9.4L20 14.6C20 16.829 20 18.243 19.121 19.121C18.243 20 16.829 20 14.6 20L9.4 20C7.171 20 5.757 20 4.879 19.121C4 18.243 4 16.829 4 14.6Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "shelf", d: "M5 12L19 12", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d0", d: "M6.88 8A1.1199999999999999 1.1199999999999999 0 1 1 9.12 8A1.1199999999999999 1.1199999999999999 0 1 1 6.88 8Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "d1", d: "M6.88 16A1.1199999999999999 1.1199999999999999 0 1 1 9.12 16A1.1199999999999999 1.1199999999999999 0 1 1 6.88 16Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "slots", d: "M12 8L16 8M12 16L16 16", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .settings:
      return [
        .init(key: "gear", d: "M9.479 5.914C9.336 5.973 9.191 5.833 9.245 5.688L9.898 3.942C9.968 3.756 10.103 3.392 10.386 3.196C10.669 3 11.057 3 11.255 3L12.745 3C12.943 3 13.331 3 13.614 3.196C13.897 3.392 14.032 3.756 14.102 3.942L14.755 5.688C14.809 5.833 14.664 5.973 14.521 5.914L14.521 5.914C14.378 5.855 14.374 5.653 14.515 5.589L16.212 4.816C16.393 4.733 16.745 4.572 17.084 4.634C17.423 4.695 17.697 4.969 17.837 5.11L18.89 6.163C19.031 6.303 19.305 6.577 19.366 6.916C19.428 7.255 19.267 7.607 19.184 7.788L18.411 9.485C18.347 9.626 18.145 9.622 18.086 9.479L18.086 9.479C18.027 9.336 18.167 9.191 18.312 9.245L20.058 9.898C20.244 9.968 20.608 10.103 20.804 10.386C21 10.669 21 11.057 21 11.255L21 12.745C21 12.943 21 13.331 20.804 13.614C20.608 13.897 20.244 14.032 20.058 14.102L18.312 14.755C18.167 14.809 18.027 14.664 18.086 14.521L18.086 14.521C18.145 14.378 18.347 14.374 18.411 14.515L19.184 16.212C19.267 16.393 19.428 16.745 19.366 17.084C19.305 17.423 19.031 17.697 18.89 17.837L17.837 18.89C17.697 19.031 17.423 19.305 17.084 19.366C16.745 19.428 16.393 19.267 16.212 19.184L14.515 18.411C14.374 18.347 14.378 18.145 14.521 18.086L14.521 18.086C14.664 18.027 14.809 18.167 14.755 18.312L14.102 20.058C14.032 20.244 13.897 20.608 13.614 20.804C13.331 21 12.943 21 12.745 21L11.255 21C11.057 21 10.669 21 10.386 20.804C10.103 20.608 9.968 20.244 9.898 20.058L9.245 18.312C9.191 18.167 9.336 18.027 9.479 18.086L9.479 18.086C9.622 18.145 9.626 18.347 9.485 18.411L7.788 19.184C7.607 19.267 7.255 19.428 6.916 19.366C6.577 19.305 6.303 19.031 6.163 18.89L5.11 17.837C4.969 17.697 4.695 17.423 4.634 17.084C4.572 16.745 4.733 16.393 4.816 16.212L5.589 14.515C5.653 14.374 5.855 14.378 5.914 14.521L5.914 14.521C5.973 14.664 5.833 14.809 5.688 14.755L3.942 14.102C3.756 14.032 3.392 13.897 3.196 13.614C3 13.331 3 12.943 3 12.745L3 11.255C3 11.057 3 10.669 3.196 10.386C3.392 10.103 3.756 9.968 3.942 9.898L5.688 9.245C5.833 9.191 5.973 9.336 5.914 9.479L5.914 9.479C5.855 9.622 5.653 9.626 5.589 9.485L4.816 7.788C4.733 7.607 4.572 7.255 4.634 6.916C4.695 6.577 4.969 6.303 5.11 6.163L6.163 5.11C6.303 4.969 6.577 4.695 6.916 4.634C7.255 4.572 7.607 4.733 7.788 4.816L9.485 5.589C9.626 5.653 9.622 5.855 9.479 5.914Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "hole", d: "M9.375 12A2.625 2.625 0 1 1 14.625 12A2.625 2.625 0 1 1 9.375 12Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    case .pencil:
      return [
        .init(key: "body", d: "M15.8 4.4A2.1 2.1 0 0 1 18.8 4.4L19.6 5.2A2.1 2.1 0 0 1 19.6 8.2L9.2 18.6L4.5 19.5L5.4 14.8Z", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
        .init(key: "tip", d: "M13.8 6.4L17.6 10.2", fill: false, secondary: true, hidden: false, butt: false, halfScale: false),
      ]
    case .minus:
      return [
        .init(key: "bar", d: "M5 12L19 12", fill: false, secondary: false, hidden: false, butt: false, halfScale: false),
      ]
    }
  }
}

// MARK: - Generated Kubai Duotone Catalog (MIT)

private enum KubaiDuotoneCatalog {
  static func layers(for name: KubaiDuotoneIconName) -> [KubaiDuotoneLayerSpec] {
    switch name {
    case .user:
      return [
        .init(key: "0", d: "M5 5A3 3 0 1 1 11 5A3 3 0 1 1 5 5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M2 12.846C2 10.722 3.722 9 5.846 9L10.154 9C12.278 9 14 10.722 14 12.846L14 12.846C14 13.483 13.483 14 12.846 14L3.154 14C2.517 14 2 13.483 2 12.846Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .userCheck:
      return [
        .init(key: "0", d: "M5 5A3 3 0 1 1 11 5A3 3 0 1 1 5 5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: ["M7.539 11.231A3.692 3.692 0 1 1 14.923 11.231A3.692 3.692 0 1 1 7.539 11.231Z"]),
        .init(key: "1", d: "M2 12.846C2 10.722 3.722 9 5.846 9L10.154 9C12.278 9 14 10.722 14 12.846L14 12.846C14 13.483 13.483 14 12.846 14L3.154 14C2.517 14 2 13.483 2 12.846Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: ["M7.539 11.231A3.692 3.692 0 1 1 14.923 11.231A3.692 3.692 0 1 1 7.539 11.231Z"]),
        .init(key: "2", d: "M9.154 11.231L10.538 12.615L13.308 9.846", secondaryTone: false, strokeWidth: CGFloat(1.5), clipPath: nil, cutoutPaths: []),
      ]
    case .cloud:
      return [
        .init(key: "0", d: "M7.75 6A3.5 3.5 0 1 1 14.75 6A3.5 3.5 0 1 1 7.75 6Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M1 11C1 9.619 2.119 8.5 3.5 8.5L10 8.5C11.381 8.5 12.5 9.619 12.5 11L12.5 11C12.5 12.381 11.381 13.5 10 13.5L3.5 13.5C2.119 13.5 1 12.381 1 11ZM2.75 8.5A3.5 3.5 0 1 1 9.75 8.5A3.5 3.5 0 1 1 2.75 8.5Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .lock:
      return [
        .init(key: "0", d: "M4.75 7V5a3.25 3.25 0 0 1 6.5 0V7", secondaryTone: false, strokeWidth: CGFloat(1.5), clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M2 10.1C2 8.614 2 7.672 2.586 7.086C3.172 6.5 4.114 6.5 5.6 6.5L10.4 6.5C11.886 6.5 12.828 6.5 13.414 7.086C14 7.672 14 8.614 14 10.1L14 11.4C14 12.886 14 13.828 13.414 14.414C12.828 15 11.886 15 10.4 15L5.6 15C4.114 15 3.172 15 2.586 14.414C2 13.828 2 12.886 2 11.4Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M7.25 10C7.25 9.586 7.586 9.25 8 9.25L8 9.25C8.414 9.25 8.75 9.586 8.75 10L8.75 11.5C8.75 11.914 8.414 12.25 8 12.25L8 12.25C7.586 12.25 7.25 11.914 7.25 11.5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .brush:
      return [
        .init(key: "0", d: "M2.626 13.374C1.845 12.593 1.845 11.327 2.626 10.546L4.641 8.53L7.47 11.359L5.454 13.374C4.673 14.155 3.407 14.155 2.626 13.374Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M6.762 9.237C6.275 8.75 6.275 7.958 6.762 7.47L11.854 2.378C12.342 1.891 13.134 1.891 13.621 2.378L13.621 2.378C14.109 2.866 14.109 3.658 13.621 4.146L8.53 9.237C8.042 9.725 7.25 9.725 6.762 9.237Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .appearance:
      return [
        .init(key: "0", d: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", secondaryTone: false, strokeWidth: nil, clipPath: "M8 0L17 0L17 16L8 16Z", cutoutPaths: []),
      ]
    case .globe:
      return [
        .init(key: "0", d: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M8 1.625A3 6.375 0 0 1 8 14.375A3 6.375 0 0 1 8 1.625Z", secondaryTone: false, strokeWidth: CGFloat(1.25), clipPath: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", cutoutPaths: []),
        .init(key: "2", d: "M1.625 8H14.375", secondaryTone: false, strokeWidth: CGFloat(1.25), clipPath: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", cutoutPaths: []),
      ]
    case .waveform:
      return [
        .init(key: "0", d: "M1 7C1 5.143 1 3.964 1.732 3.232C2.464 2.5 3.643 2.5 5.5 2.5L10.5 2.5C12.357 2.5 13.536 2.5 14.268 3.232C15 3.964 15 5.143 15 7L15 9C15 10.857 15 12.036 14.268 12.768C13.536 13.5 12.357 13.5 10.5 13.5L5.5 13.5C3.643 13.5 2.464 13.5 1.732 12.768C1 12.036 1 10.857 1 9Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M2.875 7.125C2.875 6.78 3.155 6.5 3.5 6.5L3.5 6.5C3.845 6.5 4.125 6.78 4.125 7.125L4.125 8.875C4.125 9.22 3.845 9.5 3.5 9.5L3.5 9.5C3.155 9.5 2.875 9.22 2.875 8.875Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M5.125 5.625C5.125 5.28 5.405 5 5.75 5L5.75 5C6.095 5 6.375 5.28 6.375 5.625L6.375 10.375C6.375 10.72 6.095 11 5.75 11L5.75 11C5.405 11 5.125 10.72 5.125 10.375Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "3", d: "M7.375 5.125C7.375 4.78 7.655 4.5 8 4.5L8 4.5C8.345 4.5 8.625 4.78 8.625 5.125L8.625 10.875C8.625 11.22 8.345 11.5 8 11.5L8 11.5C7.655 11.5 7.375 11.22 7.375 10.875Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "4", d: "M9.625 6.625C9.625 6.28 9.905 6 10.25 6L10.25 6C10.595 6 10.875 6.28 10.875 6.625L10.875 9.375C10.875 9.72 10.595 10 10.25 10L10.25 10C9.905 10 9.625 9.72 9.625 9.375Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "5", d: "M11.875 7.125C11.875 6.78 12.155 6.5 12.5 6.5L12.5 6.5C12.845 6.5 13.125 6.78 13.125 7.125L13.125 8.875C13.125 9.22 12.845 9.5 12.5 9.5L12.5 9.5C12.155 9.5 11.875 9.22 11.875 8.875Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .mic:
      return [
        .init(key: "0", d: "M4.5 4.5C4.5 2.567 6.067 1 8 1L8 1C9.933 1 11.5 2.567 11.5 4.5L11.5 6C11.5 7.933 9.933 9.5 8 9.5L8 9.5C6.067 9.5 4.5 7.933 4.5 6Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M2.75 4.75V6a5.25 5.25 0 0 0 10.5 0V4.75", secondaryTone: false, strokeWidth: CGFloat(1.25), clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M5 14.25C5 13.836 5.336 13.5 5.75 13.5L7.375 13.5L7.375 11L8.625 11L8.625 13.5L10.25 13.5C10.664 13.5 11 13.836 11 14.25L11 14.25C11 14.664 10.664 15 10.25 15L5.75 15C5.336 15 5 14.664 5 14.25Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "a0", d: "M1.75 0.75A4 4 0 0 0 1.75 3.5", secondaryTone: false, strokeWidth: CGFloat(1.25), clipPath: nil, cutoutPaths: []),
        .init(key: "a1", d: "M14.25 0.75A4 4 0 0 1 14.25 3.5", secondaryTone: false, strokeWidth: CGFloat(1.25), clipPath: nil, cutoutPaths: []),
      ]
    case .wand:
      return [
        .init(key: "0", d: "M2.273 13.728C2.273 13.728 1.87 13.325 1.87 12.755C1.87 12.185 2.273 11.783 2.273 11.783L7.23 6.826C7.767 6.289 8.637 6.289 9.174 6.826L9.174 6.826C9.711 7.363 9.711 8.233 9.174 8.77L4.217 13.727C4.217 13.727 3.815 14.13 3.245 14.13C2.675 14.13 2.273 13.728 2.273 13.728Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M2.273 13.728C2.273 13.728 1.87 13.325 1.87 12.755C1.87 12.185 2.273 11.783 2.273 11.783L7.23 6.826C7.767 6.289 8.637 6.289 9.174 6.826L9.174 6.826C9.711 7.363 9.711 8.233 9.174 8.77L4.217 13.727C4.217 13.727 3.815 14.13 3.245 14.13C2.675 14.13 2.273 13.728 2.273 13.728Z", secondaryTone: false, strokeWidth: nil, clipPath: "M4.818 6.939L8.707 3.05L12.95 7.293L9.061 11.182Z", cutoutPaths: []),
        .init(key: "2", d: "M10.503 2.559A0.5 0.5 0 0 1 11.497 2.559A1.75 1.75 0 0 0 13.441 4.503A0.5 0.5 0 0 1 13.441 5.497A1.75 1.75 0 0 0 11.497 7.441A0.5 0.5 0 0 1 10.503 7.441A1.75 1.75 0 0 0 8.559 5.497A0.5 0.5 0 0 1 8.559 4.503A1.75 1.75 0 0 0 10.503 2.559Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .sparkles:
      return [
        .init(key: "0", d: "M6.041 5.101A0.75 0.75 0 0 1 7.519 5.101A2.917 2.917 0 0 0 10.899 8.481A0.75 0.75 0 0 1 10.899 9.959A2.917 2.917 0 0 0 7.519 13.339A0.75 0.75 0 0 1 6.041 13.339A2.917 2.917 0 0 0 2.661 9.959A0.75 0.75 0 0 1 2.661 8.481A2.917 2.917 0 0 0 6.041 5.101Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M11.25 2.483A0.5 0.5 0 0 1 12.25 2.483A1.313 1.313 0 0 0 13.517 3.75A0.5 0.5 0 0 1 13.517 4.75A1.313 1.313 0 0 0 12.25 6.017A0.5 0.5 0 0 1 11.25 6.017A1.313 1.313 0 0 0 9.983 4.75A0.5 0.5 0 0 1 9.983 3.75A1.313 1.313 0 0 0 11.25 2.483Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .keyboard:
      return [
        .init(key: "0", d: "M1 7C1 5.143 1 3.964 1.732 3.232C2.464 2.5 3.643 2.5 5.5 2.5L10.5 2.5C12.357 2.5 13.536 2.5 14.268 3.232C15 3.964 15 5.143 15 7L15 9C15 10.857 15 12.036 14.268 12.768C13.536 13.5 12.357 13.5 10.5 13.5L5.5 13.5C3.643 13.5 2.464 13.5 1.732 12.768C1 12.036 1 10.857 1 9Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M3.25 5.5A0.75 0.75 0 1 1 4.75 5.5A0.75 0.75 0 1 1 3.25 5.5ZM5.917 5.5A0.75 0.75 0 1 1 7.417 5.5A0.75 0.75 0 1 1 5.917 5.5ZM8.583 5.5A0.75 0.75 0 1 1 10.083 5.5A0.75 0.75 0 1 1 8.583 5.5ZM11.25 5.5A0.75 0.75 0 1 1 12.75 5.5A0.75 0.75 0 1 1 11.25 5.5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M3.25 8A0.75 0.75 0 1 1 4.75 8A0.75 0.75 0 1 1 3.25 8ZM5.917 8A0.75 0.75 0 1 1 7.417 8A0.75 0.75 0 1 1 5.917 8ZM8.583 8A0.75 0.75 0 1 1 10.083 8A0.75 0.75 0 1 1 8.583 8ZM11.25 8A0.75 0.75 0 1 1 12.75 8A0.75 0.75 0 1 1 11.25 8Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "3", d: "M5.5 10.5C5.5 10.155 5.78 9.875 6.125 9.875L9.875 9.875C10.22 9.875 10.5 10.155 10.5 10.5L10.5 10.5C10.5 10.845 10.22 11.125 9.875 11.125L6.125 11.125C5.78 11.125 5.5 10.845 5.5 10.5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .keyboardPlus:
      return [
        .init(key: "0", d: "M1 7C1 5.143 1 3.964 1.732 3.232C2.464 2.5 3.643 2.5 5.5 2.5L10.5 2.5C12.357 2.5 13.536 2.5 14.268 3.232C15 3.964 15 5.143 15 7L15 9C15 10.857 15 12.036 14.268 12.768C13.536 13.5 12.357 13.5 10.5 13.5L5.5 13.5C3.643 13.5 2.464 13.5 1.732 12.768C1 12.036 1 10.857 1 9Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: ["M9.3 12.2A3.7 3.7 0 1 1 16.7 12.2A3.7 3.7 0 1 1 9.3 12.2Z"]),
        .init(key: "1", d: "M3.25 5.5A0.75 0.75 0 1 1 4.75 5.5A0.75 0.75 0 1 1 3.25 5.5ZM5.917 5.5A0.75 0.75 0 1 1 7.417 5.5A0.75 0.75 0 1 1 5.917 5.5ZM8.583 5.5A0.75 0.75 0 1 1 10.083 5.5A0.75 0.75 0 1 1 8.583 5.5ZM11.25 5.5A0.75 0.75 0 1 1 12.75 5.5A0.75 0.75 0 1 1 11.25 5.5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: ["M9.3 12.2A3.7 3.7 0 1 1 16.7 12.2A3.7 3.7 0 1 1 9.3 12.2Z"]),
        .init(key: "2", d: "M3.25 8A0.75 0.75 0 1 1 4.75 8A0.75 0.75 0 1 1 3.25 8ZM5.917 8A0.75 0.75 0 1 1 7.417 8A0.75 0.75 0 1 1 5.917 8ZM8.583 8A0.75 0.75 0 1 1 10.083 8A0.75 0.75 0 1 1 8.583 8ZM11.25 8A0.75 0.75 0 1 1 12.75 8A0.75 0.75 0 1 1 11.25 8Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: ["M9.3 12.2A3.7 3.7 0 1 1 16.7 12.2A3.7 3.7 0 1 1 9.3 12.2Z"]),
        .init(key: "3", d: "M5.5 10.5C5.5 10.155 5.78 9.875 6.125 9.875L9.875 9.875C10.22 9.875 10.5 10.155 10.5 10.5L10.5 10.5C10.5 10.845 10.22 11.125 9.875 11.125L6.125 11.125C5.78 11.125 5.5 10.845 5.5 10.5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: ["M9.3 12.2A3.7 3.7 0 1 1 16.7 12.2A3.7 3.7 0 1 1 9.3 12.2Z"]),
        .init(key: "badge", d: "M13 10.2V14.2M11 12.2H15", secondaryTone: false, strokeWidth: CGFloat(1.6), clipPath: nil, cutoutPaths: []),
      ]
    case .sliders:
      return [
        .init(key: "0", d: "M1 4.5C1 4.086 1.336 3.75 1.75 3.75L14.25 3.75C14.664 3.75 15 4.086 15 4.5L15 4.5C15 4.914 14.664 5.25 14.25 5.25L1.75 5.25C1.336 5.25 1 4.914 1 4.5ZM1 11.5C1 11.086 1.336 10.75 1.75 10.75L14.25 10.75C14.664 10.75 15 11.086 15 11.5L15 11.5C15 11.914 14.664 12.25 14.25 12.25L1.75 12.25C1.336 12.25 1 11.914 1 11.5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M7 4.5A2.5 2.5 0 1 1 12 4.5A2.5 2.5 0 1 1 7 4.5Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M4 11.5A2.5 2.5 0 1 1 9 11.5A2.5 2.5 0 1 1 4 11.5Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .panelBottom:
      return [
        .init(key: "0", d: "M1 7.4C1 5.171 1 3.757 1.879 2.879C2.757 2 4.171 2 6.4 2L9.6 2C11.829 2 13.243 2 14.121 2.879C15 3.757 15 5.171 15 7.4L15 8.6C15 10.829 15 12.243 14.121 13.121C13.243 14 11.829 14 9.6 14L6.4 14C4.171 14 2.757 14 1.879 13.121C1 12.243 1 10.829 1 8.6Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M1 10.5L15 10.5L15 10.5C15 10.829 15 12.243 14.121 13.121C13.243 14 11.829 14 11.5 14L4.5 14C4.171 14 2.757 14 1.879 13.121C1 12.243 1 10.829 1 10.5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "a0", d: "M-4 -4H20V20H-4ZM6.5 1.875C4.178 1.875 2.706 1.875 1.79 2.79C0.875 3.706 0.875 5.178 0.875 7.5L0.875 8.5C0.875 10.822 0.875 12.294 1.79 13.21C2.706 14.125 4.178 14.125 6.5 14.125L9.5 14.125C11.822 14.125 13.294 14.125 14.21 13.21C15.125 12.294 15.125 10.822 15.125 8.5L15.125 7.5C15.125 5.178 15.125 3.706 14.21 2.79C13.294 1.875 11.822 1.875 9.5 1.875Z", secondaryTone: false, strokeWidth: nil, clipPath: "M0 0", cutoutPaths: []),
      ]
    case .help:
      return [
        .init(key: "0", d: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M6 6.375A2 2 0 0 1 10 6.375A1 1 0 0 1 9 7.375A1 1 0 0 0 8 8.375", secondaryTone: false, strokeWidth: CGFloat(1.5), clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M6.875 11.25A1.125 1.125 0 1 1 9.125 11.25A1.125 1.125 0 1 1 6.875 11.25Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .notes:
      return [
        .init(key: "0", d: "M2 4.6C2 3.114 2 2.172 2.586 1.586C3.172 1 4.114 1 5.6 1L10.4 1C11.886 1 12.828 1 13.414 1.586C14 2.172 14 3.114 14 4.6L14 11.4C14 12.886 14 13.828 13.414 14.414C12.828 15 11.886 15 10.4 15L5.6 15C4.114 15 3.172 15 2.586 14.414C2 13.828 2 12.886 2 11.4Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M5 5.875C5 5.53 5.28 5.25 5.625 5.25L10.375 5.25C10.72 5.25 11 5.53 11 5.875L11 5.875C11 6.22 10.72 6.5 10.375 6.5L5.625 6.5C5.28 6.5 5 6.22 5 5.875Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M5 8.5C5 8.155 5.28 7.875 5.625 7.875L10.375 7.875C10.72 7.875 11 8.155 11 8.5L11 8.5C11 8.845 10.72 9.125 10.375 9.125L5.625 9.125C5.28 9.125 5 8.845 5 8.5Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "3", d: "M5 11.125C5 10.78 5.28 10.5 5.625 10.5L7.875 10.5C8.22 10.5 8.5 10.78 8.5 11.125L8.5 11.125C8.5 11.47 8.22 11.75 7.875 11.75L5.625 11.75C5.28 11.75 5 11.47 5 11.125Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .shield:
      return [
        .init(key: "0", d: "M2 5.968L2 4.6C2 3.114 2 2.172 2.586 1.586C3.172 1 4.114 1 5.6 1L10.4 1C11.886 1 12.828 1 13.414 1.586C14 2.172 14 3.114 14 4.6L14 5.968A10 10 0 0 1 8.571 14.862A1.25 1.25 0 0 1 7.429 14.862A10 10 0 0 1 2 5.968Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M5.5 7.75L7.25 9.5L10.5 6.25", secondaryTone: false, strokeWidth: CGFloat(1.5), clipPath: nil, cutoutPaths: []),
      ]
    case .doc:
      return [
        .init(key: "0", d: "M2 4.6C2 3.114 2 2.172 2.586 1.586C3.172 1 4.114 1 5.6 1L10.4 1C11.886 1 12.828 1 13.414 1.586C14 2.172 14 3.114 14 4.6L14 11.4C14 12.886 14 13.828 13.414 14.414C12.828 15 11.886 15 10.4 15L5.6 15C4.114 15 3.172 15 2.586 14.414C2 13.828 2 12.886 2 11.4Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M6.75 6L4.75 8L6.75 10", secondaryTone: false, strokeWidth: CGFloat(1.5), clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M9.25 6L11.25 8L9.25 10", secondaryTone: false, strokeWidth: CGFloat(1.5), clipPath: nil, cutoutPaths: []),
      ]
    case .braces:
      return [
        .init(key: "0", d: "M2 6.5C2 4.643 2 3.464 2.732 2.732C3.464 2 4.643 2 6.5 2L9.5 2C11.357 2 12.536 2 13.268 2.732C14 3.464 14 4.643 14 6.5L14 9.5C14 11.357 14 12.536 13.268 13.268C12.536 14 11.357 14 9.5 14L6.5 14C4.643 14 3.464 14 2.732 13.268C2 12.536 2 11.357 2 9.5Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M6.75 4.75A1 1 0 0 0 5.75 5.75V7A1 1 0 0 1 4.75 8A1 1 0 0 1 5.75 9V10.25A1 1 0 0 0 6.75 11.25", secondaryTone: false, strokeWidth: CGFloat(1.25), clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M9.25 4.75A1 1 0 0 1 10.25 5.75V7A1 1 0 0 0 11.25 8A1 1 0 0 0 10.25 9V10.25A1 1 0 0 1 9.25 11.25", secondaryTone: false, strokeWidth: CGFloat(1.25), clipPath: nil, cutoutPaths: []),
      ]
    case .settings:
      return [
        .init(key: "0", d: "M2.75 8A5.25 5.25 0 1 1 13.25 8A5.25 5.25 0 1 1 2.75 8ZM12.2 8C12.2 7.493 12.2 7.139 12.42 6.92C12.639 6.7 12.993 6.7 13.5 6.7L13.7 6.7C14.207 6.7 14.561 6.7 14.78 6.92C15 7.139 15 7.493 15 8L15 8C15 8.507 15 8.861 14.78 9.08C14.561 9.3 14.207 9.3 13.7 9.3L13.5 9.3C12.993 9.3 12.639 9.3 12.42 9.08C12.2 8.861 12.2 8.507 12.2 8ZM10.97 10.97C11.329 10.611 11.578 10.361 11.889 10.361C12.2 10.361 12.45 10.611 12.808 10.97L12.95 11.111C13.308 11.47 13.558 11.72 13.558 12.031C13.558 12.341 13.308 12.591 12.95 12.95L12.95 12.95C12.591 13.308 12.341 13.558 12.031 13.558C11.72 13.558 11.47 13.308 11.111 12.95L10.97 12.808C10.611 12.45 10.361 12.2 10.361 11.889C10.361 11.578 10.611 11.329 10.97 10.97ZM8 12.2C8.507 12.2 8.861 12.2 9.08 12.42C9.3 12.639 9.3 12.993 9.3 13.5L9.3 13.7C9.3 14.207 9.3 14.561 9.08 14.78C8.861 15 8.507 15 8 15L8 15C7.493 15 7.139 15 6.92 14.78C6.7 14.561 6.7 14.207 6.7 13.7L6.7 13.5C6.7 12.993 6.7 12.639 6.92 12.42C7.139 12.2 7.493 12.2 8 12.2ZM5.03 10.97C5.389 11.329 5.639 11.578 5.639 11.889C5.639 12.2 5.389 12.45 5.03 12.808L4.889 12.95C4.53 13.308 4.28 13.558 3.969 13.558C3.659 13.558 3.409 13.308 3.05 12.95L3.05 12.95C2.692 12.591 2.442 12.341 2.442 12.031C2.442 11.72 2.692 11.47 3.05 11.111L3.192 10.97C3.55 10.611 3.8 10.361 4.111 10.361C4.422 10.361 4.671 10.611 5.03 10.97ZM3.8 8C3.8 8.507 3.8 8.861 3.58 9.08C3.361 9.3 3.007 9.3 2.5 9.3L2.3 9.3C1.793 9.3 1.439 9.3 1.22 9.08C1 8.861 1 8.507 1 8L1 8C1 7.493 1 7.139 1.22 6.92C1.439 6.7 1.793 6.7 2.3 6.7L2.5 6.7C3.007 6.7 3.361 6.7 3.58 6.92C3.8 7.139 3.8 7.493 3.8 8ZM5.03 5.03C4.671 5.389 4.422 5.639 4.111 5.639C3.8 5.639 3.55 5.389 3.192 5.03L3.05 4.889C2.692 4.53 2.442 4.28 2.442 3.969C2.442 3.659 2.692 3.409 3.05 3.05L3.05 3.05C3.409 2.692 3.659 2.442 3.969 2.442C4.28 2.442 4.53 2.692 4.889 3.05L5.03 3.192C5.389 3.55 5.639 3.8 5.639 4.111C5.639 4.422 5.389 4.671 5.03 5.03ZM8 3.8C7.493 3.8 7.139 3.8 6.92 3.58C6.7 3.361 6.7 3.007 6.7 2.5L6.7 2.3C6.7 1.793 6.7 1.439 6.92 1.22C7.139 1 7.493 1 8 1L8 1C8.507 1 8.861 1 9.08 1.22C9.3 1.439 9.3 1.793 9.3 2.3L9.3 2.5C9.3 3.007 9.3 3.361 9.08 3.58C8.861 3.8 8.507 3.8 8 3.8ZM10.97 5.03C10.611 4.671 10.361 4.422 10.361 4.111C10.361 3.8 10.611 3.55 10.97 3.192L11.111 3.05C11.47 2.692 11.72 2.442 12.031 2.442C12.341 2.442 12.591 2.692 12.95 3.05L12.95 3.05C13.308 3.409 13.558 3.659 13.558 3.969C13.558 4.28 13.308 4.53 12.95 4.889L12.808 5.03C12.45 5.389 12.2 5.639 11.889 5.639C11.578 5.639 11.329 5.389 10.97 5.03Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M5.75 8A2.25 2.25 0 1 1 10.25 8A2.25 2.25 0 1 1 5.75 8Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .refresh:
      return [
        .init(key: "0", d: "M13.909 9.042A6 6 0 1 1 12.243 3.757", secondaryTone: true, strokeWidth: CGFloat(2), clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M14.911 4.777C14.943 5.343 14.971 5.853 14.655 6.169C14.339 6.485 13.829 6.457 13.263 6.425L13.263 6.425C12.129 6.363 11.354 6.32 11.123 5.714C10.891 5.109 11.44 4.56 12.243 3.757L12.243 3.757C13.046 2.954 13.595 2.405 14.2 2.637C14.806 2.868 14.849 3.643 14.911 4.777Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .key:
      return [
        .init(key: "0", d: "M7.5 6.75L13.2 6.75C13.943 6.75 14.414 6.75 14.707 7.043C15 7.336 15 7.807 15 8.55L15 11.25C15 11.472 15 11.707 14.854 11.854C14.707 12 14.472 12 14.25 12L14.25 12C14.028 12 13.793 12 13.646 11.854C13.5 11.707 13.5 11.472 13.5 11.25L13.5 9.25L12.5 9.25L12.5 11.25C12.5 11.472 12.5 11.707 12.354 11.854C12.207 12 11.972 12 11.75 12L11.75 12C11.528 12 11.293 12 11.146 11.854C11 11.707 11 11.472 11 11.25L11 9.25L7.5 9.25Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M2.25 8A2.75 2.75 0 1 1 7.75 8A2.75 2.75 0 1 1 2.25 8Z", secondaryTone: true, strokeWidth: CGFloat(2.5), clipPath: nil, cutoutPaths: []),
      ]
    case .server:
      return [
        .init(key: "0", d: "M1 7.4C1 5.171 1 3.757 1.879 2.879C2.757 2 4.171 2 6.4 2L9.6 2C11.829 2 13.243 2 14.121 2.879C15 3.757 15 5.171 15 7.4L15 7.5L1 7.5Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M1 8.5L15 8.5L15 8.6C15 10.829 15 12.243 14.121 13.121C13.243 14 11.829 14 9.6 14L6.4 14C4.171 14 2.757 14 1.879 13.121C1 12.243 1 10.829 1 8.6Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M4 4.75C4 4.405 4.28 4.125 4.625 4.125L7.375 4.125C7.72 4.125 8 4.405 8 4.75L8 4.75C8 5.095 7.72 5.375 7.375 5.375L4.625 5.375C4.28 5.375 4 5.095 4 4.75ZM4 11.25C4 10.905 4.28 10.625 4.625 10.625L7.375 10.625C7.72 10.625 8 10.905 8 11.25L8 11.25C8 11.595 7.72 11.875 7.375 11.875L4.625 11.875C4.28 11.875 4 11.595 4 11.25Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "3", d: "M11.625 4.75A0.625 0.625 0 1 1 12.875 4.75A0.625 0.625 0 1 1 11.625 4.75ZM11.625 11.25A0.625 0.625 0 1 1 12.875 11.25A0.625 0.625 0 1 1 11.625 11.25Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .trash:
      return [
        .init(key: "0", d: "M2 3.25C2 3.134 2 2.851 2.176 2.676C2.351 2.5 2.634 2.5 2.75 2.5L6.5 2.5L6.5 2.08C6.5 1.634 6.5 1.351 6.676 1.176C6.851 1 7.134 1 7.58 1L8.42 1C8.866 1 9.149 1 9.324 1.176C9.5 1.351 9.5 1.634 9.5 2.08L9.5 2.5L13.25 2.5C13.366 2.5 13.649 2.5 13.824 2.676C14 2.851 14 3.134 14 3.25L14 3.25C14 3.366 14 3.649 13.824 3.824C13.649 4 13.366 4 13.25 4L2.75 4C2.634 4 2.351 4 2.176 3.824C2 3.649 2 3.366 2 3.25Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M3 6.8C3 6.057 3 5.586 3.293 5.293C3.586 5 4.057 5 4.8 5L11.2 5C11.943 5 12.414 5 12.707 5.293C13 5.586 13 6.057 13 6.8L13 10.5C13 12.357 13 13.536 12.268 14.268C11.536 15 10.357 15 8.5 15L7.5 15C5.643 15 4.464 15 3.732 14.268C3 13.536 3 12.357 3 10.5Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M6.25 8.125C6.25 7.78 6.53 7.5 6.875 7.5L6.875 7.5C7.22 7.5 7.5 7.78 7.5 8.125L7.5 11.875C7.5 12.22 7.22 12.5 6.875 12.5L6.875 12.5C6.53 12.5 6.25 12.22 6.25 11.875ZM8.75 8.125C8.75 7.78 9.03 7.5 9.375 7.5L9.375 7.5C9.72 7.5 10 7.78 10 8.125L10 11.875C10 12.22 9.72 12.5 9.375 12.5L9.375 12.5C9.03 12.5 8.75 12.22 8.75 11.875Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .check:
      return [
        .init(key: "0", d: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M5.25 7.75L7.25 9.75L10.75 6.25", secondaryTone: false, strokeWidth: CGFloat(1.5), clipPath: nil, cutoutPaths: []),
      ]
    case .alert:
      return [
        .init(key: "0", d: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M8 4.75V8.5", secondaryTone: false, strokeWidth: CGFloat(1.6), clipPath: nil, cutoutPaths: []),
        .init(key: "2", d: "M7.15 11.1A0.85 0.85 0 1 1 8.85 11.1A0.85 0.85 0 1 1 7.15 11.1Z", secondaryTone: false, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
      ]
    case .search:
      return [
        .init(key: "0", d: "M2 7A5 5 0 1 1 12 7A5 5 0 1 1 2 7Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M10.8 10.8L14 14", secondaryTone: false, strokeWidth: CGFloat(1.8), clipPath: nil, cutoutPaths: []),
      ]
    case .clock:
      return [
        .init(key: "0", d: "M1 8A7 7 0 1 1 15 8A7 7 0 1 1 1 8Z", secondaryTone: true, strokeWidth: nil, clipPath: nil, cutoutPaths: []),
        .init(key: "1", d: "M8 4.6V8L10.4 9.6", secondaryTone: false, strokeWidth: CGFloat(1.5), clipPath: nil, cutoutPaths: []),
      ]
    }
  }
}
