import Foundation
import SwiftUI
import UIKit

// MARK: - Nonisolated SVG Path Parser & Vector Shape (Swift 6 Strict Concurrency)

nonisolated enum SVGPathBuilder {
  private static let cacheLock = NSLock()
  nonisolated(unsafe) private static var pathCache: [String: CGPath] = [:]

  static func cgPath(from d: String) -> CGPath {
    cacheLock.lock()
    if let cached = pathCache[d] {
      cacheLock.unlock()
      return cached
    }
    cacheLock.unlock()

    let path = CGMutablePath()
    let tokens = tokenize(d)
    var index = 0
    var command: Character = "M"
    var current = CGPoint.zero
    var subpathStart = CGPoint.zero
    var lastCubicControl: CGPoint?
    var lastQuadControl: CGPoint?

    func hasNumber() -> Bool {
      index < tokens.count && !isCommand(tokens[index])
    }

    func nextFloat() -> CGFloat? {
      guard hasNumber(), let value = Double(tokens[index]) else { return nil }
      index += 1
      return CGFloat(value)
    }

    func nextFlag() -> Bool? {
      guard hasNumber() else { return nil }
      let token = tokens[index]
      index += 1
      return (Double(token) ?? 0) != 0
    }

    while index < tokens.count {
      if isCommand(tokens[index]) {
        command = tokens[index].first!
        index += 1
        if command == "Z" || command == "z" {
          path.closeSubpath()
          current = subpathStart
          lastCubicControl = nil
          lastQuadControl = nil
          continue
        }
      }

      switch command {
      case "M", "m":
        guard let x = nextFloat(), let y = nextFloat() else { break }
        let pt = command == "m" ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
        path.move(to: pt)
        current = pt
        subpathStart = pt
        lastCubicControl = nil
        lastQuadControl = nil
        command = command == "m" ? "l" : "L"

      case "L", "l":
        guard let x = nextFloat(), let y = nextFloat() else { break }
        let pt = command == "l" ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
        path.addLine(to: pt)
        current = pt
        lastCubicControl = nil
        lastQuadControl = nil

      case "H", "h":
        guard let x = nextFloat() else { break }
        let pt = CGPoint(x: command == "h" ? current.x + x : x, y: current.y)
        path.addLine(to: pt)
        current = pt
        lastCubicControl = nil
        lastQuadControl = nil

      case "V", "v":
        guard let y = nextFloat() else { break }
        let pt = CGPoint(x: current.x, y: command == "v" ? current.y + y : y)
        path.addLine(to: pt)
        current = pt
        lastCubicControl = nil
        lastQuadControl = nil

      case "C", "c":
        guard let x1 = nextFloat(), let y1 = nextFloat(),
              let x2 = nextFloat(), let y2 = nextFloat(),
              let x = nextFloat(), let y = nextFloat() else { break }
        let rel = command == "c"
        let c1 = rel ? CGPoint(x: current.x + x1, y: current.y + y1) : CGPoint(x: x1, y: y1)
        let c2 = rel ? CGPoint(x: current.x + x2, y: current.y + y2) : CGPoint(x: x2, y: y2)
        let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
        path.addCurve(to: end, control1: c1, control2: c2)
        current = end
        lastCubicControl = c2
        lastQuadControl = nil

      case "S", "s":
        guard let x2 = nextFloat(), let y2 = nextFloat(),
              let x = nextFloat(), let y = nextFloat() else { break }
        let rel = command == "s"
        let c1: CGPoint
        if let prev = lastCubicControl {
          c1 = CGPoint(x: 2 * current.x - prev.x, y: 2 * current.y - prev.y)
        } else {
          c1 = current
        }
        let c2 = rel ? CGPoint(x: current.x + x2, y: current.y + y2) : CGPoint(x: x2, y: y2)
        let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
        path.addCurve(to: end, control1: c1, control2: c2)
        current = end
        lastCubicControl = c2
        lastQuadControl = nil

      case "Q", "q":
        guard let x1 = nextFloat(), let y1 = nextFloat(),
              let x = nextFloat(), let y = nextFloat() else { break }
        let rel = command == "q"
        let c = rel ? CGPoint(x: current.x + x1, y: current.y + y1) : CGPoint(x: x1, y: y1)
        let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
        path.addQuadCurve(to: end, control: c)
        current = end
        lastQuadControl = c
        lastCubicControl = nil

      case "T", "t":
        guard let x = nextFloat(), let y = nextFloat() else { break }
        let rel = command == "t"
        let c: CGPoint
        if let prev = lastQuadControl {
          c = CGPoint(x: 2 * current.x - prev.x, y: 2 * current.y - prev.y)
        } else {
          c = current
        }
        let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
        path.addQuadCurve(to: end, control: c)
        current = end
        lastQuadControl = c
        lastCubicControl = nil

      case "A", "a":
        guard let rx = nextFloat(), let ry = nextFloat(),
              let xAxisRotation = nextFloat(),
              let largeArc = nextFlag(), let sweep = nextFlag(),
              let x = nextFloat(), let y = nextFloat() else { break }
        let rel = command == "a"
        let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
        addSVGArc(
          to: path,
          from: current,
          to: end,
          rx: rx,
          ry: ry,
          xAxisRotationDegrees: xAxisRotation,
          largeArc: largeArc,
          sweep: sweep
        )
        current = end
        lastCubicControl = nil
        lastQuadControl = nil

      default:
        index += 1
      }
    }
    let immutable: CGPath = path.copy() ?? path
    cacheLock.lock()
    pathCache[d] = immutable
    cacheLock.unlock()
    return immutable
  }

  private static func isCommand(_ s: String) -> Bool {
    guard s.count == 1, let ch = s.first else { return false }
    return ch.isLetter
  }

  /// Splits an SVG path `d` attribute into commands and numeric tokens (handles compact arc flags like `0 1 1` or `.5-.3`).
  private static func tokenize(_ d: String) -> [String] {
    var result: [String] = []
    var current = ""
    let chars = Array(d)
    var i = 0
    while i < chars.count {
      let c = chars[i]
      if c.isWhitespace || c == "," {
        if !current.isEmpty { result.append(current); current = "" }
        i += 1
      } else if c.isLetter && c != "e" && c != "E" {
        if !current.isEmpty { result.append(current); current = "" }
        result.append(String(c))
        i += 1
      } else if (c == "-" || c == "+") && !current.isEmpty && current.last != "e" && current.last != "E" {
        result.append(current)
        current = String(c)
        i += 1
      } else if c == "." && current.contains(".") {
        result.append(current)
        current = "."
        i += 1
      } else {
        current.append(c)
        i += 1
      }
    }
    if !current.isEmpty { result.append(current) }
    return result
  }

  /// W3C SVG 1.1 F.6.5/F.6.6 elliptical arc conversion to cubic Bézier segments.
  private static func addSVGArc(
    to path: CGMutablePath,
    from p0: CGPoint,
    to p1: CGPoint,
    rx rxIn: CGFloat,
    ry ryIn: CGFloat,
    xAxisRotationDegrees: CGFloat,
    largeArc: Bool,
    sweep: Bool
  ) {
    if p0 == p1 { return }
    var rx = abs(rxIn)
    var ry = abs(ryIn)
    if rx == 0 || ry == 0 {
      path.addLine(to: p1)
      return
    }

    let phi = xAxisRotationDegrees * .pi / 180.0
    let cosPhi = cos(phi)
    let sinPhi = sin(phi)

    let dx2 = (p0.x - p1.x) / 2.0
    let dy2 = (p0.y - p1.y) / 2.0
    let x1p = cosPhi * dx2 + sinPhi * dy2
    let y1p = -sinPhi * dx2 + cosPhi * dy2

    let rx2 = rx * rx
    let ry2 = ry * ry
    let x1p2 = x1p * x1p
    let y1p2 = y1p * y1p

    let lambda = x1p2 / rx2 + y1p2 / ry2
    if lambda > 1.0 {
      let scale = sqrt(lambda)
      rx *= scale
      ry *= scale
    }

    let rxSq = rx * rx
    let rySq = ry * ry
    let num = max(0, rxSq * rySq - rxSq * y1p2 - rySq * x1p2)
    let den = rxSq * y1p2 + rySq * x1p2
    let factor = den == 0 ? 0 : sqrt(num / den) * (largeArc == sweep ? -1.0 : 1.0)
    let cxp = factor * (rx * y1p / ry)
    let cyp = factor * (-ry * x1p / rx)

    let cx = cosPhi * cxp - sinPhi * cyp + (p0.x + p1.x) / 2.0
    let cy = sinPhi * cxp + cosPhi * cyp + (p0.y + p1.y) / 2.0

    func angle(ux: CGFloat, uy: CGFloat, vx: CGFloat, vy: CGFloat) -> CGFloat {
      let dot = ux * vx + uy * vy
      let len = sqrt((ux * ux + uy * uy) * (vx * vx + vy * vy))
      guard len > 0 else { return 0 }
      let ratio = max(-1.0, min(1.0, dot / len))
      let sign: CGFloat = (ux * vy - uy * vx) < 0 ? -1.0 : 1.0
      return sign * acos(ratio)
    }

    let vx1 = (x1p - cxp) / rx
    let vy1 = (y1p - cyp) / ry
    let vx2 = (-x1p - cxp) / rx
    let vy2 = (-y1p - cyp) / ry

    let theta1 = angle(ux: 1, uy: 0, vx: vx1, vy: vy1)
    var dTheta = angle(ux: vx1, uy: vy1, vx: vx2, vy: vy2)
    if !sweep && dTheta > 0 { dTheta -= 2 * .pi }
    if sweep && dTheta < 0 { dTheta += 2 * .pi }

    let segments = max(1, Int(ceil(abs(dTheta) / (.pi / 2.0))))
    let delta = dTheta / CGFloat(segments)

    for s in 0..<segments {
      let t1 = theta1 + CGFloat(s) * delta
      let t2 = t1 + delta
      let alpha = (4.0 / 3.0) * tan((t2 - t1) / 4.0)

      let cosT1 = cos(t1), sinT1 = sin(t1)
      let cosT2 = cos(t2), sinT2 = sin(t2)

      let p1x = cosT1 - alpha * sinT1
      let p1y = sinT1 + alpha * cosT1
      let p2x = cosT2 + alpha * sinT2
      let p2y = sinT2 - alpha * cosT2

      func mapPoint(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
        let sx = rx * x
        let sy = ry * y
        return CGPoint(
          x: cosPhi * sx - sinPhi * sy + cx,
          y: sinPhi * sx + cosPhi * sy + cy
        )
      }

      let cp1 = mapPoint(p1x, p1y)
      let cp2 = mapPoint(p2x, p2y)
      let end = s == segments - 1 ? p1 : mapPoint(cosT2, sinT2)
      path.addCurve(to: end, control1: cp1, control2: cp2)
    }
  }
}

nonisolated struct KubaiSVGShape: Shape, Sendable {
  let geometry: KubaiVectorLayer.Geometry
  let viewBoxSize: CGFloat
  let geomScaleX: CGFloat
  let geomScaleY: CGFloat
  let geomOriginX: CGFloat
  let geomOriginY: CGFloat

  init(pathData: String, viewBoxSize: CGFloat) {
    self.geometry = .svgPath(pathData)
    self.viewBoxSize = viewBoxSize
    self.geomScaleX = 1.0
    self.geomScaleY = 1.0
    self.geomOriginX = viewBoxSize / 2.0
    self.geomOriginY = viewBoxSize / 2.0
  }

  init(
    geometry: KubaiVectorLayer.Geometry,
    viewBoxSize: CGFloat,
    geomScaleX: CGFloat = 1.0,
    geomScaleY: CGFloat = 1.0,
    geomOriginX: CGFloat? = nil,
    geomOriginY: CGFloat? = nil
  ) {
    self.geometry = geometry
    self.viewBoxSize = viewBoxSize
    self.geomScaleX = geomScaleX
    self.geomScaleY = geomScaleY
    self.geomOriginX = geomOriginX ?? (viewBoxSize / 2.0)
    self.geomOriginY = geomOriginY ?? (viewBoxSize / 2.0)
  }

  func path(in rect: CGRect) -> Path {
    guard rect.width > 0, rect.height > 0, viewBoxSize > 0 else {
      return Path()
    }
    let scale = min(rect.width, rect.height) / viewBoxSize
    let xOffset = rect.minX + (rect.width - viewBoxSize * scale) / 2.0
    let yOffset = rect.minY + (rect.height - viewBoxSize * scale) / 2.0
    let hasGeomScale = abs(geomScaleX - 1.0) > 1e-4 || abs(geomScaleY - 1.0) > 1e-4

    switch geometry {
    case .ellipse(let cx, let cy, let rx, let ry):
      if !hasGeomScale {
        let ellipseRect = CGRect(
          x: xOffset + (cx - rx) * scale,
          y: yOffset + (cy - ry) * scale,
          width: (rx * 2.0) * scale,
          height: (ry * 2.0) * scale
        )
        return Path(ellipseIn: ellipseRect)
      }
      let safeGX: CGFloat = abs(geomScaleX) < 0.002 ? (geomScaleX < 0 ? -0.002 : 0.002) : geomScaleX
      let safeGY: CGFloat = abs(geomScaleY) < 0.002 ? (geomScaleY < 0 ? -0.002 : 0.002) : geomScaleY
      let scaledCX = geomOriginX + (cx - geomOriginX) * safeGX
      let scaledCY = geomOriginY + (cy - geomOriginY) * safeGY
      let scaledRX = abs(rx * safeGX)
      let scaledRY = abs(ry * safeGY)
      let ellipseRect = CGRect(
        x: xOffset + (scaledCX - scaledRX) * scale,
        y: yOffset + (scaledCY - scaledRY) * scale,
        width: (scaledRX * 2.0) * scale,
        height: (scaledRY * 2.0) * scale
      )
      return Path(ellipseIn: ellipseRect)

    case .svgPath(let d):
      let raw = SVGPathBuilder.cgPath(from: d)
      var transform = CGAffineTransform(translationX: xOffset, y: yOffset)
        .scaledBy(x: scale, y: scale)
      if hasGeomScale {
        let safeGX: CGFloat = abs(geomScaleX) < 0.002 ? (geomScaleX < 0 ? -0.002 : 0.002) : geomScaleX
        let safeGY: CGFloat = abs(geomScaleY) < 0.002 ? (geomScaleY < 0 ? -0.002 : 0.002) : geomScaleY
        transform = transform
          .translatedBy(x: geomOriginX, y: geomOriginY)
          .scaledBy(x: safeGX, y: safeGY)
          .translatedBy(x: -geomOriginX, y: -geomOriginY)
      }
      if let scaled = raw.copy(using: &transform) {
        return Path(scaled)
      }
      return Path()
    }
  }
}

// MARK: - Kubai Line Icon Layer Model & Catalog (24×24 ViewBox)

nonisolated enum KubaiLineName: String, CaseIterable, Sendable {
  case chart
  case clock
  case book
  case sparkles
  case sparkle
  case sliders
  case grid
  case translate
  case mic
  case keyboard
  case keyboardPlus
  case globe
  case refresh
  case copy
  case checkCircle
  case search
  case leaf
  case brush
  case person
  case userCheck
  case help
  case notes
  case shield
  case doc
  case braces
  case waveform
  case cpu
  case tap
  case speaker
  case pip
  case updown
  case panels
  case play
  case stop
  case share
  case wand
  case trash
  case pencil
  case gear
  case alert
  case undo
  case info
  case calendar
  case listCheck
  case extLink
  case more
  case plus
  case xmark
  case check
  case chevL
  case chevR
  case chevD
  case chevU
  case cloud
  case cloudUpload
  case lock
  case unlock
  case key
  case server
  case eye
  case eyeSlash

  static func fromLegacySymbol(_ symbol: String) -> KubaiLineName {
    switch symbol {
    case "clock", "clock.arrow.circlepath": return .clock
    case "magnifyingglass": return .search
    case "book.closed": return .book
    case "sparkles": return .sparkles
    case "square.grid.2x2": return .grid
    case "character.bubble": return .translate
    case "text.bubble": return .notes
    case "doc.plaintext": return .doc
    case "plus": return .plus
    case "checkmark": return .check
    case "xmark": return .xmark
    case "trash": return .trash
    case "pencil": return .pencil
    case "ellipsis": return .more
    default: return .info
    }
  }
}

nonisolated struct KubaiVectorLayer: Sendable {
  enum Geometry: Sendable {
    case svgPath(String)
    case ellipse(cx: CGFloat, cy: CGFloat, rx: CGFloat, ry: CGFloat)

    var cgPath: CGPath {
      switch self {
      case .svgPath(let d):
        return SVGPathBuilder.cgPath(from: d)
      case .ellipse(let cx, let cy, let rx, let ry):
        return CGPath(
          ellipseIn: CGRect(x: cx - rx, y: cy - ry, width: rx * 2.0, height: ry * 2.0),
          transform: nil
        )
      }
    }
  }

  enum Style: Sendable {
    case stroke(widthFactor: CGFloat = 1.0)
    case fill
    case secondaryFill
    case secondaryStroke(widthFactor: CGFloat = 1.0)
  }

  let layerID: String
  let geometry: Geometry
  let style: Style
  let restOpacity: Double
  let clipPathData: String?

  init(
    id layerID: String = "",
    pathData: String,
    style: Style,
    restOpacity: Double = 1.0,
    clipPathData: String? = nil
  ) {
    self.layerID = layerID
    self.geometry = .svgPath(pathData)
    self.style = style
    self.restOpacity = restOpacity
    self.clipPathData = clipPathData
  }

  init(
    id layerID: String = "",
    circleCx cx: CGFloat,
    cy: CGFloat,
    r: CGFloat,
    style: Style,
    restOpacity: Double = 1.0,
    clipPathData: String? = nil
  ) {
    self.layerID = layerID
    self.geometry = .ellipse(cx: cx, cy: cy, rx: r, ry: r)
    self.style = style
    self.restOpacity = restOpacity
    self.clipPathData = clipPathData
  }

  init(
    id layerID: String = "",
    ellipseCx cx: CGFloat,
    cy: CGFloat,
    rx: CGFloat,
    ry: CGFloat,
    style: Style,
    restOpacity: Double = 1.0,
    clipPathData: String? = nil
  ) {
    self.layerID = layerID
    self.geometry = .ellipse(cx: cx, cy: cy, rx: rx, ry: ry)
    self.style = style
    self.restOpacity = restOpacity
    self.clipPathData = clipPathData
  }
}

private struct KeyedKubaiLayer: Identifiable {
  let id: String
  let offset: Int
  let layer: KubaiVectorLayer
}

// MARK: - Per-Layer Vector Animation Pose & Engines (KubaiEngine + KubaiDuotoneEngine)

nonisolated struct KubaiLayerPose: Sendable {
  var x: Double = 0
  var y: Double = 0
  var r: Double = 0
  var s: Double = 1
  var sx: Double = 1
  var sy: Double = 1
  var gx: Double = 1
  var gy: Double = 1
  var a: Double? = nil
  var w: Double? = nil
  var originX: Double? = nil
  var originY: Double? = nil

  static let identity = KubaiLayerPose()

  func combined(with other: KubaiLayerPose) -> KubaiLayerPose {
    KubaiLayerPose(
      x: x + other.x,
      y: y + other.y,
      r: r + other.r,
      s: s * other.s,
      sx: sx * other.sx,
      sy: sy * other.sy,
      gx: gx * other.gx,
      gy: gy * other.gy,
      a: a == nil ? other.a : (other.a == nil ? a : a! * other.a!),
      w: w == nil ? other.w : (other.w == nil ? w : min(w!, other.w!)),
      originX: other.originX ?? originX,
      originY: other.originY ?? originY
    )
  }
}

private struct KubaiPoseModifier: ViewModifier {
  let pose: KubaiLayerPose
  let viewBoxSize: Double
  let renderSize: CGFloat

  func body(content: Content) -> some View {
    let rawSX = pose.s * pose.sx
    let rawSY = pose.s * pose.sy
    let safeSX: CGFloat = abs(rawSX) < 0.001 ? (rawSX < 0 ? -0.001 : 0.001) : CGFloat(rawSX)
    let safeSY: CGFloat = abs(rawSY) < 0.001 ? (rawSY < 0 ? -0.001 : 0.001) : CGFloat(rawSY)
    let collapsedOpacity: Double = (abs(rawSX) < 0.005 || abs(rawSY) < 0.005) ? 0.0 : 1.0
    let ox = pose.originX ?? (viewBoxSize / 2.0)
    let oy = pose.originY ?? (viewBoxSize / 2.0)
    let anchor = UnitPoint(x: ox / viewBoxSize, y: oy / viewBoxSize)
    let unitScale = renderSize / CGFloat(viewBoxSize)

    content
      .opacity(collapsedOpacity)
      .scaleEffect(x: safeSX, y: safeSY, anchor: anchor)
      .rotationEffect(.degrees(pose.r), anchor: anchor)
      .offset(x: CGFloat(pose.x) * unitScale, y: CGFloat(pose.y) * unitScale)
  }
}

nonisolated struct KubaiLineEffect: Sendable {
  enum Kind: Sendable {
    case bounce(amp: Double = 1.6, dirDown: Bool = false, stagger: Double = 90)
    case beat(amp: Double = 0.12)
    case wiggle(deg: Double = 10, hz: Double = 3.0, delay: Double = 0)
    case shake(x: Double = 0.7, ms: Double = 520)
    case rotate(deg: Double = 360, dip: Double? = nil)
    case orbit(radius: Double = 0.9, turns: Double = 1)
    case draw(stagger: Double = 150)
    case variable(iterative: Bool = true, step: Double = 160)
    case keys(
      x: [Double]? = nil,
      y: [Double]? = nil,
      r: [Double]? = nil,
      s: [Double]? = nil,
      sx: [Double]? = nil,
      sy: [Double]? = nil,
      gx: [Double]? = nil,
      gy: [Double]? = nil,
      a: [Double]? = nil,
      ms: Double? = nil,
      stagger: Double = 70,
      ghost: Bool = false
    )
    case turn(at: [Double], step: Double, ms: Double = 1100, edgeLo: Double = 70, edgeHi: Double = 90)
    case leaf(ms: Double = 560, stagger: Double = 200)
  }

  let kind: Kind
  let groups: [[String]]
  let by: Bool
  let originX: Double
  let originY: Double

  init(
    _ kind: Kind,
    on layers: [String]? = nil,
    by: Bool = false,
    origin: (Double, Double) = (12, 12)
  ) {
    self.kind = kind
    self.by = by
    self.originX = origin.0
    self.originY = origin.1
    if let layers, !layers.isEmpty {
      let splitPerLayer: Bool
      switch kind {
      case .draw, .variable, .turn, .leaf:
        splitPerLayer = true
      default:
        splitPerLayer = by
      }
      self.groups = splitPerLayer ? layers.map { [$0] } : [layers]
    } else {
      self.groups = [["all"]]
    }
  }
}

nonisolated enum KubaiLineAnimationEngine {
  private static let twoPi = Double.pi * 2.0
  private static let keysStepMs = 150.0
  private static let keysSettleSec = 0.42

  private static func clamp(_ t: Double, _ lo: Double = 0.0, _ hi: Double = 1.0) -> Double {
    min(hi, max(lo, t))
  }

  /// Normalized underdamped sine impulse `J(t, freq, zeta)` peaking at 1.0.
  private static func springJ(_ t: Double, freq: Double = 1.8, zeta: Double = 0.42) -> Double {
    guard t > 0 else { return 0 }
    let w = twoPi * freq
    let wd = w * sqrt(1.0 - zeta * zeta)
    let tPeak = atan(wd / (zeta * w)) / wd
    let peak = exp(-zeta * w * tPeak) * sin(wd * tPeak)
    guard peak != 0 else { return 0 }
    return exp(-zeta * w * t) * sin(wd * t) / peak
  }

  /// Underdamped spring decay `K(t, freq, zeta)` from 1 -> 0.
  private static func springK(_ t: Double, freq: Double = 2.2, zeta: Double = 0.55) -> Double {
    guard t > 0 else { return 1 }
    let w = twoPi * freq
    let wd = w * sqrt(1.0 - zeta * zeta)
    return exp(-zeta * w * t) * (cos(wd * t) + (zeta * w / wd) * sin(wd * t))
  }

  /// Ease-out cubic `D(t)`.
  private static func easeD(_ t: Double) -> Double {
    let c = clamp(t)
    return 1.0 - pow(1.0 - c, 3.0)
  }

  /// Ease-in-out cubic `z(t)`.
  private static func easeZ(_ t: Double) -> Double {
    let c = clamp(t)
    return c < 0.5 ? 4.0 * c * c * c : 1.0 - pow(-2.0 * c + 2.0, 3.0) / 2.0
  }

  private static func effectDuration(_ fx: KubaiLineEffect) -> Double {
    let groupCount = fx.groups.count
    switch fx.kind {
    case .bounce(_, _, let stagger):
      return 720.0 + (fx.by ? Double(max(0, groupCount - 1)) * stagger : 0.0)
    case .beat:
      return 760.0
    case .wiggle(_, _, let delay):
      return 1000.0 + delay
    case .shake(_, let ms):
      return ms
    case .rotate(let deg, _):
      return abs(deg) >= 180.0 ? 1050.0 : 820.0
    case .orbit(_, let turns):
      return 700.0 * turns
    case .draw(let stagger):
      return 380.0 + Double(max(0, groupCount - 1)) * stagger + 40.0
    case .variable(_, let step):
      return 120.0 + Double(groupCount) * step + 460.0
    case .keys(let x, let y, let r, let s, let sx, let sy, let gx, let gy, let a, let ms, let stagger, _):
      let maxLen = max(
        1,
        [x, y, r, s, sx, sy, gx, gy, a].compactMap { $0?.count }.max() ?? 1
      )
      let lDur = ms ?? (190.0 + Double(maxLen - 1) * keysStepMs)
      let staggerTail = fx.by ? Double(max(0, groupCount - 1)) * stagger : 0.0
      return lDur + keysSettleSec * 1000.0 + staggerTail
    case .turn(_, _, let ms, _, _):
      return ms
    case .leaf(let ms, let stagger):
      return ms + Double(max(0, groupCount - 1)) * stagger
    }
  }

  private static func evalKeyTrack(
    _ frames: [Double],
    restValue: Double,
    startValue: Double,
    isAlpha: Bool,
    elapsedMs: Double,
    activeMs: Double
  ) -> Double {
    guard let last = frames.last else { return restValue }
    if elapsedMs <= 0 { return startValue }
    if elapsedMs < activeMs {
      let h = [startValue] + frames
      let stepW = activeMs / Double(frames.count)
      func signDelta(_ idx: Int) -> Int {
        let diff = h[idx + 1] - h[idx]
        if diff > 1e-9 { return 1 }
        if diff < -1e-9 { return -1 }
        return 0
      }
      var p = min(frames.count - 1, max(0, Int(floor(elapsedMs / stepW))))
      var q = p + 1
      let dir = signDelta(p)
      if dir != 0 {
        while p > 0 && signDelta(p - 1) == dir { p -= 1 }
        while q < frames.count && signDelta(q) == dir { q += 1 }
      }
      let span = Double(q - p) * stepW
      let v = span > 0 ? (elapsedMs - Double(p) * stepW) / span : 1.0
      let eased = p == 0 ? easeD(v) : easeZ(v)
      return h[p] + (h[q] - h[p]) * eased
    } else {
      if isAlpha {
        return last + (startValue - last) * easeD((elapsedMs - activeMs) / (keysSettleSec * 600.0))
      }
      return restValue + (last - restValue) * springK((elapsedMs - activeMs) / 1000.0)
    }
  }

  private static func evalEffect(_ fx: KubaiLineEffect, at elapsedMs: Double, groupIndex: Int, groupCount: Int) -> KubaiLayerPose {
    var pose = KubaiLayerPose()
    pose.originX = fx.originX
    pose.originY = fx.originY

    switch fx.kind {
    case .bounce(let amp, let dirDown, let stagger):
      let s = (elapsedMs - (fx.by ? Double(groupIndex) * stagger : 0.0)) / 1000.0
      let r = springJ(s - 0.07, freq: 1.9, zeta: 0.45)
      let squash = (s > 0 && s < 0.07) ? sin(Double.pi * s / 0.07) : 0.0
      let stretch = springJ(s - 0.07, freq: 3.8, zeta: 0.5)
      pose.y = dirDown ? amp * r : -amp * max(r, -0.35)
      pose.sy = 1.0 - 0.07 * squash + 0.03 * max(stretch, -0.6)
      pose.sx = 1.0 + 0.04 * squash

    case .beat(let amp):
      func pulse(_ offsetMs: Double) -> Double {
        let r = (elapsedMs - offsetMs) / 200.0
        guard r > 0 && r < 1 else { return 0 }
        let v = sin(Double.pi * r)
        return v * v
      }
      let tail = springJ((elapsedMs - 420.0) / 1000.0, freq: 3.0, zeta: 0.5)
      pose.s = 1.0 + amp * pulse(0) + amp * 0.7 * pulse(240.0) + 0.015 * max(0.0, tail)

    case .wiggle(let deg, let hz, let delay):
      let n = (elapsedMs - delay) / 1000.0
      if n > 0 {
        let env = exp(-n * 3.6) * clamp(n / 0.05)
        pose.r = deg * env * sin(twoPi * hz * n)
      }

    case .shake(let ampX, let ms):
      let s = elapsedMs / ms
      pose.x = ampX * sin(twoPi * 7.0 * s) * sin(Double.pi * clamp(s))

    case .rotate(let deg, let dip):
      let n = elapsedMs / 1000.0
      let isLarge = abs(deg) >= 180.0
      let total = isLarge ? 1050.0 : 820.0
      pose.r = deg * (1.0 - springK(n, freq: isLarge ? 1.25 : 1.9, zeta: isLarge ? 0.62 : 0.5))
      if let dip {
        pose.s = 1.0 - dip * clamp(elapsedMs / 50.0) * clamp((total - elapsedMs) / 260.0)
      }

    case .orbit(let radius, let turns):
      let total = 700.0 * turns
      let ang = twoPi * turns * easeZ(elapsedMs / total)
      pose.x = radius * sin(ang)
      pose.y = radius * (cos(ang) - 1.0) * 0.9

    case .draw(let stagger):
      let s = (elapsedMs - Double(groupIndex) * stagger) / 380.0
      pose.w = easeD(s)

    case .variable(let iterative, let step):
      let total = 120.0 + Double(groupCount) * step + 460.0
      let l = elapsedMs.truncatingRemainder(dividingBy: total)
      let baseAlpha = 0.25
      func ramp(_ y: Double) -> Double { clamp(y / 120.0) }
      if l < 120.0 {
        pose.a = 1.0 - (1.0 - baseAlpha) * ramp(l)
      } else {
        let d = l - 120.0 - Double(groupIndex) * step
        if !iterative {
          pose.a = d < 0 ? baseAlpha : baseAlpha + (1.0 - baseAlpha) * ramp(d)
        } else {
          let wave = d < 0 ? 0.0 : (d < step * 1.5 ? ramp(d) : 1.0 - ramp(d - step * 1.5))
          let restoreAt = total - 140.0
          pose.a = baseAlpha + (1.0 - baseAlpha) * max(wave, l > restoreAt ? ramp(l - restoreAt) : 0.0)
        }
      }

    case .keys(let x, let y, let r, let s, let sx, let sy, let gx, let gy, let a, let ms, let stagger, let ghost):
      let maxLen = max(
        1,
        [x, y, r, s, sx, sy, gx, gy, a].compactMap { $0?.count }.max() ?? 1
      )
      let localMs = elapsedMs - (fx.by ? Double(groupIndex) * stagger : 0.0)
      let activeMs = ms ?? (190.0 + Double(maxLen - 1) * keysStepMs)
      if let x { pose.x = evalKeyTrack(x, restValue: 0, startValue: 0, isAlpha: false, elapsedMs: localMs, activeMs: activeMs) }
      if let y { pose.y = evalKeyTrack(y, restValue: 0, startValue: 0, isAlpha: false, elapsedMs: localMs, activeMs: activeMs) }
      if let r { pose.r = evalKeyTrack(r, restValue: 0, startValue: 0, isAlpha: false, elapsedMs: localMs, activeMs: activeMs) }
      if let s { pose.s = evalKeyTrack(s, restValue: 1, startValue: 1, isAlpha: false, elapsedMs: localMs, activeMs: activeMs) }
      if let sx { pose.sx = evalKeyTrack(sx, restValue: 1, startValue: 1, isAlpha: false, elapsedMs: localMs, activeMs: activeMs) }
      if let sy { pose.sy = evalKeyTrack(sy, restValue: 1, startValue: 1, isAlpha: false, elapsedMs: localMs, activeMs: activeMs) }
      if let gx { pose.gx = evalKeyTrack(gx, restValue: 1, startValue: 1, isAlpha: false, elapsedMs: localMs, activeMs: activeMs) }
      if let gy { pose.gy = evalKeyTrack(gy, restValue: 1, startValue: 1, isAlpha: false, elapsedMs: localMs, activeMs: activeMs) }
      if let a {
        let startA = ghost ? 0.0 : 1.0
        pose.a = evalKeyTrack(a, restValue: 1, startValue: startA, isAlpha: true, elapsedMs: localMs, activeMs: activeMs)
      }

    case .turn(let at, let step, let ms, let edgeLo, let edgeHi):
      guard groupIndex < at.count else { break }
      let rad = Double.pi / 180.0
      let r0 = at[groupIndex]
      let l = r0 + step * (elapsedMs.truncatingRemainder(dividingBy: ms) / ms)
      let wrapped = (l + 540.0).truncatingRemainder(dividingBy: 360.0)
      let norm = wrapped < 0 ? wrapped + 360.0 : wrapped
      let dist = abs(norm - 180.0)
      let denom = sin(r0 * rad)
      pose.gx = abs(denom) > 1e-6 ? sin(l * rad) / denom : 1.0
      pose.a = 1.0 - clamp((dist - edgeLo) / (edgeHi - edgeLo))

    case .leaf(let ms, let stagger):
      let s = (elapsedMs - Double(groupIndex) * stagger) / ms
      if s <= 0 || s >= 1 {
        pose.a = 0.0
      } else {
        pose.gx = cos(Double.pi * easeZ(s))
        pose.a = 1.0
      }
    }

    return pose
  }

  static func effects(for name: KubaiLineName) -> [KubaiLineEffect] {
    switch name {
    case .chart:
      return [.init(.keys(sy: [0.15, 1.06], stagger: 70), on: ["b0", "b1", "b2"], by: true, origin: (12, 18.5))]
    case .clock:
      return [
        .init(.rotate(deg: -360), on: ["min", "hour"], origin: (12, 12.375)),
        .init(.keys(r: [-25], s: [0.94]), on: ["arc", "head"], origin: (12.25, 12.375)),
      ]
    case .book:
      return [.init(.leaf(ms: 560, stagger: 220), on: ["leaf1", "leaf2"], origin: (12, 12))]
    case .sparkles:
      return [
        .init(.keys(s: [0.82, 1.05]), on: ["big"], origin: (11, 13)),
        .init(.keys(s: [1.3, 0.6], ms: 380), on: ["small"], origin: (19, 5)),
      ]
    case .sparkle:
      return [
        .init(.rotate(deg: 90), origin: (12, 12)),
        .init(.keys(s: [0.82, 1.06]), origin: (12, 12)),
      ]
    case .sliders:
      return [
        .init(.keys(x: [-7.7, -7.7, 0]), on: ["k1"], origin: (16, 7)),
        .init(.keys(x: [7.7, 7.7, 0]), on: ["k2"], origin: (8, 17)),
      ]
    case .grid:
      return [.init(.keys(s: [0.86, 1.03], stagger: 70), on: ["t0", "t1", "t2", "t3"], by: true, origin: (12, 12))]
    case .translate:
      return [.init(.draw(stagger: 110), on: ["dot", "bar", "pie", "na", "A"])]
    case .mic:
      return [.init(.keys(a: [1, 1, 1], stagger: 120, ghost: true), on: ["g1", "g2"], by: true)]
    case .keyboard:
      return [.init(.variable(iterative: true, step: 120), on: ["k0", "k1", "k2", "k3", "space"])]
    case .keyboardPlus:
      return [.init(.rotate(deg: 90), on: ["badge"], origin: (18, 16))]
    case .globe:
      return [.init(.turn(at: [-30.74, 30.74, -92.22], step: 61.48, ms: 900, edgeLo: 66, edgeHi: 90), on: ["west", "east", "back"], origin: (12, 12))]
    case .refresh:
      return [.init(.rotate(deg: 360, dip: 0.07), origin: (12, 12))]
    case .copy:
      return [
        .init(.keys(x: [1], y: [1]), on: ["front"]),
        .init(.keys(x: [-0.9], y: [-0.9]), on: ["back"]),
      ]
    case .checkCircle:
      return [.init(.draw(), on: ["check"])]
    case .search:
      return [.init(.orbit(radius: 0.9, turns: 1))]
    case .leaf:
      return [.init(.wiggle(deg: 7, hz: 2.4), origin: (4, 20))]
    case .brush:
      return [.init(.rotate(deg: 360), origin: (12, 12))]
    case .person:
      return [.init(.bounce(amp: 1.1), on: ["head"], origin: (12, 12.5))]
    case .userCheck:
      return [.init(.draw(), on: ["badge"])]
    case .help:
      return [.init(.wiggle(deg: 12, hz: 2.4), on: ["hook", "dot"], origin: (12, 17))]
    case .notes:
      return [.init(.draw(), on: ["l1", "l2", "l3"])]
    case .shield:
      return [.init(.draw(), on: ["check"])]
    case .doc:
      return [
        .init(.keys(x: [-0.8, 0.2]), on: ["lt"]),
        .init(.keys(x: [0.8, -0.2]), on: ["gt"]),
      ]
    case .braces:
      return [
        .init(.keys(x: [-1.2, 0.2], ms: 300), on: ["left"]),
        .init(.keys(x: [1.2, -0.2], ms: 300), on: ["right"]),
      ]
    case .waveform:
      return [.init(.keys(sy: [0.7, 1.06], ms: 420), origin: (12, 12))]
    case .cpu:
      return [.init(.beat(amp: 0.16), on: ["core"], origin: (12, 12))]
    case .tap:
      return [
        .init(.shake(x: 0.7, ms: 520), on: ["phone", "island"]),
        .init(.keys(a: [0.2, 1, 0.2, 1], ms: 520), on: ["v1", "v2"]),
      ]
    case .speaker:
      return [.init(.variable(iterative: true), on: ["w1"])]
    case .pip:
      return [.init(.keys(s: [0.6, 1.06], ms: 380), on: ["pip"], origin: (18, 16))]
    case .updown:
      return [
        .init(.keys(y: [-1.4, 0.3]), on: ["a1"]),
        .init(.keys(y: [1.4, -0.3]), on: ["a2"]),
      ]
    case .panels:
      return [.init(.keys(y: [2, -0.3]), on: ["h"])]
    case .play:
      return [.init(.keys(x: [1.2], ms: 420))]
    case .stop:
      return [.init(.keys(s: [0.84], ms: 240), on: ["sq"], origin: (12, 12))]
    case .share:
      return [.init(.keys(y: [-1.3, 0.3]), on: ["arrow"])]
    case .wand:
      return [
        .init(.wiggle(deg: 5, hz: 2.6), on: ["stick"], origin: (3.3, 20.7)),
        .init(.keys(s: [0.55, 1.1, 1, 1], ms: 640), on: ["s1"], origin: (7, 7)),
        .init(.keys(s: [1, 0.55, 1.1, 1], ms: 640), on: ["s2"], origin: (17.5, 17.5)),
      ]
    case .trash:
      return [.init(.keys(y: [-1.6, -1.3], r: [-12, -10]), on: ["lid"], origin: (19.5, 6.1))]
    case .pencil:
      return [.init(.orbit(radius: 0.8, turns: 2))]
    case .gear:
      return [.init(.rotate(deg: 90), origin: (12, 12))]
    case .alert:
      return [.init(.shake(x: 0.8), on: ["stem", "dot"])]
    case .undo:
      return [.init(.keys(x: [-1.4, 0.25]))]
    case .info:
      return [.init(.bounce(amp: 1.1), on: ["dot", "stem"], by: true, origin: (12, 17.5))]
    case .calendar:
      return [.init(.draw(), on: ["r1", "r2"])]
    case .listCheck:
      return [.init(.draw(stagger: 220), on: ["c1", "c2"])]
    case .extLink:
      return [.init(.keys(x: [1.2, -0.2], y: [-1.2, 0.2]), on: ["arrow"])]
    case .more:
      return [.init(.variable(iterative: true), on: ["d0", "d1", "d2"])]
    case .plus:
      return [.init(.rotate(deg: 90), on: ["plus"], origin: (12, 12))]
    case .xmark:
      return [.init(.rotate(deg: 90), on: ["x"], origin: (12, 12))]
    case .check:
      return [.init(.draw(), on: ["check"])]
    case .chevL:
      return [.init(.keys(x: [-1.6, 0.3]))]
    case .chevR:
      return [.init(.keys(x: [1.6, -0.3]))]
    case .chevD:
      return [.init(.keys(y: [1.6, -0.3]))]
    case .chevU:
      return [.init(.keys(y: [-1.6, 0.3]))]
    case .cloud:
      return [.init(.keys(x: [0.9, -0.6]))]
    case .cloudUpload:
      return [.init(.keys(y: [-1.4, 0.3]), on: ["arrow"])]
    case .lock:
      return [.init(.keys(y: [-1.8, 0], ms: 260), on: ["shackle"])]
    case .unlock:
      return [.init(.keys(gy: [0.8, 1.12], ms: 300), on: ["shackle-open"], origin: (8, 11))]
    case .key:
      return [.init(.keys(x: [-0.8, 0], y: [0.8, 0], ms: 360))]
    case .server:
      return [.init(.variable(iterative: true), on: ["d0", "d1"])]
    case .eye:
      return [.init(.keys(sy: [0.15, 1.05], ms: 280), origin: (12, 12))]
    case .eyeSlash:
      return [.init(.draw(), on: ["slash"])]
    }
  }

  static func totalDurationMs(for name: KubaiLineName) -> Double {
    effects(for: name).map(effectDuration).max() ?? 600.0
  }

  static func poses(for name: KubaiLineName, at elapsedMs: Double) -> [String: KubaiLayerPose] {
    var result: [String: KubaiLayerPose] = [:]
    for fx in effects(for: name) {
      let groupCount = fx.groups.count
      for (idx, layerIDs) in fx.groups.enumerated() {
        let pose = evalEffect(fx, at: elapsedMs, groupIndex: idx, groupCount: groupCount)
        for layerID in layerIDs {
          if let existing = result[layerID] {
            result[layerID] = existing.combined(with: pose)
          } else {
            result[layerID] = pose
          }
        }
      }
    }
    return result
  }
}

nonisolated enum KubaiLineCatalog {
  static func layers(for name: KubaiLineName) -> [KubaiVectorLayer] {
    switch name {
    case .chart:
      return [
        .init(id: "axis", pathData: "M4 20L20 20", style: .stroke()),
        .init(id: "b0", pathData: "M7 17L7 13", style: .stroke()),
        .init(id: "b1", pathData: "M12 17L12 8", style: .stroke()),
        .init(id: "b2", pathData: "M17 17L17 3", style: .stroke()),
      ]
    case .clock:
      return [
        .init(id: "arc", pathData: "M4.764 10.369A7.75 7.75 0 1 1 6.77 17.855", style: .stroke()),
        .init(id: "head", pathData: "M3.518 7.098L4.764 10.369L8.035 9.123", style: .stroke()),
        .init(id: "min", pathData: "M12 12.375L12 8.125", style: .stroke()),
        .init(id: "hour", pathData: "M12 12.375L15.312 14.287", style: .stroke()),
      ]
    case .book:
      return [
        .init(id: "book", pathData: "M12 9A3 3 0 0 1 15 6H19.5A1.5 1.5 0 0 1 21 7.5V15.5A1.5 1.5 0 0 1 19.5 17H15A3 3 0 0 0 12 20A3 3 0 0 0 9 17H4.5A1.5 1.5 0 0 1 3 15.5V7.5A1.5 1.5 0 0 1 4.5 6H9A3 3 0 0 1 12 9Z", style: .stroke()),
        .init(id: "spine", pathData: "M12 9L12 20", style: .stroke()),
        .init(id: "leaf1", pathData: "M12 9A3 3 0 0 1 15 6H19.5A1.5 1.5 0 0 1 21 7.5V15.5A1.5 1.5 0 0 1 19.5 17H15A3 3 0 0 0 12 20Z", style: .stroke(), restOpacity: 0.0),
        .init(id: "leaf2", pathData: "M12 9A3 3 0 0 1 15 6H19.5A1.5 1.5 0 0 1 21 7.5V15.5A1.5 1.5 0 0 1 19.5 17H15A3 3 0 0 0 12 20Z", style: .stroke(), restOpacity: 0.0),
      ]
    case .sparkles:
      return [
        .init(id: "big", pathData: "M9.441 8.114C10.084 5.831 10.319 5 11 5C11.681 5 11.916 5.831 12.559 8.114L13.154 10.224C13.211 10.424 13.25 10.565 13.343 10.657C13.435 10.75 13.576 10.789 13.776 10.846L15.886 11.441C18.169 12.084 19 12.319 19 13C19 13.681 18.169 13.916 15.886 14.559L13.776 15.154C13.576 15.211 13.435 15.25 13.343 15.343C13.25 15.435 13.211 15.576 13.154 15.776L12.559 17.886C11.916 20.169 11.681 21 11 21C10.319 21 10.084 20.169 9.441 17.886L8.846 15.776C8.789 15.576 8.75 15.435 8.657 15.343C8.565 15.25 8.424 15.211 8.224 15.154L6.114 14.559C3.831 13.916 3 13.681 3 13C3 12.319 3.831 12.084 6.114 11.441L8.224 10.846C8.424 10.789 8.565 10.75 8.657 10.657C8.75 10.565 8.789 10.424 8.846 10.224Z", style: .stroke()),
        .init(id: "small", pathData: "M18.396 3.148C18.646 2.314 18.739 2 19 2C19.261 2 19.354 2.314 19.604 3.148L19.835 3.923C19.858 4 19.875 4.054 19.91 4.09C19.946 4.125 20 4.142 20.077 4.165L20.852 4.396C21.686 4.646 22 4.739 22 5C22 5.261 21.686 5.354 20.852 5.604L20.077 5.835C20 5.858 19.946 5.875 19.91 5.91C19.875 5.946 19.858 6 19.835 6.077L19.604 6.852C19.354 7.686 19.261 8 19 8C18.739 8 18.646 7.686 18.396 6.852L18.165 6.077C18.142 6 18.125 5.946 18.09 5.91C18.054 5.875 18 5.858 17.923 5.835L17.148 5.604C16.314 5.354 16 5.261 16 5C16 4.739 16.314 4.646 17.148 4.396L17.923 4.165C18 4.142 18.054 4.125 18.09 4.09C18.125 4.054 18.142 4 18.165 3.923Z", style: .fill),
      ]
    case .sparkle:
      return [
        .init(id: "spark", pathData: "M10.444 6.038C11.086 3.82 11.324 3 12 3C12.676 3 12.914 3.82 13.556 6.038L14.408 8.978C14.465 9.175 14.505 9.313 14.596 9.404C14.687 9.495 14.825 9.535 15.022 9.592L17.962 10.444C20.18 11.086 21 11.324 21 12C21 12.676 20.18 12.914 17.962 13.556L15.022 14.408C14.825 14.465 14.687 14.505 14.596 14.596C14.505 14.687 14.465 14.825 14.408 15.022L13.556 17.962C12.914 20.18 12.676 21 12 21C11.324 21 11.086 20.18 10.444 17.962L9.592 15.022C9.535 14.825 9.495 14.687 9.404 14.596C9.313 14.505 9.175 14.465 8.978 14.408L6.038 13.556C3.82 12.914 3 12.676 3 12C3 11.324 3.82 11.086 6.038 10.444L8.978 9.592C9.175 9.535 9.313 9.495 9.404 9.404C9.495 9.313 9.535 9.175 9.592 8.978Z", style: .stroke()),
      ]
    case .sliders:
      return [
        .init(id: "t1", pathData: "M4 7L13.25 7M18.75 7L20 7", style: .stroke()),
        .init(id: "t2", pathData: "M4 17L5.25 17M10.75 17L20 17", style: .stroke()),
        .init(id: "k1", circleCx: 16, cy: 7, r: 2.75, style: .stroke()),
        .init(id: "k2", circleCx: 8, cy: 17, r: 2.75, style: .stroke()),
      ]
    case .grid:
      return [
        .init(id: "t0", pathData: "M4 5.8C4 5.057 4 4.586 4.293 4.293C4.586 4 5.057 4 5.8 4L8.2 4C8.943 4 9.414 4 9.707 4.293C10 4.586 10 5.057 10 5.8L10 8.2C10 8.943 10 9.414 9.707 9.707C9.414 10 8.943 10 8.2 10L5.8 10C5.057 10 4.586 10 4.293 9.707C4 9.414 4 8.943 4 8.2Z", style: .stroke()),
        .init(id: "t1", pathData: "M14 5.8C14 5.057 14 4.586 14.293 4.293C14.586 4 15.057 4 15.8 4L18.2 4C18.943 4 19.414 4 19.707 4.293C20 4.586 20 5.057 20 5.8L20 8.2C20 8.943 20 9.414 19.707 9.707C19.414 10 18.943 10 18.2 10L15.8 10C15.057 10 14.586 10 14.293 9.707C14 9.414 14 8.943 14 8.2Z", style: .stroke()),
        .init(id: "t2", pathData: "M4 15.8C4 15.057 4 14.586 4.293 14.293C4.586 14 5.057 14 5.8 14L8.2 14C8.943 14 9.414 14 9.707 14.293C10 14.586 10 15.057 10 15.8L10 18.2C10 18.943 10 19.414 9.707 19.707C9.414 20 8.943 20 8.2 20L5.8 20C5.057 20 4.586 20 4.293 19.707C4 19.414 4 18.943 4 18.2Z", style: .stroke()),
        .init(id: "t3", pathData: "M14 15.8C14 15.057 14 14.586 14.293 14.293C14.586 14 15.057 14 15.8 14L18.2 14C18.943 14 19.414 14 19.707 14.293C20 14.586 20 15.057 20 15.8L20 18.2C20 18.943 20 19.414 19.707 19.707C19.414 20 18.943 20 18.2 20L15.8 20C15.057 20 14.586 20 14.293 19.707C14 19.414 14 18.943 14 18.2Z", style: .stroke()),
      ]
    case .translate:
      return [
        .init(id: "dot", pathData: "M9 3L9 6", style: .stroke()),
        .init(id: "bar", pathData: "M3 6L15 6", style: .stroke()),
        .init(id: "pie", pathData: "M12.5 6C11 9.5 8 13.6 3.25 16.5", style: .stroke()),
        .init(id: "na", pathData: "M5.75 9.5L11 14.75", style: .stroke()),
        .init(id: "A", pathData: "M12.5 21L16.75 11L21 21M14.2 17L19.3 17", style: .stroke()),
      ]
    case .mic:
      return [
        .init(id: "head", pathData: "M9 6C9 4.343 10.343 3 12 3C13.657 3 15 4.343 15 6L15 11C15 12.657 13.657 14 12 14C10.343 14 9 12.657 9 11Z", style: .stroke()),
        .init(id: "stand", pathData: "M19 10.6A7 7 0 0 1 5 10.6", style: .stroke()),
        .init(id: "foot", pathData: "M12 17.6L12 21M9 21L15 21", style: .stroke()),
        .init(id: "g1", pathData: "M10.7 6L13.3 6", style: .stroke(), restOpacity: 0.0),
        .init(id: "g2", pathData: "M10.7 10L13.3 10", style: .stroke(), restOpacity: 0.0),
      ]
    case .keyboard:
      return [
        .init(id: "case", pathData: "M3 10.5C3 8.643 3 7.464 3.732 6.732C4.464 6 5.643 6 7.5 6L16.5 6C18.357 6 19.536 6 20.268 6.732C21 7.464 21 8.643 21 10.5L21 13.5C21 15.357 21 16.536 20.268 17.268C19.536 18 18.357 18 16.5 18L7.5 18C5.643 18 4.464 18 3.732 17.268C3 16.536 3 15.357 3 13.5Z", style: .stroke()),
        .init(id: "k0", circleCx: 6.75, cy: 10, r: 1, style: .fill),
        .init(id: "k1", circleCx: 10.25, cy: 10, r: 1, style: .fill),
        .init(id: "k2", circleCx: 13.75, cy: 10, r: 1, style: .fill),
        .init(id: "k3", circleCx: 17.25, cy: 10, r: 1, style: .fill),
        .init(id: "space", pathData: "M8 14L16 14", style: .stroke()),
      ]
    case .keyboardPlus:
      return [
        .init(id: "case", pathData: "M21.075 11.4V10.56C21.075 8.647 21.075 7.433 20.321 6.679C19.567 5.925 18.353 5.925 16.44 5.925L7.56 5.925C5.647 5.925 4.433 5.925 3.679 6.679C2.925 7.433 2.925 8.647 2.925 10.56L2.925 13.44C2.925 15.353 2.925 16.567 3.679 17.321C4.433 18.075 5.647 18.075 7.56 18.075H12.2", style: .stroke()),
        .init(id: "k0", circleCx: 6.637, cy: 10, r: 1, style: .fill),
        .init(id: "k1", circleCx: 10.213, cy: 10, r: 1, style: .fill),
        .init(id: "k2", circleCx: 13.787, cy: 10, r: 1, style: .fill),
        .init(id: "k3", circleCx: 17.363, cy: 10, r: 1, style: .fill),
        .init(id: "space", pathData: "M8 14L12.1 14", style: .stroke()),
        .init(id: "badge", pathData: "M18 12.925L18 19.075M14.925 16L21.075 16", style: .stroke()),
      ]
    case .globe:
      return [
        .init(id: "ring", circleCx: 12, cy: 12, r: 9, style: .stroke()),
        .init(id: "west", pathData: "M12 3A4.6 9 0 0 0 12 21", style: .stroke()),
        .init(id: "east", pathData: "M12 3A4.6 9 0 0 1 12 21", style: .stroke()),
        .init(id: "equator", pathData: "M3 12L21 12", style: .stroke()),
        .init(id: "back", pathData: "M12 3A8.993 9 0 0 0 12 21", style: .stroke(), restOpacity: 0.0),
      ]
    case .refresh:
      return [
        .init(id: "arc", pathData: "M19.471 13.05A7.75 7.75 0 1 1 16.195 6.027", style: .stroke()),
        .init(id: "head", pathData: "M15.047 2.72L16.195 6.027L12.889 7.175", style: .stroke()),
      ]
    case .copy:
      return [
        .init(id: "back", pathData: "M9 15H8.05C6.378 15 5.318 15 4.659 14.341C4 13.682 4 12.622 4 10.95L4 8.05C4 6.378 4 5.318 4.659 4.659C5.318 4 6.378 4 8.05 4L10.95 4C12.622 4 13.682 4 14.341 4.659C15 5.318 15 6.378 15 8.05V9", style: .stroke()),
        .init(id: "front", pathData: "M9 13.05C9 11.378 9 10.318 9.659 9.659C10.318 9 11.378 9 13.05 9L15.95 9C17.622 9 18.682 9 19.341 9.659C20 10.318 20 11.378 20 13.05L20 15.95C20 17.622 20 18.682 19.341 19.341C18.682 20 17.622 20 15.95 20L13.05 20C11.378 20 10.318 20 9.659 19.341C9 18.682 9 17.622 9 15.95Z", style: .stroke()),
      ]
    case .checkCircle:
      return [
        .init(id: "ring", circleCx: 12, cy: 12, r: 9, style: .stroke()),
        .init(id: "check", pathData: "M7.652 12.385L10.705 15.438L16.348 9.24", style: .stroke()),
      ]
    case .search:
      return [
        .init(id: "lens", circleCx: 10, cy: 10, r: 6, style: .stroke()),
        .init(id: "handle", pathData: "M14.243 14.243L20 20", style: .stroke()),
      ]
    case .leaf:
      return [
        .init(id: "blade", pathData: "M7 14.8C7 10.342 7 7.515 8.757 5.757C10.515 4 13.342 4 17.8 4L20 4L20 6.2C20 10.658 20 13.485 18.243 15.243C16.485 17 13.658 17 9.2 17L7 17Z", style: .stroke()),
        .init(id: "stem", pathData: "M3.7 20.3L7 17", style: .stroke()),
        .init(id: "vein", pathData: "M7 17L14.5 9.5", style: .stroke()),
      ]
    case .brush:
      return [
        .init(id: "ring", circleCx: 12, cy: 12, r: 9, style: .stroke()),
        .init(id: "half", pathData: "M12 3L12 21M3.938 8L12 8M3 12L12 12M3.938 16L12 16", style: .stroke()),
      ]
    case .person:
      return [
        .init(id: "ring", circleCx: 12, cy: 12, r: 9, style: .stroke()),
        .init(id: "head", circleCx: 12, cy: 9, r: 2.5, style: .stroke()),
        .init(id: "body", pathData: "M6.343 19A6 6 0 0 1 17.657 19", style: .stroke()),
      ]
    case .userCheck:
      return [
        .init(id: "head", circleCx: 12, cy: 7.5, r: 3.875, style: .stroke()),
        .init(id: "body", pathData: "M11.501 20L6.111 20C5.497 20 5 19.503 5 18.889C5 16.741 6.741 15 8.889 15", style: .stroke()),
        .init(id: "badge", pathData: "M14 17.15L15.95 19.1L20 15.1", style: .stroke()),
      ]
    case .help:
      return [
        .init(id: "ring", circleCx: 12, cy: 12, r: 9, style: .stroke()),
        .init(id: "hook", pathData: "M9.585 8.453A2.5 2.5 0 1 1 12 11.6V12.8", style: .stroke()),
        .init(id: "dot", circleCx: 12, cy: 16.9, r: 1.6, style: .fill),
      ]
    case .notes:
      return [
        .init(id: "page", pathData: "M5 8.4C5 6.171 5 4.757 5.879 3.879C6.757 3 8.171 3 10.4 3L13.6 3C15.829 3 17.243 3 18.121 3.879C19 4.757 19 6.171 19 8.4L19 15.6C19 17.829 19 19.243 18.121 20.121C17.243 21 15.829 21 13.6 21L10.4 21C8.171 21 6.757 21 5.879 20.121C5 19.243 5 17.829 5 15.6Z", style: .stroke()),
        .init(id: "l1", pathData: "M9 8L15 8", style: .stroke()),
        .init(id: "l2", pathData: "M9 12L15 12", style: .stroke()),
        .init(id: "l3", pathData: "M9 16L12.3 16", style: .stroke()),
      ]
    case .shield:
      return [
        .init(id: "shield", pathData: "M5 6A3 3 0 0 1 8 3H16A3 3 0 0 1 19 6V11.5A9.946 9.946 0 0 1 12 21A9.946 9.946 0 0 1 5 11.5Z", style: .stroke()),
        .init(id: "check", pathData: "M8.75 11.5L11 13.75L15.25 9.5", style: .stroke()),
      ]
    case .doc:
      return [
        .init(id: "page", pathData: "M5 8.4C5 6.171 5 4.757 5.879 3.879C6.757 3 8.171 3 10.4 3L13.6 3C15.829 3 17.243 3 18.121 3.879C19 4.757 19 6.171 19 8.4L19 15.6C19 17.829 19 19.243 18.121 20.121C17.243 21 15.829 21 13.6 21L10.4 21C8.171 21 6.757 21 5.879 20.121C5 19.243 5 17.829 5 15.6Z", style: .stroke()),
        .init(id: "lt", pathData: "M10.25 9L8.5 12L10.25 15", style: .stroke()),
        .init(id: "gt", pathData: "M13.75 9L15.5 12L13.75 15", style: .stroke()),
      ]
    case .braces:
      return [
        .init(id: "left", pathData: "M10 4H9A2 2 0 0 0 7 6V9A3 3 0 0 1 4 12A3 3 0 0 1 7 15V18A2 2 0 0 0 9 20H10", style: .stroke()),
        .init(id: "right", pathData: "M14 4H15A2 2 0 0 1 17 6V9A3 3 0 0 0 20 12A3 3 0 0 0 17 15V18A2 2 0 0 1 15 20H14", style: .stroke()),
      ]
    case .waveform:
      return [
        .init(id: "wave", pathData: "M4 13L4 10A2 2 0 0 1 6 8A2 2 0 0 1 8 10L8 18A2 2 0 0 0 10 20A2 2 0 0 0 12 18L12 6A2 2 0 0 1 14 4A2 2 0 0 1 16 6L16 15A2 2 0 0 0 18 17A2 2 0 0 0 20 15L20 11", style: .stroke()),
      ]
    case .cpu:
      return [
        .init(id: "pins", pathData: "M9 4L9 6M9 20L9 18M4 9L6 9M20 9L18 9M15 4L15 6M15 20L15 18M4 15L6 15M20 15L18 15", style: .stroke()),
        .init(id: "chip", pathData: "M6 10.5C6 8.643 6 7.464 6.732 6.732C7.464 6 8.643 6 10.5 6L13.5 6C15.357 6 16.536 6 17.268 6.732C18 7.464 18 8.643 18 10.5L18 13.5C18 15.357 18 16.536 17.268 17.268C16.536 18 15.357 18 13.5 18L10.5 18C8.643 18 7.464 18 6.732 17.268C6 16.536 6 15.357 6 13.5Z", style: .stroke()),
        .init(id: "core", pathData: "M10 10.9C10 10.528 10 10.293 10.146 10.146C10.293 10 10.528 10 10.9 10L13.1 10C13.472 10 13.707 10 13.854 10.146C14 10.293 14 10.528 14 10.9L14 13.1C14 13.472 14 13.707 13.854 13.854C13.707 14 13.472 14 13.1 14L10.9 14C10.528 14 10.293 14 10.146 13.854C10 13.707 10 13.472 10 13.1Z", style: .stroke()),
      ]
    case .tap:
      return [
        .init(id: "phone", pathData: "M7 7.5C7 5.643 7 4.464 7.732 3.732C8.464 3 9.643 3 11.5 3L12.5 3C14.357 3 15.536 3 16.268 3.732C17 4.464 17 5.643 17 7.5L17 16.5C17 18.357 17 19.536 16.268 20.268C15.536 21 14.357 21 12.5 21L11.5 21C9.643 21 8.464 21 7.732 20.268C7 19.536 7 18.357 7 16.5Z", style: .stroke()),
        .init(id: "island", pathData: "M10.5 7L13.5 7", style: .stroke()),
        .init(id: "v1", pathData: "M3 9L3 15", style: .stroke()),
        .init(id: "v2", pathData: "M21 9L21 15", style: .stroke()),
      ]
    case .speaker:
      return [
        .init(id: "speaker", pathData: "M3 9.972C3 9.903 3 9.054 3.527 8.527C4.054 8 4.903 8 4.972 8C4.98 8 5.093 8 5.188 7.967C5.284 7.934 5.373 7.864 5.379 7.859L5.502 7.762C6.946 6.622 7.647 6.068 8.323 6.396C9 6.724 9 7.617 9 9.457L9 14.543C9 16.383 9 17.276 8.323 17.604C7.647 17.932 6.946 17.378 5.502 16.238L5.379 16.141C5.373 16.136 5.284 16.066 5.188 16.033C5.093 16 4.98 16 4.972 16C4.903 16 4.054 16 3.527 15.473C3 14.946 3 14.097 3 14.028Z", style: .stroke()),
        .init(id: "w1", pathData: "M12.621 9.879A3 3 0 0 1 12.621 14.121", style: .stroke()),
      ]
    case .pip:
      return [
        .init(id: "frame", pathData: "M3 10.4C3 8.171 3 6.757 3.879 5.879C4.757 5 6.171 5 8.4 5L15.6 5C17.829 5 19.243 5 20.121 5.879C21 6.757 21 8.171 21 10.4L21 13.6C21 15.829 21 17.243 20.121 18.121C19.243 19 17.829 19 15.6 19L8.4 19C6.171 19 4.757 19 3.879 18.121C3 17.243 3 15.829 3 13.6Z", style: .stroke()),
        .init(id: "pip", pathData: "M11 11.9C11 11.528 11 11.293 11.146 11.146C11.293 11 11.528 11 11.9 11L16.1 11C16.471 11 16.707 11 16.854 11.146C17 11.293 17 11.528 17 11.9L17 14.1C17 14.472 17 14.707 16.854 14.854C16.707 15 16.471 15 16.1 15L11.9 15C11.528 15 11.293 15 11.146 14.854C11 14.707 11 14.472 11 14.1Z", style: .stroke()),
      ]
    case .updown:
      return [
        .init(id: "a1", pathData: "M8 20L8 4M4 8L8 4L12 8", style: .stroke()),
        .init(id: "a2", pathData: "M16 4L16 20M20 16L16 20L12 16", style: .stroke()),
      ]
    case .panels:
      return [
        .init(id: "frame", pathData: "M3 10.4C3 8.171 3 6.757 3.879 5.879C4.757 5 6.171 5 8.4 5L15.6 5C17.829 5 19.243 5 20.121 5.879C21 6.757 21 8.171 21 10.4L21 13.6C21 15.829 21 17.243 20.121 18.121C19.243 19 17.829 19 15.6 19L8.4 19C6.171 19 4.757 19 3.879 18.121C3 17.243 3 15.829 3 13.6Z", style: .stroke()),
        .init(id: "h", pathData: "M4 15L20 15", style: .stroke()),
      ]
    case .play:
      return [
        .init(id: "tri", pathData: "M6 10.453C6 7.129 6 5.407 7.28 4.692C8.561 3.976 10.027 4.878 12.858 6.621L15.372 8.168C17.943 9.749 19.33 10.603 19.33 12C19.33 13.397 17.943 14.251 15.372 15.832L12.858 17.379C10.027 19.122 8.561 20.024 7.28 19.308C6 18.593 6 16.871 6 13.547Z", style: .stroke()),
      ]
    case .stop:
      return [
        .init(id: "encl", circleCx: 12, cy: 12, r: 9, style: .stroke()),
        .init(id: "sq", pathData: "M9 10.35C9 9.79 9 9.44 9.22 9.22C9.44 9 9.79 9 10.35 9L13.65 9C14.21 9 14.56 9 14.78 9.22C15 9.44 15 9.79 15 10.35L15 13.65C15 14.21 15 14.56 14.78 14.78C14.56 15 14.21 15 13.65 15L10.35 15C9.79 15 9.44 15 9.22 14.78C9 14.56 9 14.21 9 13.65Z", style: .stroke()),
      ]
    case .share:
      return [
        .init(id: "box", pathData: "M7.9 12H7.75A2.75 2.75 0 0 0 5 14.75V17.25A2.75 2.75 0 0 0 7.75 20H16.25A2.75 2.75 0 0 0 19 17.25V14.75A2.75 2.75 0 0 0 16.25 12H16.1", style: .stroke()),
        .init(id: "arrow", pathData: "M12 4L12 15.4M7.9 8.1L12 4L16.1 8.1", style: .stroke()),
      ]
    case .wand:
      return [
        .init(id: "stick", pathData: "M3.3 20.7L13.75 10.25M16.25 7.75L20.7 3.3", style: .stroke()),
        .init(id: "s1", pathData: "M5.66 5.497C6.213 4.095 6.456 3.48 7 3.48C7.544 3.48 7.787 4.095 8.34 5.497L8.503 5.66C9.905 6.213 10.52 6.456 10.52 7C10.52 7.544 9.905 7.787 8.503 8.34L8.34 8.503C7.787 9.905 7.544 10.52 7 10.52C6.456 10.52 6.213 9.905 5.66 8.503L5.497 8.34C4.095 7.787 3.48 7.544 3.48 7C3.48 6.456 4.095 6.213 5.497 5.66Z", style: .stroke()),
        .init(id: "s2", pathData: "M16.538 16.538C16.713 16.095 16.956 15.48 17.5 15.48C18.044 15.48 18.287 16.095 18.462 16.538C18.905 16.713 19.52 16.956 19.52 17.5C19.52 18.044 18.905 18.287 18.462 18.462C18.287 18.905 18.044 19.52 17.5 19.52C16.956 19.52 16.713 18.905 16.538 18.462C16.095 18.287 15.48 18.044 15.48 17.5C15.48 16.956 16.095 16.713 16.538 16.538Z", style: .stroke()),
      ]
    case .trash:
      return [
        .init(id: "can", pathData: "M6 10V18.75A2.25 2.25 0 0 0 8.25 21H15.75A2.25 2.25 0 0 0 18 18.75V10", style: .stroke()),
        .init(id: "r1", pathData: "M10 12.9L10 17.3", style: .stroke()),
        .init(id: "r2", pathData: "M14 12.9L14 17.3", style: .stroke()),
        .init(id: "lid", pathData: "M9 6V4A1 1 0 0 1 10 3H14A1 1 0 0 1 15 4V6M5 6L19 6", style: .stroke()),
      ]
    case .pencil:
      return [
        .init(id: "pencil", pathData: "M6.049 20.061C4.584 20.655 3.919 20.925 3.497 20.503C3.075 20.081 3.345 19.416 3.939 17.951L4.621 16.267L16.996 3.893C17.206 3.683 17.806 3.083 18.551 3.083C19.297 3.083 19.897 3.683 20.107 3.893C20.317 4.103 20.917 4.703 20.917 5.449C20.917 6.194 20.317 6.794 20.107 7.004L7.733 19.379Z", style: .stroke()),
        .init(id: "band", pathData: "M15.794 5.095L18.905 8.206", style: .stroke()),
      ]
    case .gear:
      return [
        .init(id: "gear", pathData: "M9.479 5.914C9.336 5.973 9.191 5.833 9.245 5.688L9.898 3.942C9.968 3.756 10.103 3.392 10.386 3.196C10.669 3 11.057 3 11.255 3L12.745 3C12.943 3 13.331 3 13.614 3.196C13.897 3.392 14.032 3.756 14.102 3.942L14.755 5.688C14.809 5.833 14.664 5.973 14.521 5.914C14.378 5.855 14.374 5.653 14.515 5.589L16.212 4.816C16.393 4.733 16.745 4.572 17.084 4.634C17.423 4.695 17.697 4.969 17.837 5.11L18.89 6.163C19.031 6.303 19.305 6.577 19.366 6.916C19.428 7.255 19.267 7.607 19.184 7.788L18.411 9.485C18.347 9.626 18.145 9.622 18.086 9.479C18.027 9.336 18.167 9.191 18.312 9.245L20.058 9.898C20.244 9.968 20.608 10.103 20.804 10.386C21 10.669 21 11.057 21 11.255L21 12.745C21 12.943 21 13.331 20.804 13.614C20.608 13.897 20.244 14.032 20.058 14.102L18.312 14.755C18.167 14.809 18.027 14.664 18.086 14.521C18.145 14.378 18.347 14.374 18.411 14.515L19.184 16.212C19.267 16.393 19.428 16.745 19.366 17.084C19.305 17.423 19.031 17.697 18.89 17.837L17.837 18.89C17.697 19.031 17.423 19.305 17.084 19.366C16.745 19.428 16.393 19.267 16.212 19.184L14.515 18.411C14.374 18.347 14.378 18.145 14.521 18.086C14.664 18.027 14.809 18.167 14.755 18.312L14.102 20.058C14.032 20.244 13.897 20.608 13.614 20.804C13.331 21 12.943 21 12.745 21L11.255 21C11.057 21 10.669 21 10.386 20.804C10.103 20.608 9.968 20.244 9.898 20.058L9.245 18.312C9.191 18.167 9.336 18.027 9.479 18.086C9.622 18.145 9.626 18.347 9.485 18.411L7.788 19.184C7.607 19.267 7.255 19.428 6.916 19.366C6.577 19.305 6.303 19.031 6.163 18.89L5.11 17.837C4.969 17.697 4.695 17.423 4.634 17.084C4.572 16.745 4.733 16.393 4.816 16.212L5.589 14.515C5.653 14.374 5.855 14.378 5.914 14.521C5.973 14.664 5.833 14.809 5.688 14.755L3.942 14.102C3.756 14.032 3.392 13.897 3.196 13.614C3 13.331 3 12.943 3 12.745L3 11.255C3 11.057 3 10.669 3.196 10.386C3.392 10.103 3.756 9.968 3.942 9.898L5.688 9.245C5.833 9.191 5.973 9.336 5.914 9.479C5.855 9.622 5.653 9.626 5.589 9.485L4.816 7.788C4.733 7.607 4.572 7.255 4.634 6.916C4.695 6.577 4.969 6.303 5.11 6.163L6.163 5.11C6.303 4.969 6.577 4.695 6.916 4.634C7.255 4.572 7.607 4.733 7.788 4.816L9.485 5.589C9.626 5.653 9.622 5.855 9.479 5.914Z", style: .stroke()),
        .init(id: "hole", circleCx: 12, cy: 12, r: 2.625, style: .stroke()),
      ]
    case .alert:
      return [
        .init(id: "ring", circleCx: 12, cy: 12, r: 9, style: .stroke()),
        .init(id: "stem", pathData: "M12 6.5L12 12.5", style: .stroke()),
        .init(id: "dot", circleCx: 12, cy: 16.75, r: 1.6, style: .fill),
      ]
    case .undo:
      return [
        .init(id: "arrow", pathData: "M4 9L14.5 9A5.5 5.5 0 0 1 14.5 20L10 20M9 14L4 9L9 4", style: .stroke()),
      ]
    case .info:
      return [
        .init(id: "ring", circleCx: 12, cy: 12, r: 9, style: .stroke()),
        .init(id: "dot", circleCx: 12, cy: 7.25, r: 1.6, style: .fill),
        .init(id: "stem", pathData: "M12 11.5L12 17.5", style: .stroke()),
      ]
    case .calendar:
      return [
        .init(id: "box", pathData: "M4 10.3C4 7.7 4 6.05 5.025 5.025C6.05 4 7.7 4 10.3 4L13.7 4C16.3 4 17.95 4 18.975 5.025C20 6.05 20 7.7 20 10.3L20 13.7C20 16.3 20 17.95 18.975 18.975C17.95 20 16.3 20 13.7 20L10.3 20C7.7 20 6.05 20 5.025 18.975C4 17.95 4 16.3 4 13.7Z", style: .stroke()),
        .init(id: "band", pathData: "M5 8L19 8", style: .stroke()),
        .init(id: "d0", circleCx: 8, cy: 12, r: 1.12, style: .fill),
        .init(id: "r1", pathData: "M12 12L16 12", style: .stroke()),
        .init(id: "r2", pathData: "M8 16L12 16", style: .stroke()),
        .init(id: "d1", circleCx: 16, cy: 16, r: 1.12, style: .fill),
      ]
    case .listCheck:
      return [
        .init(id: "c1", pathData: "M4 7L5.7 8.7L8.4 4.8", style: .stroke()),
        .init(id: "c2", pathData: "M4 17L5.7 18.7L8.4 14.8", style: .stroke()),
        .init(id: "l0", pathData: "M12 4L20 4", style: .stroke()),
        .init(id: "l1", pathData: "M12 9L20 9", style: .stroke()),
        .init(id: "l2", pathData: "M12 14L20 14", style: .stroke()),
        .init(id: "l3", pathData: "M12 19L20 19", style: .stroke()),
      ]
    case .extLink:
      return [
        .init(id: "box", pathData: "M10 7H6.5A2.5 2.5 0 0 0 4 9.5V17.5A2.5 2.5 0 0 0 6.5 20H14.5A2.5 2.5 0 0 0 17 17.5V14", style: .stroke()),
        .init(id: "arrow", pathData: "M11 13L20 4M14.343 4L20 4L20 9.657", style: .stroke()),
      ]
    case .more:
      return [
        .init(id: "d0", circleCx: 5, cy: 12, r: 2, style: .fill),
        .init(id: "d1", circleCx: 12, cy: 12, r: 2, style: .fill),
        .init(id: "d2", circleCx: 19, cy: 12, r: 2, style: .fill),
      ]
    case .plus:
      return [
        .init(id: "plus", pathData: "M12 4L12 20M4 12L20 12", style: .stroke()),
      ]
    case .xmark:
      return [
        .init(id: "x", pathData: "M6 6L18 18M18 6L6 18", style: .stroke()),
      ]
    case .check:
      return [
        .init(id: "check", pathData: "M4 11.785L9.617 17.402L20 5.998", style: .stroke()),
      ]
    case .chevL:
      return [
        .init(id: "chev", pathData: "M14.5 6L8.5 12L14.5 18", style: .stroke()),
      ]
    case .chevR:
      return [
        .init(id: "chev", pathData: "M9.5 18L15.5 12L9.5 6", style: .stroke()),
      ]
    case .chevD:
      return [
        .init(id: "chev", pathData: "M6 9.5L12 15.5L18 9.5", style: .stroke()),
      ]
    case .chevU:
      return [
        .init(id: "chev", pathData: "M18 14.5L12 8.5L6 14.5", style: .stroke()),
      ]
    case .cloud:
      return [
        .init(id: "cloud", pathData: "M7.1 19A4.1 4.1 0 0 1 6.702 10.819A5.9 5.9 0 1 1 18.274 12.267A3.4 3.4 0 0 1 17.6 19Z", style: .stroke()),
      ]
    case .cloudUpload:
      return [
        .init(id: "cloud", pathData: "M3.549 15.95A4.1 4.1 0 0 1 6.702 9.819A5.9 5.9 0 1 1 18.274 11.267A3.4 3.4 0 0 1 20.544 16.3", style: .stroke()),
        .init(id: "arrow", pathData: "M12 21L12 12M8 16L12 12L16 16", style: .stroke()),
      ]
    case .lock:
      return [
        .init(id: "shackle", pathData: "M8 11V7A4 4 0 0 1 16 7V11", style: .stroke()),
        .init(id: "body", pathData: "M5 16C5 14.171 5 12.757 5.879 11.879C6.757 11 8.171 11 10 11L14 11C15.829 11 17.243 11 18.121 11.879C19 12.757 19 14.171 19 16C19 17.829 19 19.243 18.121 20.121C17.243 21 15.829 21 14 21L10 21C8.171 21 6.757 21 5.879 20.121C5 19.243 5 17.829 5 16Z", style: .stroke()),
        .init(id: "hole", pathData: "M12 14.9L12 17.175", style: .stroke()),
      ]
    case .unlock:
      return [
        .init(id: "shackle-open", pathData: "M8 11V7A4 4 0 0 1 16 7V8.3", style: .stroke()),
        .init(id: "body", pathData: "M5 16C5 14.171 5 12.757 5.879 11.879C6.757 11 8.171 11 10 11L14 11C15.829 11 17.243 11 18.121 11.879C19 12.757 19 14.171 19 16C19 17.829 19 19.243 18.121 20.121C17.243 21 15.829 21 14 21L10 21C8.171 21 6.757 21 5.879 20.121C5 19.243 5 17.829 5 16Z", style: .stroke()),
        .init(id: "hole", pathData: "M12 14.9L12 17.175", style: .stroke()),
      ]
    case .key:
      return [
        .init(id: "bow", circleCx: 15, cy: 9, r: 5.5, style: .stroke()),
        .init(id: "hole", circleCx: 15.75, cy: 8.25, r: 1.6, style: .stroke()),
        .init(id: "shaft", pathData: "M11.111 12.889L2.272 21.728M4.747 19.253L6.338 20.844M6.868 17.132L8.459 18.723", style: .stroke()),
      ]
    case .server:
      return [
        .init(id: "rack", pathData: "M4 9.4C4 7.171 4 5.757 4.879 4.879C5.757 4 7.171 4 9.4 4L14.6 4C16.829 4 18.243 4 19.121 4.879C20 5.757 20 7.171 20 9.4L20 14.6C20 16.829 20 18.243 19.121 19.121C18.243 20 16.829 20 14.6 20L9.4 20C7.171 20 5.757 20 4.879 19.121C4 18.243 4 16.829 4 14.6Z", style: .stroke()),
        .init(id: "shelf", pathData: "M5 12L19 12", style: .stroke()),
        .init(id: "d0", circleCx: 8, cy: 8, r: 1.12, style: .stroke()),
        .init(id: "d1", circleCx: 8, cy: 16, r: 1.12, style: .stroke()),
        .init(id: "slots", pathData: "M12 8L16 8M12 16L16 16", style: .stroke()),
      ]
    case .eye:
      return [
        .init(id: "outline", pathData: "M2.5 12C4.5 7.5 8 5.5 12 5.5C16 5.5 19.5 7.5 21.5 12C19.5 16.5 16 18.5 12 18.5C8 18.5 4.5 16.5 2.5 12Z", style: .stroke()),
        .init(id: "pupil", circleCx: 12, cy: 12, r: 3, style: .stroke()),
      ]
    case .eyeSlash:
      return [
        .init(id: "eye", pathData: "M10.5 5.6A9 9 0 0 1 12 5.5C16 5.5 19.5 7.5 21.5 12A12.5 12.5 0 0 1 18.7 16.2M6.2 7.5A12.5 12.5 0 0 0 2.5 12C4.5 16.5 8 18.5 12 18.5C13.6 18.5 15.1 18.1 16.5 17.4", style: .stroke()),
        .init(id: "slash", pathData: "M3 3L21 21", style: .stroke()),
      ]
    }
  }
}

struct KubaiLineIcon: View {
  let name: KubaiLineName
  var size: CGFloat = 20
  var strokeWidth: CGFloat = 1.85
  var pulseTrigger: Int = 0
  var isActive: Bool = false
  var twoToneAccent: Bool = false

  @State private var animStart: Date?
  @State private var stopTask: Task<Void, Never>?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    _ name: KubaiLineName,
    size: CGFloat = 20,
    strokeWidth: CGFloat = 1.85,
    pulseTrigger: Int = 0,
    isActive: Bool = false,
    twoToneAccent: Bool = false
  ) {
    self.name = name
    self.size = size
    self.strokeWidth = strokeWidth
    self.pulseTrigger = pulseTrigger
    self.isActive = isActive
    self.twoToneAccent = twoToneAccent
  }

  private var keyedLayers: [KeyedKubaiLayer] {
    KubaiLineCatalog.layers(for: name).enumerated().map { offset, layer in
      KeyedKubaiLayer(id: "\(name.rawValue)-\(layer.layerID)-\(offset)", offset: offset, layer: layer)
    }
  }

  private var totalDurationMs: Double {
    KubaiLineAnimationEngine.totalDurationMs(for: name)
  }

  private func chartLayerOpacity(for layerID: String) -> Double {
    guard name == .chart && twoToneAccent else { return 1.0 }
    // Baseline (axis) and middle bar (b1) render full vibrant accent; outer bars (b0, b2) render softer accent.
    return (layerID == "b0" || layerID == "b2") ? 0.55 : 1.0
  }

  var body: some View {
    let durationMs = totalDurationMs
    let scaledStroke = strokeWidth * (size / 24.0)

    Group {
      if let start = animStart, !reduceMotion {
        TimelineView(.animation) { timeline in
          let ms = max(0.0, timeline.date.timeIntervalSince(start) * 1000.0)
          let elapsedMs: Double? = ms < durationMs ? ms : nil
          let poses = elapsedMs.map { KubaiLineAnimationEngine.poses(for: name, at: $0) } ?? [:]
          let allPose = poses["all"] ?? .identity

          iconLayersView(poses: poses, isAnimating: elapsedMs != nil, scaledStroke: scaledStroke)
            .frame(width: size, height: size)
            .modifier(KubaiPoseModifier(pose: allPose, viewBoxSize: 24.0, renderSize: size))
        }
      } else {
        iconLayersView(poses: [:], isAnimating: false, scaledStroke: scaledStroke)
          .frame(width: size, height: size)
      }
    }
    .onAppear {
      if !reduceMotion && (name == .checkCircle || name == .check) {
        triggerAnimation()
      }
    }
    .onChange(of: name) { newName in
      stopAnimation()
      if !reduceMotion && (newName == .checkCircle || newName == .check) {
        triggerAnimation()
      }
    }
    .onChange(of: pulseTrigger) { _ in
      guard !reduceMotion else { return }
      triggerAnimation()
    }
    .onChange(of: reduceMotion) { reduced in
      if reduced { stopAnimation() }
    }
    .onDisappear {
      stopAnimation()
    }
  }

  @ViewBuilder
  private func iconLayersView(
    poses: [String: KubaiLayerPose],
    isAnimating: Bool,
    scaledStroke: CGFloat
  ) -> some View {
    if isAnimating && name == .sliders {
      animatedSlidersView(poses: poses, scaledStroke: scaledStroke)
    } else if isAnimating && name == .copy {
      animatedCopyView(poses: poses, scaledStroke: scaledStroke)
    } else {
      ZStack {
        ForEach(keyedLayers) { item in
          let pose = poses[item.layer.layerID] ?? .identity
          layerView(item: item, pose: pose, isAnimating: isAnimating, scaledStroke: scaledStroke)
        }
      }
    }
  }

  @ViewBuilder
  private func animatedSlidersView(poses: [String: KubaiLayerPose], scaledStroke: CGFloat) -> some View {
    let k1Pose = poses["k1"] ?? .identity
    let k2Pose = poses["k2"] ?? .identity
    let strokeStyle = StrokeStyle(lineWidth: scaledStroke, lineCap: .round, lineJoin: .round)
    let cutoutRadius: CGFloat = 2.75 + strokeWidth * 0.45

    ZStack {
      ZStack {
        KubaiSVGShape(pathData: "M4 7L20 7", viewBoxSize: 24)
          .stroke(style: strokeStyle)
        KubaiSVGShape(pathData: "M4 17L20 17", viewBoxSize: 24)
          .stroke(style: strokeStyle)
        KubaiSVGShape(geometry: .ellipse(cx: 16, cy: 7, rx: cutoutRadius, ry: cutoutRadius), viewBoxSize: 24)
          .fill(Color.black)
          .modifier(KubaiPoseModifier(pose: k1Pose, viewBoxSize: 24.0, renderSize: size))
          .blendMode(.destinationOut)
        KubaiSVGShape(geometry: .ellipse(cx: 8, cy: 17, rx: cutoutRadius, ry: cutoutRadius), viewBoxSize: 24)
          .fill(Color.black)
          .modifier(KubaiPoseModifier(pose: k2Pose, viewBoxSize: 24.0, renderSize: size))
          .blendMode(.destinationOut)
      }
      .compositingGroup()

      KubaiSVGShape(geometry: .ellipse(cx: 16, cy: 7, rx: 2.75, ry: 2.75), viewBoxSize: 24)
        .stroke(style: strokeStyle)
        .modifier(KubaiPoseModifier(pose: k1Pose, viewBoxSize: 24.0, renderSize: size))

      KubaiSVGShape(geometry: .ellipse(cx: 8, cy: 17, rx: 2.75, ry: 2.75), viewBoxSize: 24)
        .stroke(style: strokeStyle)
        .modifier(KubaiPoseModifier(pose: k2Pose, viewBoxSize: 24.0, renderSize: size))
    }
  }

  @ViewBuilder
  private func animatedCopyView(poses: [String: KubaiLayerPose], scaledStroke: CGFloat) -> some View {
    let backPose = poses["back"] ?? .identity
    let frontPose = poses["front"] ?? .identity
    let strokeStyle = StrokeStyle(lineWidth: scaledStroke, lineCap: .round, lineJoin: .round)
    let backFull = "M4 8.05C4 6.378 4 5.318 4.659 4.659C5.318 4 6.378 4 8.05 4L10.95 4C12.622 4 13.682 4 14.341 4.659C15 5.318 15 6.378 15 8.05L15 10.95C15 12.622 15 13.682 14.341 14.341C13.682 15 12.622 15 10.95 15L8.05 15C6.378 15 5.318 15 4.659 14.341C4 13.682 4 12.622 4 10.95Z"
    let frontPath = "M9 13.05C9 11.378 9 10.318 9.659 9.659C10.318 9 11.378 9 13.05 9L15.95 9C17.622 9 18.682 9 19.341 9.659C20 10.318 20 11.378 20 13.05L20 15.95C20 17.622 20 18.682 19.341 19.341C18.682 20 17.622 20 15.95 20L13.05 20C11.378 20 10.318 20 9.659 19.341C9 18.682 9 17.622 9 15.95Z"

    ZStack {
      ZStack {
        KubaiSVGShape(pathData: backFull, viewBoxSize: 24)
          .stroke(style: strokeStyle)
          .modifier(KubaiPoseModifier(pose: backPose, viewBoxSize: 24.0, renderSize: size))
        ZStack {
          KubaiSVGShape(pathData: frontPath, viewBoxSize: 24)
            .fill(Color.black)
          KubaiSVGShape(pathData: frontPath, viewBoxSize: 24)
            .stroke(Color.black, style: StrokeStyle(lineWidth: scaledStroke * 2.4, lineCap: .round, lineJoin: .round))
        }
        .modifier(KubaiPoseModifier(pose: frontPose, viewBoxSize: 24.0, renderSize: size))
        .blendMode(.destinationOut)
      }
      .compositingGroup()

      KubaiSVGShape(pathData: frontPath, viewBoxSize: 24)
        .stroke(style: strokeStyle)
        .modifier(KubaiPoseModifier(pose: frontPose, viewBoxSize: 24.0, renderSize: size))
    }
  }

  @ViewBuilder
  private func layerView(
    item: KeyedKubaiLayer,
    pose: KubaiLayerPose,
    isAnimating: Bool,
    scaledStroke: CGFloat
  ) -> some View {
    let shape = KubaiSVGShape(
      geometry: item.layer.geometry,
      viewBoxSize: 24,
      geomScaleX: CGFloat(pose.gx),
      geomScaleY: CGFloat(pose.gy),
      geomOriginX: pose.originX.map { CGFloat($0) },
      geomOriginY: pose.originY.map { CGFloat($0) }
    )
    let baseOpacity = chartLayerOpacity(for: item.layer.layerID)
    let resolvedAlpha = isAnimating ? (pose.a ?? item.layer.restOpacity) : item.layer.restOpacity
    let trimProgress = isAnimating ? pose.w : nil
    let trimVisibleOpacity: Double = {
      guard let w = trimProgress else { return 1.0 }
      return w < 0.01 ? 0.0 : 1.0
    }()

    Group {
      switch item.layer.style {
      case .stroke(let factor):
        if let w = trimProgress {
          shape
            .trim(from: 0, to: CGFloat(min(1.0, max(0.0, w))))
            .stroke(style: StrokeStyle(lineWidth: scaledStroke * factor, lineCap: .round, lineJoin: .round))
            .opacity(trimVisibleOpacity)
        } else {
          shape
            .stroke(style: StrokeStyle(lineWidth: scaledStroke * factor, lineCap: .round, lineJoin: .round))
        }
      case .fill:
        shape.fill()
      case .secondaryFill:
        shape.fill().opacity(0.42)
      case .secondaryStroke(let factor):
        if let w = trimProgress {
          shape
            .trim(from: 0, to: CGFloat(min(1.0, max(0.0, w))))
            .stroke(style: StrokeStyle(lineWidth: scaledStroke * factor, lineCap: .round, lineJoin: .round))
            .opacity(0.42 * trimVisibleOpacity)
        } else {
          shape
            .stroke(style: StrokeStyle(lineWidth: scaledStroke * factor, lineCap: .round, lineJoin: .round))
            .opacity(0.42)
        }
      }
    }
    .opacity(baseOpacity * min(1.0, max(0.0, resolvedAlpha)))
    .modifier(KubaiPoseModifier(pose: pose, viewBoxSize: 24.0, renderSize: size))
  }

  private func triggerAnimation() {
    guard !reduceMotion else { return }
    stopTask?.cancel()
    let durationMs = totalDurationMs
    animStart = Date()
    stopTask = Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(Int(ceil(durationMs)) + 40))
      guard !Task.isCancelled else { return }
      animStart = nil
    }
  }

  private func stopAnimation() {
    stopTask?.cancel()
    stopTask = nil
    animStart = nil
  }

  /// Renders a crisp template `UIImage` for native `UITabBarItem` / `UIButton`.
  static func uiImage(_ name: KubaiLineName, size: CGFloat = 22, strokeWidth: CGFloat = 1.85) -> UIImage {
    let scale = size / 24.0
    let renderer = UIGraphicsImageRenderer(size: CGSize(width: size, height: size))
    let img = renderer.image { ctx in
      let cg = ctx.cgContext
      cg.scaleBy(x: scale, y: scale)
      cg.setLineCap(.round)
      cg.setLineJoin(.round)
      for layer in KubaiLineCatalog.layers(for: name) {
        guard layer.restOpacity > 0.01 else { continue }
        cg.addPath(layer.geometry.cgPath)
        switch layer.style {
        case .stroke(let factor), .secondaryStroke(let factor):
          cg.setStrokeColor(UIColor.black.cgColor)
          cg.setLineWidth(strokeWidth * factor)
          cg.strokePath()
        case .fill, .secondaryFill:
          cg.setFillColor(UIColor.black.cgColor)
          cg.fillPath()
        }
      }
    }
    return img.withRenderingMode(.alwaysTemplate)
  }
}

// MARK: - Kubai Duotone Icon Catalog (16×16 ViewBox, 29×29pt iOS Settings Weight)

nonisolated enum KubaiDuotoneName: String, CaseIterable, Sendable {
  case user
  case userCheck
  case cloud
  case lock
  case brush
  case appearance
  case globe
  case waveform
  case mic
  case wand
  case sparkles
  case keyboard
  case keyboardPlus
  case sliders
  case panelBottom
  case help
  case notes
  case shield
  case doc
  case braces
  case refresh
  case key
  case server
  case trash
  case check
}

nonisolated struct KubaiDuotoneMove: Sendable {
  let x: [Double]?
  let y: [Double]?
  let r: [Double]?
  let s: [Double]?
  let sx: [Double]?
  let sy: [Double]?
  let a: [Double]?
  let w: [Double]?
  let restA: Double
  let originX: Double
  let originY: Double

  init(
    x: [Double]? = nil,
    y: [Double]? = nil,
    r: [Double]? = nil,
    s: [Double]? = nil,
    sx: [Double]? = nil,
    sy: [Double]? = nil,
    a: [Double]? = nil,
    w: [Double]? = nil,
    restA: Double = 1.0,
    origin: (Double, Double) = (8, 8)
  ) {
    self.x = x
    self.y = y
    self.r = r
    self.s = s
    self.sx = sx
    self.sy = sy
    self.a = a
    self.w = w
    self.restA = restA
    self.originX = origin.0
    self.originY = origin.1
  }
}

nonisolated struct KubaiDuotoneSpec: Sendable {
  let enterMs: Double
  let returnMs: Double
  let moves: [String: KubaiDuotoneMove]

  var totalDurationMs: Double { enterMs + returnMs }
}

nonisolated enum KubaiDuotoneAnimationEngine {
  private static func clamp(_ t: Double, _ lo: Double = 0.0, _ hi: Double = 1.0) -> Double {
    min(hi, max(lo, t))
  }

  private static func lerp(_ a: Double, _ b: Double, _ t: Double) -> Double {
    a + (b - a) * t
  }

  private static func sampleSeries(_ arr: [Double], start: Double, u: Double) -> Double {
    let seq = [start] + arr
    guard seq.count >= 2 else { return start }
    let scaled = u * Double(seq.count - 1)
    let i = max(0, min(seq.count - 2, Int(floor(scaled))))
    return lerp(seq[i], seq[i + 1], scaled - Double(i))
  }

  private static func easeOutBack(_ t: Double) -> Double {
    let c1 = 1.70158
    let c3 = c1 + 1.0
    let m = t - 1.0
    return 1.0 + c3 * m * m * m + c1 * m * m
  }

  private static func easeOutCubic(_ t: Double) -> Double {
    1.0 - pow(1.0 - t, 3.0)
  }

  static func spec(for name: KubaiDuotoneName) -> KubaiDuotoneSpec {
    switch name {
    case .user:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "0": .init(y: [-1.25, -1]),
        "1": .init(y: [-0.5, -0.4]),
      ])
    case .userCheck:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "0": .init(y: [-1.25, -1]),
        "1": .init(y: [-0.5, -0.4]),
        "2": .init(w: [0, 1]),
      ])
    case .cloud:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "0": .init(x: [0.75, 0.75], y: [-1, -1]),
        "1": .init(x: [-0.75, -0.75]),
      ])
    case .lock:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "0": .init(y: [-0.5, -0.5], r: [10, 10], origin: (11.25, 6.5)),
      ])
    case .brush:
      return .init(enterMs: 800, returnMs: 0, moves: [
        "all": .init(x: [-0.5, 0.5, -0.5, 0], y: [-0.5, 0.5, -0.5, 0]),
      ])
    case .appearance:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "1": .init(r: [180], origin: (8, 8)),
      ])
    case .globe:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(sx: [-1, 1], origin: (8, 8)),
      ])
    case .waveform:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "1": .init(sy: [0.5, 1, 1, 1, 1], origin: (8, 8)),
        "2": .init(sy: [1, 0.5, 1, 1, 1], origin: (8, 8)),
        "3": .init(sy: [1, 1, 0.5, 1, 1], origin: (8, 8)),
        "4": .init(sy: [1, 1, 1, 0.5, 1], origin: (8, 8)),
        "5": .init(sy: [1, 1, 1, 1, 0.5], origin: (8, 8)),
      ])
    case .mic:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "0": .init(s: [1.06, 1], origin: (8, 5)),
        "a0": .init(a: [1], w: [1], restA: 0.0),
        "a1": .init(a: [1], w: [1], restA: 0.0),
      ])
    case .wand:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "0": .init(r: [-8, 5, 0], origin: (2.5, 13.5)),
        "1": .init(r: [-8, 5, 0], origin: (2.5, 13.5)),
        "2": .init(r: [0, 0, 90, 90], s: [1, 0.5, 1.15, 1], origin: (11, 5)),
      ])
    case .sparkles:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "0": .init(s: [0.75, 1.06, 1], origin: (6.78, 9.22)),
        "1": .init(r: [0, 0, 90, 90], s: [1, 0.4, 1.15, 1], origin: (11.75, 4.25)),
      ])
    case .keyboard:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(y: [0.5, 0, 0, 0]),
        "2": .init(y: [0, 0.5, 0, 0]),
        "3": .init(y: [0, 0, 0.5, 0]),
      ])
    case .keyboardPlus:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(y: [0.5, 0, 0, 0]),
        "2": .init(y: [0, 0.5, 0, 0]),
        "3": .init(y: [0, 0, 0.5, 0]),
        "badge": .init(r: [90], origin: (13, 12.2)),
      ])
    case .sliders:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "1": .init(x: [-3]),
        "2": .init(x: [3]),
      ])
    case .panelBottom:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(y: [2.5, 0, 0]),
      ])
    case .help:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(r: [-22, 8, 0], origin: (8, 12.375)),
        "2": .init(r: [-22, 8, 0], origin: (8, 12.375)),
      ])
    case .notes:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(sx: [0, 1, 1, 1], origin: (5, 5.875)),
        "2": .init(sx: [0, 0, 1, 1], origin: (5, 8.5)),
        "3": .init(sx: [0, 0, 0, 1], origin: (5, 11.125)),
      ])
    case .shield:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "all": .init(y: [1, -0.5, 0], s: [0.9, 1.04, 1], origin: (8, 15)),
        "1": .init(w: [0, 0, 1]),
      ])
    case .doc:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(x: [-0.5, 0]),
        "2": .init(x: [0.5, 0]),
      ])
    case .braces:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(x: [-0.5, 0]),
        "2": .init(x: [0.5, 0]),
      ])
    case .refresh:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "0": .init(w: [0, 1, 1]),
        "1": .init(s: [0.4, 0.4, 1], a: [0, 0, 1], origin: (12.243, 3.757)),
      ])
    case .key:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "all": .init(x: [0.75, 0.75, 0.75], sy: [1, 0.35, 1], origin: (8, 8)),
      ])
    case .server:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "2": .init(x: [1, 0]),
        "3": .init(a: [0.1, 1, 0.1, 1]),
      ])
    case .trash:
      return .init(enterMs: 480, returnMs: 360, moves: [
        "0": .init(y: [-0.25, -0.25], r: [-6, -6], origin: (2, 4)),
      ])
    case .check:
      return .init(enterMs: 480, returnMs: 0, moves: [
        "1": .init(w: [0, 1]),
      ])
    }
  }

  static func poses(for name: KubaiDuotoneName, at elapsedMs: Double) -> [String: KubaiLayerPose] {
    let spec = spec(for: name)
    let isReturning: Bool
    let progress: Double

    if elapsedMs < spec.enterMs {
      isReturning = false
      progress = easeOutBack(clamp(elapsedMs / spec.enterMs))
    } else if spec.returnMs > 0 && elapsedMs < spec.enterMs + spec.returnMs {
      isReturning = true
      progress = 1.0 - easeOutCubic(clamp((elapsedMs - spec.enterMs) / spec.returnMs))
    } else {
      return [:]
    }

    let clampedU = clamp(progress)
    var result: [String: KubaiLayerPose] = [:]
    for (layerID, mv) in spec.moves {
      var pose = KubaiLayerPose()
      pose.originX = mv.originX
      pose.originY = mv.originY
      if let x = mv.x { pose.x = sampleSeries(x, start: 0.0, u: progress) }
      if let y = mv.y { pose.y = sampleSeries(y, start: 0.0, u: progress) }
      if let r = mv.r { pose.r = sampleSeries(r, start: 0.0, u: progress) }
      if let s = mv.s { pose.s = sampleSeries(s, start: 1.0, u: progress) }
      if let sx = mv.sx { pose.sx = sampleSeries(sx, start: 1.0, u: progress) }
      if let sy = mv.sy { pose.sy = sampleSeries(sy, start: 1.0, u: progress) }
      if let a = mv.a {
        pose.a = clamp(sampleSeries(a, start: mv.restA, u: clampedU))
      } else if mv.restA < 1.0 {
        pose.a = mv.restA
      }
      if let w = mv.w {
        if isReturning && mv.restA > 0.5 {
          pose.w = 1.0
        } else {
          pose.w = clamp(sampleSeries(w, start: 0.0, u: clampedU))
        }
      }
      result[layerID] = pose
    }
    return result
  }
}

nonisolated enum KubaiDuotoneCatalog {
  static func layers(for name: KubaiDuotoneName) -> [KubaiVectorLayer] {
    switch name {
    case .user:
      return [
        .init(id: "0", circleCx: 8, cy: 5, r: 3, style: .fill),
        .init(id: "1", pathData: "M2 12.846C2 10.722 3.722 9 5.846 9L10.154 9C12.278 9 14 10.722 14 12.846C14 13.483 13.483 14 12.846 14L3.154 14C2.517 14 2 13.483 2 12.846Z", style: .secondaryFill),
      ]
    case .userCheck:
      return [
        .init(id: "0", circleCx: 8, cy: 5, r: 3, style: .fill),
        .init(id: "1", pathData: "M2 12.846C2 10.722 3.722 9 5.846 9L10.154 9C12.278 9 14 10.722 14 12.846C14 13.483 13.483 14 12.846 14L3.154 14C2.517 14 2 13.483 2 12.846Z", style: .secondaryFill),
        .init(id: "2", pathData: "M9.154 11.231L10.538 12.615L13.308 9.846", style: .stroke(widthFactor: 1.5)),
      ]
    case .cloud:
      return [
        .init(id: "0", circleCx: 11.25, cy: 6, r: 3.5, style: .fill),
        .init(id: "1", pathData: "M1 11C1 9.619 2.119 8.5 3.5 8.5L10 8.5C11.381 8.5 12.5 9.619 12.5 11C12.5 12.381 11.381 13.5 10 13.5L3.5 13.5C2.119 13.5 1 12.381 1 11ZM2.75 8.5A3.5 3.5 0 1 1 9.75 8.5A3.5 3.5 0 1 1 2.75 8.5Z", style: .secondaryFill),
      ]
    case .lock:
      return [
        .init(id: "0", pathData: "M4.75 7V5a3.25 3.25 0 0 1 6.5 0V7", style: .stroke(widthFactor: 1.5)),
        .init(id: "1", pathData: "M2 10.1C2 8.614 2 7.672 2.586 7.086C3.172 6.5 4.114 6.5 5.6 6.5L10.4 6.5C11.886 6.5 12.828 6.5 13.414 7.086C14 7.672 14 8.614 14 10.1L14 11.4C14 12.886 14 13.828 13.414 14.414C12.828 15 11.886 15 10.4 15L5.6 15C4.114 15 3.172 15 2.586 14.414C2 13.828 2 12.886 2 11.4Z", style: .secondaryFill),
        .init(id: "2", pathData: "M7.25 10C7.25 9.586 7.586 9.25 8 9.25C8.414 9.25 8.75 9.586 8.75 10L8.75 11.5C8.75 11.914 8.414 12.25 8 12.25C7.586 12.25 7.25 11.914 7.25 11.5Z", style: .fill),
      ]
    case .brush:
      return [
        .init(id: "0", pathData: "M2.626 13.374C1.845 12.593 1.845 11.327 2.626 10.546L4.641 8.53L7.47 11.359L5.454 13.374C4.673 14.155 3.407 14.155 2.626 13.374Z", style: .fill),
        .init(id: "1", pathData: "M6.762 9.237C6.275 8.75 6.275 7.958 6.762 7.47L11.854 2.378C12.342 1.891 13.134 1.891 13.621 2.378C14.109 2.866 14.109 3.658 13.621 4.146L8.53 9.237C8.042 9.725 7.25 9.725 6.762 9.237Z", style: .secondaryFill),
      ]
    case .appearance:
      return [
        .init(id: "0", circleCx: 8, cy: 8, r: 7, style: .secondaryFill),
        .init(id: "1", pathData: "M8 1A7 7 0 0 1 8 15Z", style: .fill),
      ]
    case .globe:
      return [
        .init(id: "0", circleCx: 8, cy: 8, r: 7, style: .secondaryFill),
        .init(id: "1", ellipseCx: 8, cy: 8, rx: 3, ry: 6.375, style: .stroke(widthFactor: 1.25)),
        .init(id: "2", pathData: "M1.625 8H14.375", style: .stroke(widthFactor: 1.25)),
      ]
    case .waveform:
      return [
        .init(id: "0", pathData: "M1 7C1 5.143 1 3.964 1.732 3.232C2.464 2.5 3.643 2.5 5.5 2.5L10.5 2.5C12.357 2.5 13.536 2.5 14.268 3.232C15 3.964 15 5.143 15 7L15 9C15 10.857 15 12.036 14.268 12.768C13.536 13.5 12.357 13.5 10.5 13.5L5.5 13.5C3.643 13.5 2.464 13.5 1.732 12.768C1 12.036 1 10.857 1 9Z", style: .secondaryFill),
        .init(id: "1", pathData: "M2.875 7.125C2.875 6.78 3.155 6.5 3.5 6.5C3.845 6.5 4.125 6.78 4.125 7.125L4.125 8.875C4.125 9.22 3.845 9.5 3.5 9.5C3.155 9.5 2.875 9.22 2.875 8.875Z", style: .fill),
        .init(id: "2", pathData: "M5.125 5.625C5.125 5.28 5.405 5 5.75 5C6.095 5 6.375 5.28 6.375 5.625L6.375 10.375C6.375 10.72 6.095 11 5.75 11C5.405 11 5.125 10.72 5.125 10.375Z", style: .fill),
        .init(id: "3", pathData: "M7.375 5.125C7.375 4.78 7.655 4.5 8 4.5C8.345 4.5 8.625 4.78 8.625 5.125L8.625 10.875C8.625 11.22 8.345 11.5 8 11.5C7.655 11.5 7.375 11.22 7.375 10.875Z", style: .fill),
        .init(id: "4", pathData: "M9.625 6.625C9.625 6.28 9.905 6 10.25 6C10.595 6 10.875 6.28 10.875 6.625L10.875 9.375C10.875 9.72 10.595 10 10.25 10C9.905 10 9.625 9.72 9.625 9.375Z", style: .fill),
        .init(id: "5", pathData: "M11.875 7.125C11.875 6.78 12.155 6.5 12.5 6.5C12.845 6.5 13.125 6.78 13.125 7.125L13.125 8.875C13.125 9.22 12.845 9.5 12.5 9.5C12.155 9.5 11.875 9.22 11.875 8.875Z", style: .fill),
      ]
    case .mic:
      return [
        .init(id: "0", pathData: "M4.5 4.5C4.5 2.567 6.067 1 8 1C9.933 1 11.5 2.567 11.5 4.5L11.5 6C11.5 7.933 9.933 9.5 8 9.5C6.067 9.5 4.5 7.933 4.5 6Z", style: .secondaryFill),
        .init(id: "1", pathData: "M2.75 4.75V6a5.25 5.25 0 0 0 10.5 0V4.75", style: .stroke(widthFactor: 1.25)),
        .init(id: "2", pathData: "M5 14.25C5 13.836 5.336 13.5 5.75 13.5L7.375 13.5L7.375 11L8.625 11L8.625 13.5L10.25 13.5C10.664 13.5 11 13.836 11 14.25C11 14.664 10.664 15 10.25 15L5.75 15C5.336 15 5 14.664 5 14.25Z", style: .fill),
        .init(id: "a0", pathData: "M1.75 0.75A4 4 0 0 0 1.75 3.5", style: .stroke(widthFactor: 1.25), restOpacity: 0.0),
        .init(id: "a1", pathData: "M14.25 0.75A4 4 0 0 1 14.25 3.5", style: .stroke(widthFactor: 1.25), restOpacity: 0.0),
      ]
    case .wand:
      return [
        .init(id: "0", pathData: "M2.273 13.728C2.273 13.728 1.87 13.325 1.87 12.755C1.87 12.185 2.273 11.783 2.273 11.783L7.23 6.826C7.767 6.289 8.637 6.289 9.174 6.826C9.711 7.363 9.711 8.233 9.174 8.77L4.217 13.727C4.217 13.727 3.815 14.13 3.245 14.13C2.675 14.13 2.273 13.728 2.273 13.728Z", style: .secondaryFill),
        .init(id: "1", pathData: "M2.273 13.728C2.273 13.728 1.87 13.325 1.87 12.755C1.87 12.185 2.273 11.783 2.273 11.783L7.23 6.826C7.767 6.289 8.637 6.289 9.174 6.826C9.711 7.363 9.711 8.233 9.174 8.77L4.217 13.727C4.217 13.727 3.815 14.13 3.245 14.13C2.675 14.13 2.273 13.728 2.273 13.728Z", style: .fill, clipPathData: "M4.818 6.939L8.707 3.05L12.95 7.293L9.061 11.182Z"),
        .init(id: "2", pathData: "M10.503 2.559A0.5 0.5 0 0 1 11.497 2.559A1.75 1.75 0 0 0 13.441 4.503A0.5 0.5 0 0 1 13.441 5.497A1.75 1.75 0 0 0 11.497 7.441A0.5 0.5 0 0 1 10.503 7.441A1.75 1.75 0 0 0 8.559 5.497A0.5 0.5 0 0 1 8.559 4.503A1.75 1.75 0 0 0 10.503 2.559Z", style: .fill),
      ]
    case .sparkles:
      return [
        .init(id: "0", pathData: "M6.041 5.101A0.75 0.75 0 0 1 7.519 5.101A2.917 2.917 0 0 0 10.899 8.481A0.75 0.75 0 0 1 10.899 9.959A2.917 2.917 0 0 0 7.519 13.339A0.75 0.75 0 0 1 6.041 13.339A2.917 2.917 0 0 0 2.661 9.959A0.75 0.75 0 0 1 2.661 8.481A2.917 2.917 0 0 0 6.041 5.101Z", style: .secondaryFill),
        .init(id: "1", pathData: "M11.25 2.483A0.5 0.5 0 0 1 12.25 2.483A1.313 1.313 0 0 0 13.517 3.75A0.5 0.5 0 0 1 13.517 4.75A1.313 1.313 0 0 0 12.25 6.017A0.5 0.5 0 0 1 11.25 6.017A1.313 1.313 0 0 0 9.983 4.75A0.5 0.5 0 0 1 9.983 3.75A1.313 1.313 0 0 0 11.25 2.483Z", style: .fill),
      ]
    case .keyboard:
      return [
        .init(id: "0", pathData: "M1 7C1 5.143 1 3.964 1.732 3.232C2.464 2.5 3.643 2.5 5.5 2.5L10.5 2.5C12.357 2.5 13.536 2.5 14.268 3.232C15 3.964 15 5.143 15 7L15 9C15 10.857 15 12.036 14.268 12.768C13.536 13.5 12.357 13.5 10.5 13.5L5.5 13.5C3.643 13.5 2.464 13.5 1.732 12.768C1 12.036 1 10.857 1 9Z", style: .secondaryFill),
        .init(id: "1", pathData: "M3.25 5.5A0.75 0.75 0 1 1 4.75 5.5A0.75 0.75 0 1 1 3.25 5.5ZM5.917 5.5A0.75 0.75 0 1 1 7.417 5.5A0.75 0.75 0 1 1 5.917 5.5ZM8.583 5.5A0.75 0.75 0 1 1 10.083 5.5A0.75 0.75 0 1 1 8.583 5.5ZM11.25 5.5A0.75 0.75 0 1 1 12.75 5.5A0.75 0.75 0 1 1 11.25 5.5Z", style: .fill),
        .init(id: "2", pathData: "M3.25 8A0.75 0.75 0 1 1 4.75 8A0.75 0.75 0 1 1 3.25 8ZM5.917 8A0.75 0.75 0 1 1 7.417 8A0.75 0.75 0 1 1 5.917 8ZM8.583 8A0.75 0.75 0 1 1 10.083 8A0.75 0.75 0 1 1 8.583 8ZM11.25 8A0.75 0.75 0 1 1 12.75 8A0.75 0.75 0 1 1 11.25 8Z", style: .fill),
        .init(id: "3", pathData: "M5.5 10.5C5.5 10.155 5.78 9.875 6.125 9.875L9.875 9.875C10.22 9.875 10.5 10.155 10.5 10.5C10.5 10.845 10.22 11.125 9.875 11.125L6.125 11.125C5.78 11.125 5.5 10.845 5.5 10.5Z", style: .fill),
      ]
    case .keyboardPlus:
      return [
        .init(id: "0", pathData: "M15 8.5V7C15 5.143 15 3.964 14.268 3.232C13.536 2.5 12.357 2.5 10.5 2.5L5.5 2.5C3.643 2.5 2.464 2.5 1.732 3.232C1 3.964 1 5.143 1 7L1 9C1 10.857 1 12.036 1.732 12.768C2.464 13.5 3.643 13.5 5.5 13.5H9.2", style: .secondaryFill),
        .init(id: "1", pathData: "M3.25 5.5A0.75 0.75 0 1 1 4.75 5.5A0.75 0.75 0 1 1 3.25 5.5ZM5.917 5.5A0.75 0.75 0 1 1 7.417 5.5A0.75 0.75 0 1 1 5.917 5.5ZM8.583 5.5A0.75 0.75 0 1 1 10.083 5.5A0.75 0.75 0 1 1 8.583 5.5ZM11.25 5.5A0.75 0.75 0 1 1 12.75 5.5A0.75 0.75 0 1 1 11.25 5.5Z", style: .fill),
        .init(id: "2", pathData: "M3.25 8A0.75 0.75 0 1 1 4.75 8A0.75 0.75 0 1 1 3.25 8ZM5.917 8A0.75 0.75 0 1 1 7.417 8A0.75 0.75 0 1 1 5.917 8Z", style: .fill),
        .init(id: "3", pathData: "M5.5 10.5C5.5 10.155 5.78 9.875 6.125 9.875L8.6 9.875C8.9 9.875 9.1 10.155 9.1 10.5C9.1 10.845 8.9 11.125 8.6 11.125L6.125 11.125C5.78 11.125 5.5 10.845 5.5 10.5Z", style: .fill),
        .init(id: "badge", pathData: "M13 10.2V14.2M11 12.2H15", style: .stroke(widthFactor: 1.6)),
      ]
    case .sliders:
      return [
        .init(id: "0", pathData: "M1 4.5C1 4.086 1.336 3.75 1.75 3.75L7 3.75M12 3.75L14.25 3.75C14.664 3.75 15 4.086 15 4.5C15 4.914 14.664 5.25 14.25 5.25L12 5.25M7 5.25L1.75 5.25C1.336 5.25 1 4.914 1 4.5ZM1 11.5C1 11.086 1.336 10.75 1.75 10.75L4 10.75M9 10.75L14.25 10.75C14.664 10.75 15 11.086 15 11.5C15 11.914 14.664 12.25 14.25 12.25L9 12.25M4 12.25L1.75 12.25C1.336 12.25 1 11.914 1 11.5Z", style: .fill),
        .init(id: "1", circleCx: 9.5, cy: 4.5, r: 2.5, style: .secondaryFill),
        .init(id: "2", circleCx: 6.5, cy: 11.5, r: 2.5, style: .secondaryFill),
      ]
    case .panelBottom:
      return [
        .init(id: "0", pathData: "M1 7.4C1 5.171 1 3.757 1.879 2.879C2.757 2 4.171 2 6.4 2L9.6 2C11.829 2 13.243 2 14.121 2.879C15 3.757 15 5.171 15 7.4L15 8.6C15 10.829 15 12.243 14.121 13.121C13.243 14 11.829 14 9.6 14L6.4 14C4.171 14 2.757 14 1.879 13.121C1 12.243 1 10.829 1 8.6Z", style: .secondaryFill),
        .init(id: "1", pathData: "M1 10.5L15 10.5C15 10.829 15 12.243 14.121 13.121C13.243 14 11.829 14 11.5 14L4.5 14C4.171 14 2.757 14 1.879 13.121C1 12.243 1 10.829 1 10.5Z", style: .fill),
      ]
    case .help:
      return [
        .init(id: "0", circleCx: 8, cy: 8, r: 7, style: .secondaryFill),
        .init(id: "1", pathData: "M6 6.375A2 2 0 0 1 10 6.375A1 1 0 0 1 9 7.375A1 1 0 0 0 8 8.375", style: .stroke(widthFactor: 1.5)),
        .init(id: "2", circleCx: 8, cy: 11.25, r: 1.125, style: .fill),
      ]
    case .notes:
      return [
        .init(id: "0", pathData: "M2 4.6C2 3.114 2 2.172 2.586 1.586C3.172 1 4.114 1 5.6 1L10.4 1C11.886 1 12.828 1 13.414 1.586C14 2.172 14 3.114 14 4.6L14 11.4C14 12.886 14 13.828 13.414 14.414C12.828 15 11.886 15 10.4 15L5.6 15C4.114 15 3.172 15 2.586 14.414C2 13.828 2 12.886 2 11.4Z", style: .secondaryFill),
        .init(id: "1", pathData: "M5 5.875C5 5.53 5.28 5.25 5.625 5.25L10.375 5.25C10.72 5.25 11 5.53 11 5.875C11 6.22 10.72 6.5 10.375 6.5L5.625 6.5C5.28 6.5 5 6.22 5 5.875Z", style: .fill),
        .init(id: "2", pathData: "M5 8.5C5 8.155 5.28 7.875 5.625 7.875L10.375 7.875C10.72 7.875 11 8.155 11 8.5C11 8.845 10.72 9.125 10.375 9.125L5.625 9.125C5.28 9.125 5 8.845 5 8.5Z", style: .fill),
        .init(id: "3", pathData: "M5 11.125C5 10.78 5.28 10.5 5.625 10.5L7.875 10.5C8.22 10.5 8.5 10.78 8.5 11.125C8.5 11.47 8.22 11.75 7.875 11.75L5.625 11.75C5.28 11.75 5 11.47 5 11.125Z", style: .fill),
      ]
    case .shield:
      return [
        .init(id: "0", pathData: "M2 5.968L2 4.6C2 3.114 2 2.172 2.586 1.586C3.172 1 4.114 1 5.6 1L10.4 1C11.886 1 12.828 1 13.414 1.586C14 2.172 14 3.114 14 4.6L14 5.968A10 10 0 0 1 8.571 14.862A1.25 1.25 0 0 1 7.429 14.862A10 10 0 0 1 2 5.968Z", style: .secondaryFill),
        .init(id: "1", pathData: "M5.5 7.75L7.25 9.5L10.5 6.25", style: .stroke(widthFactor: 1.5)),
      ]
    case .doc:
      return [
        .init(id: "0", pathData: "M2 4.6C2 3.114 2 2.172 2.586 1.586C3.172 1 4.114 1 5.6 1L10.4 1C11.886 1 12.828 1 13.414 1.586C14 2.172 14 3.114 14 4.6L14 11.4C14 12.886 14 13.828 13.414 14.414C12.828 15 11.886 15 10.4 15L5.6 15C4.114 15 3.172 15 2.586 14.414C2 13.828 2 12.886 2 11.4Z", style: .secondaryFill),
        .init(id: "1", pathData: "M6.75 6L4.75 8L6.75 10", style: .stroke(widthFactor: 1.5)),
        .init(id: "2", pathData: "M9.25 6L11.25 8L9.25 10", style: .stroke(widthFactor: 1.5)),
      ]
    case .braces:
      return [
        .init(id: "0", pathData: "M2 6.5C2 4.643 2 3.464 2.732 2.732C3.464 2 4.643 2 6.5 2L9.5 2C11.357 2 12.536 2 13.268 2.732C14 3.464 14 4.643 14 6.5L14 9.5C14 11.357 14 12.536 13.268 13.268C12.536 14 11.357 14 9.5 14L6.5 14C4.643 14 3.464 14 2.732 13.268C2 12.536 2 11.357 2 9.5Z", style: .secondaryFill),
        .init(id: "1", pathData: "M6.75 4.75A1 1 0 0 0 5.75 5.75V7A1 1 0 0 1 4.75 8A1 1 0 0 1 5.75 9V10.25A1 1 0 0 0 6.75 11.25", style: .stroke(widthFactor: 1.25)),
        .init(id: "2", pathData: "M9.25 4.75A1 1 0 0 1 10.25 5.75V7A1 1 0 0 0 11.25 8A1 1 0 0 0 10.25 9V10.25A1 1 0 0 1 9.25 11.25", style: .stroke(widthFactor: 1.25)),
      ]
    case .refresh:
      return [
        .init(id: "0", pathData: "M13.909 9.042A6 6 0 1 1 12.243 3.757", style: .secondaryStroke(widthFactor: 2.0)),
        .init(id: "1", pathData: "M14.911 4.777C14.943 5.343 14.971 5.853 14.655 6.169C14.339 6.485 13.829 6.457 13.263 6.425C12.129 6.363 11.354 6.32 11.123 5.714C10.891 5.109 11.44 4.56 12.243 3.757C13.046 2.954 13.595 2.405 14.2 2.637C14.806 2.868 14.849 3.643 14.911 4.777Z", style: .fill),
      ]
    case .key:
      return [
        .init(id: "0", pathData: "M7.5 6.75L13.2 6.75C13.943 6.75 14.414 6.75 14.707 7.043C15 7.336 15 7.807 15 8.55L15 11.25C15 11.472 15 11.707 14.854 11.854C14.707 12 14.472 12 14.25 12C14.028 12 13.793 12 13.646 11.854C13.5 11.707 13.5 11.472 13.5 11.25L13.5 9.25L12.5 9.25L12.5 11.25C12.5 11.472 12.5 11.707 12.354 11.854C12.207 12 11.972 12 11.75 12C11.528 12 11.293 12 11.146 11.854C11 11.707 11 11.472 11 11.25L11 9.25L7.5 9.25Z", style: .fill),
        .init(id: "1", circleCx: 5, cy: 8, r: 2.75, style: .secondaryStroke(widthFactor: 2.5)),
      ]
    case .server:
      return [
        .init(id: "0", pathData: "M1 7.4C1 5.171 1 3.757 1.879 2.879C2.757 2 4.171 2 6.4 2L9.6 2C11.829 2 13.243 2 14.121 2.879C15 3.757 15 5.171 15 7.4L15 7.5L1 7.5Z", style: .secondaryFill),
        .init(id: "1", pathData: "M1 8.5L15 8.5L15 8.6C15 10.829 15 12.243 14.121 13.121C13.243 14 11.829 14 9.6 14L6.4 14C4.171 14 2.757 14 1.879 13.121C1 12.243 1 10.829 1 8.6Z", style: .secondaryFill),
        .init(id: "2", pathData: "M4 4.75C4 4.405 4.28 4.125 4.625 4.125L7.375 4.125C7.72 4.125 8 4.405 8 4.75C8 5.095 7.72 5.375 7.375 5.375L4.625 5.375C4.28 5.375 4 5.095 4 4.75ZM4 11.25C4 10.905 4.28 10.625 4.625 10.625L7.375 10.625C7.72 10.625 8 10.905 8 11.25C8 11.595 7.72 11.875 7.375 11.875L4.625 11.875C4.28 11.875 4 11.595 4 11.25Z", style: .fill),
        .init(id: "3", pathData: "M11.625 4.75A0.625 0.625 0 1 1 12.875 4.75A0.625 0.625 0 1 1 11.625 4.75ZM11.625 11.25A0.625 0.625 0 1 1 12.875 11.25A0.625 0.625 0 1 1 11.625 11.25Z", style: .fill),
      ]
    case .trash:
      return [
        .init(id: "0", pathData: "M2 3.25C2 3.134 2 2.851 2.176 2.676C2.351 2.5 2.634 2.5 2.75 2.5L6.5 2.5L6.5 2.08C6.5 1.634 6.5 1.351 6.676 1.176C6.851 1 7.134 1 7.58 1L8.42 1C8.866 1 9.149 1 9.324 1.176C9.5 1.351 9.5 1.634 9.5 2.08L9.5 2.5L13.25 2.5C13.366 2.5 13.649 2.5 13.824 2.676C14 2.851 14 3.134 14 3.25C14 3.366 14 3.649 13.824 3.824C13.649 4 13.366 4 13.25 4L2.75 4C2.634 4 2.351 4 2.176 3.824C2 3.649 2 3.366 2 3.25Z", style: .fill),
        .init(id: "1", pathData: "M3 6.8C3 6.057 3 5.586 3.293 5.293C3.586 5 4.057 5 4.8 5L11.2 5C11.943 5 12.414 5 12.707 5.293C13 5.586 13 6.057 13 6.8L13 10.5C13 12.357 13 13.536 12.268 14.268C11.536 15 10.357 15 8.5 15L7.5 15C5.643 15 4.464 15 3.732 14.268C3 13.536 3 12.357 3 10.5Z", style: .secondaryFill),
        .init(id: "2", pathData: "M6.25 8.125C6.25 7.78 6.53 7.5 6.875 7.5C7.22 7.5 7.5 7.78 7.5 8.125L7.5 11.875C7.5 12.22 7.22 12.5 6.875 12.5C6.53 12.5 6.25 12.22 6.25 11.875ZM8.75 8.125C8.75 7.78 9.03 7.5 9.375 7.5C9.72 7.5 10 7.78 10 8.125L10 11.875C10 12.22 9.72 12.5 9.375 12.5C9.03 12.5 8.75 12.22 8.75 11.875Z", style: .fill),
      ]
    case .check:
      return [
        .init(id: "0", circleCx: 8, cy: 8, r: 7, style: .secondaryFill),
        .init(id: "1", pathData: "M5.25 7.75L7.25 9.75L10.75 6.25", style: .stroke(widthFactor: 1.5)),
      ]
    }
  }
}

/// Official Kubai Duotone 16×16 two-tone icon scaled to iOS 26 Settings `29×29pt` visual weight.
struct KubaiDuotoneIcon: View {
  let name: KubaiDuotoneName
  let tint: Color
  var size: CGFloat = 29
  var pulseTrigger: Int = 0

  @State private var animStart: Date?
  @State private var stopTask: Task<Void, Never>?
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(_ name: KubaiDuotoneName, tint: Color, size: CGFloat = 29, pulseTrigger: Int = 0) {
    self.name = name
    self.tint = tint
    self.size = size
    self.pulseTrigger = pulseTrigger
  }

  private var secondaryOpacity: Double {
    colorScheme == .dark ? 0.36 : 0.28
  }

  private var keyedLayers: [KeyedKubaiLayer] {
    KubaiDuotoneCatalog.layers(for: name).enumerated().map { offset, layer in
      KeyedKubaiLayer(id: "\(name.rawValue)-\(layer.layerID)-\(offset)", offset: offset, layer: layer)
    }
  }

  private var totalDurationMs: Double {
    KubaiDuotoneAnimationEngine.spec(for: name).totalDurationMs
  }

  var body: some View {
    let iconSize = size * 0.72
    let scale = iconSize / 16.0
    let durationMs = totalDurationMs

    Group {
      if let start = animStart, !reduceMotion {
        TimelineView(.animation) { timeline in
          let ms = max(0.0, timeline.date.timeIntervalSince(start) * 1000.0)
          let elapsedMs: Double? = ms < durationMs ? ms : nil
          let poses = elapsedMs.map { KubaiDuotoneAnimationEngine.poses(for: name, at: $0) } ?? [:]
          let allPose = poses["all"] ?? .identity

          duotoneLayersView(poses: poses, isAnimating: elapsedMs != nil, iconSize: iconSize, scale: scale)
            .frame(width: iconSize, height: iconSize)
            .modifier(KubaiPoseModifier(pose: allPose, viewBoxSize: 16.0, renderSize: iconSize))
            .frame(width: size, height: size)
        }
      } else {
        duotoneLayersView(poses: [:], isAnimating: false, iconSize: iconSize, scale: scale)
          .frame(width: iconSize, height: iconSize)
          .frame(width: size, height: size)
      }
    }
    .onChange(of: name) { _ in
      stopAnimation()
    }
    .onChange(of: pulseTrigger) { _ in
      guard !reduceMotion else { return }
      triggerAnimation()
    }
    .onChange(of: reduceMotion) { reduced in
      if reduced { stopAnimation() }
    }
    .onDisappear {
      stopAnimation()
    }
  }

  @ViewBuilder
  private func duotoneLayersView(
    poses: [String: KubaiLayerPose],
    isAnimating: Bool,
    iconSize: CGFloat,
    scale: CGFloat
  ) -> some View {
    if isAnimating && name == .sliders {
      animatedDuotoneSlidersView(poses: poses, iconSize: iconSize)
    } else if name == .panelBottom {
      duotonePanelBottomView(poses: poses, isAnimating: isAnimating, iconSize: iconSize, scale: scale)
    } else {
      ZStack {
        ForEach(keyedLayers) { item in
          let pose = poses[item.layer.layerID] ?? .identity
          duotoneLayerView(item: item, pose: pose, isAnimating: isAnimating, iconSize: iconSize, scale: scale)
        }
      }
    }
  }

  @ViewBuilder
  private func animatedDuotoneSlidersView(poses: [String: KubaiLayerPose], iconSize: CGFloat) -> some View {
    let k1Pose = poses["1"] ?? .identity
    let k2Pose = poses["2"] ?? .identity
    let tracksPath = "M1 4.5C1 4.086 1.336 3.75 1.75 3.75L14.25 3.75C14.664 3.75 15 4.086 15 4.5C15 4.914 14.664 5.25 14.25 5.25L1.75 5.25C1.336 5.25 1 4.914 1 4.5ZM1 11.5C1 11.086 1.336 10.75 1.75 10.75L14.25 10.75C14.664 10.75 15 11.086 15 11.5C15 11.914 14.664 12.25 14.25 12.25L1.75 12.25C1.336 12.25 1 11.914 1 11.5Z"

    ZStack {
      ZStack {
        KubaiSVGShape(pathData: tracksPath, viewBoxSize: 16)
          .fill(tint)
        KubaiSVGShape(geometry: .ellipse(cx: 9.5, cy: 4.5, rx: 3.1, ry: 3.1), viewBoxSize: 16)
          .fill(Color.black)
          .modifier(KubaiPoseModifier(pose: k1Pose, viewBoxSize: 16.0, renderSize: iconSize))
          .blendMode(.destinationOut)
        KubaiSVGShape(geometry: .ellipse(cx: 6.5, cy: 11.5, rx: 3.1, ry: 3.1), viewBoxSize: 16)
          .fill(Color.black)
          .modifier(KubaiPoseModifier(pose: k2Pose, viewBoxSize: 16.0, renderSize: iconSize))
          .blendMode(.destinationOut)
      }
      .compositingGroup()

      KubaiSVGShape(geometry: .ellipse(cx: 9.5, cy: 4.5, rx: 2.5, ry: 2.5), viewBoxSize: 16)
        .fill(tint.opacity(secondaryOpacity))
        .modifier(KubaiPoseModifier(pose: k1Pose, viewBoxSize: 16.0, renderSize: iconSize))

      KubaiSVGShape(geometry: .ellipse(cx: 6.5, cy: 11.5, rx: 2.5, ry: 2.5), viewBoxSize: 16)
        .fill(tint.opacity(secondaryOpacity))
        .modifier(KubaiPoseModifier(pose: k2Pose, viewBoxSize: 16.0, renderSize: iconSize))
    }
  }

  @ViewBuilder
  private func duotonePanelBottomView(
    poses: [String: KubaiLayerPose],
    isAnimating: Bool,
    iconSize: CGFloat,
    scale: CGFloat
  ) -> some View {
    let layers = keyedLayers
    let framePath = "M1 7.4C1 5.171 1 3.757 1.879 2.879C2.757 2 4.171 2 6.4 2L9.6 2C11.829 2 13.243 2 14.121 2.879C15 3.757 15 5.171 15 7.4L15 8.6C15 10.829 15 12.243 14.121 13.121C13.243 14 11.829 14 9.6 14L6.4 14C4.171 14 2.757 14 1.879 13.121C1 12.243 1 10.829 1 8.6Z"
    ZStack {
      ForEach(layers) { item in
        let pose = poses[item.layer.layerID] ?? .identity
        if item.layer.layerID == "1" {
          duotoneLayerView(item: item, pose: pose, isAnimating: isAnimating, iconSize: iconSize, scale: scale)
            .clipShape(KubaiSVGShape(pathData: framePath, viewBoxSize: 16))
        } else {
          duotoneLayerView(item: item, pose: pose, isAnimating: isAnimating, iconSize: iconSize, scale: scale)
        }
      }
    }
  }

  @ViewBuilder
  private func duotoneLayerView(
    item: KeyedKubaiLayer,
    pose: KubaiLayerPose,
    isAnimating: Bool,
    iconSize: CGFloat,
    scale: CGFloat
  ) -> some View {
    let shape = KubaiSVGShape(geometry: item.layer.geometry, viewBoxSize: 16)
    let resolvedAlpha = isAnimating ? (pose.a ?? item.layer.restOpacity) : item.layer.restOpacity
    let trimProgress = isAnimating ? pose.w : nil
    let trimVisibleOpacity: Double = {
      guard let w = trimProgress else { return 1.0 }
      return w < 0.02 ? 0.0 : 1.0
    }()

    let rendered = Group {
      switch item.layer.style {
      case .fill:
        shape.fill(tint)
      case .secondaryFill:
        shape.fill(tint.opacity(secondaryOpacity))
      case .stroke(let factor):
        if let w = trimProgress {
          shape
            .trim(from: 0, to: CGFloat(min(1.0, max(0.0, w))))
            .stroke(tint, style: StrokeStyle(lineWidth: factor * scale, lineCap: .round, lineJoin: .round))
            .opacity(trimVisibleOpacity)
        } else {
          shape
            .stroke(tint, style: StrokeStyle(lineWidth: factor * scale, lineCap: .round, lineJoin: .round))
        }
      case .secondaryStroke(let factor):
        if let w = trimProgress {
          shape
            .trim(from: 0, to: CGFloat(min(1.0, max(0.0, w))))
            .stroke(tint.opacity(secondaryOpacity), style: StrokeStyle(lineWidth: factor * scale, lineCap: .round, lineJoin: .round))
            .opacity(trimVisibleOpacity)
        } else {
          shape
            .stroke(tint.opacity(secondaryOpacity), style: StrokeStyle(lineWidth: factor * scale, lineCap: .round, lineJoin: .round))
        }
      }
    }

    if let clipPath = item.layer.clipPathData {
      rendered
        .clipShape(KubaiSVGShape(pathData: clipPath, viewBoxSize: 16))
        .opacity(min(1.0, max(0.0, resolvedAlpha)))
        .modifier(KubaiPoseModifier(pose: pose, viewBoxSize: 16.0, renderSize: iconSize))
    } else {
      rendered
        .opacity(min(1.0, max(0.0, resolvedAlpha)))
        .modifier(KubaiPoseModifier(pose: pose, viewBoxSize: 16.0, renderSize: iconSize))
    }
  }

  private func triggerAnimation() {
    guard !reduceMotion else { return }
    stopTask?.cancel()
    let durationMs = totalDurationMs
    animStart = Date()
    stopTask = Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(Int(ceil(durationMs)) + 40))
      guard !Task.isCancelled else { return }
      animStart = nil
    }
  }

  private func stopAnimation() {
    stopTask?.cancel()
    stopTask = nil
    animStart = nil
  }
}

// MARK: - Kubai SVG Rasterizer (Native Tab Bar / Native Menu)

/// Rasterizes the exact Kubai SVG path catalog into a template UIImage so native UIKit
/// surfaces (UITabBar, UIMenu) use the same vector artwork as SwiftUI `KubaiLineIcon`.
@MainActor
enum KubaiIconRasterizer {
  private static var cache: [String: UIImage] = [:]

  static func image(
    for name: KubaiLineName,
    size: CGFloat = 24,
    strokeWidth: CGFloat = 1.85
  ) -> UIImage {
    let key = "\(name.rawValue)-\(size)-\(strokeWidth)"
    if let cached = cache[key] { return cached }
    let format = UIGraphicsImageRendererFormat()
    format.scale = 3
    format.opaque = false
    let renderer = UIGraphicsImageRenderer(size: CGSize(width: size, height: size), format: format)
    let image = renderer.image { context in
      let cg = context.cgContext
      let scale = size / 24.0
      cg.scaleBy(x: scale, y: scale)
      cg.setAllowsAntialiasing(true)
      cg.setShouldAntialias(true)
      let black = UIColor.black.cgColor
      for layer in KubaiLineCatalog.layers(for: name) {
        let opacity = CGFloat(layer.restOpacity)
        guard opacity > 0.01 else { continue }
        cg.saveGState()
        cg.setAlpha(opacity)
        let path = layer.geometry.cgPath
        switch layer.style {
        case .fill, .secondaryFill:
          cg.addPath(path)
          cg.setFillColor(black)
          cg.fillPath()
        case .stroke(let widthFactor), .secondaryStroke(let widthFactor):
          cg.addPath(path)
          cg.setStrokeColor(black)
          cg.setLineWidth((strokeWidth / scale) * widthFactor)
          cg.setLineCap(.round)
          cg.setLineJoin(.round)
          cg.strokePath()
        }
        cg.restoreGState()
      }
    }
    let template = image.withRenderingMode(.alwaysTemplate)
    cache[key] = template
    return template
  }
}
