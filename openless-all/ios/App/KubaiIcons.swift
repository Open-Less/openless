import SwiftUI

/// Official Kubai Line outline SVG glyphs & keyframe transforms ported verbatim
/// from the OpenLess Mobile UI & Motion Design Specification (v50, `KUBAI_LINE.outline`
/// and `ICON_PATHS`, `viewBox="0 0 24 24"`, `stroke-width="1.85"`, round caps/joins).
enum KubaiGlyph: String, CaseIterable, Hashable {
  case plus
  case xmark
  case grid        // 风格市场 (4 rounded tiles, staggered 70ms scale)
  case translate   // 翻译 (5-stroke calligraphic/A draw, staggered 110ms)
  case clock       // 历史 (arc/head -25° kick + -360° hands rotation)
  case badgePlus   // 导入风格包 (list lines + plus badge)
  case book        // 词典 / 添加词条
  case sparkles    // 风格
  case home        // 概览
  case gear        // 设置
  case more        // 更多 (3 iterative dots)
  case trash       // 清空 / 移除 (hinged lid lift)
  case check       // 选中 / 确认 (stroke draw)
  case search      // 搜索
  case checklist   // 选择管理
}

/// Renders an official `KUBAI_LINE.outline` SVG glyph in SwiftUI with optional
/// deterministic enter/pulse keyframe animations matching `KubaiEngine` timings.
struct KubaiIconView: View {
  let glyph: KubaiGlyph
  var size: CGFloat = 20
  var lineWidth: CGFloat = 1.85
  var rotationDegrees: Double = 0
  /// Incrementing this trigger plays the official `KubaiEngine` keyframe sequence once
  /// (ignored automatically when Reduce Motion is enabled).
  var pulseTrigger: Int = 0
  /// Optional staggered entrance delay (in seconds) for `KubaiEngine.playWave` (menu items).
  var waveDelay: Double = 0

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var phase: CGFloat = 1
  @State private var animTask: Task<Void, Never>?

  private var strokeStyle: StrokeStyle {
    let scale = size / 24.0
    return StrokeStyle(lineWidth: lineWidth * scale, lineCap: .round, lineJoin: .round)
  }

  var body: some View {
    ZStack {
      content
    }
    .frame(width: size, height: size)
    .rotationEffect(.degrees(rotationDegrees))
    .accessibilityHidden(true)
    .onChange(of: pulseTrigger) { _ in
      playKeyframeSequence(delay: 0)
    }
    .onAppear {
      if waveDelay > 0 && !reduceMotion {
        playKeyframeSequence(delay: waveDelay)
      }
    }
    .onDisappear {
      animTask?.cancel()
    }
  }

  private func playKeyframeSequence(delay: Double) {
    animTask?.cancel()
    guard !reduceMotion else {
      phase = 1
      return
    }
    animTask = Task { @MainActor in
      if delay > 0 {
        try? await Task.sleep(for: .milliseconds(Int((delay * 1000).rounded())))
        guard !Task.isCancelled else { return }
      }
      phase = 0
      withAnimation(.spring(response: 0.44, dampingFraction: 0.72)) {
        phase = 1
      }
    }
  }

  @ViewBuilder
  private var content: some View {
    switch glyph {
    case .plus:
      // Source: KUBAI_LINE.outline.plus — M12 4L12 20M4 12L20 12; fx rotate +90° around (12,12)
      KubaiPathShape(elements: [
        .move(to: CGPoint(x: 12, y: 4)), .line(to: CGPoint(x: 12, y: 20)),
        .move(to: CGPoint(x: 4, y: 12)), .line(to: CGPoint(x: 20, y: 12)),
      ])
      .stroke(style: strokeStyle)
      .rotationEffect(.degrees(phase < 1 ? (1 - phase) * -90 : 0))

    case .xmark:
      // Source: KUBAI_LINE.outline.xmark — M6 6L18 18M18 6L6 18; fx rotate +90° around (12,12)
      KubaiPathShape(elements: [
        .move(to: CGPoint(x: 6, y: 6)), .line(to: CGPoint(x: 18, y: 18)),
        .move(to: CGPoint(x: 18, y: 6)), .line(to: CGPoint(x: 6, y: 18)),
      ])
      .stroke(style: strokeStyle)
      .rotationEffect(.degrees(phase < 1 ? (1 - phase) * -90 : 0))

    case .grid:
      // Source: KUBAI_LINE.outline.grid — t0..t3 6x6 rounded rects (4..10, 14..20, rx 1.8)
      // fx: keys on [t0, t1, t2, t3] with 70ms stagger, scale [0.86, 1.03] -> 1.0
      ZStack {
        ForEach(0..<4, id: \.self) { idx in
          let col = CGFloat(idx % 2)
          let row = CGFloat(idx / 2)
          let tilePhase = staggeredProgress(phase, index: idx, total: 4, spread: 0.36)
          let scale = 1.0 - (1.0 - tilePhase) * 0.14
          KubaiRoundedRectShape(x: 4 + col * 10, y: 4 + row * 10, width: 6, height: 6, cornerRadius: 1.8)
            .stroke(style: strokeStyle)
            .scaleEffect(scale)
        }
      }

    case .translate:
      // Source: KUBAI_LINE.outline.translate — dot, bar, pie, na, A; fx draw stagger 110ms
      let p0 = staggeredProgress(phase, index: 0, total: 5, spread: 0.48)
      let p1 = staggeredProgress(phase, index: 1, total: 5, spread: 0.48)
      let p2 = staggeredProgress(phase, index: 2, total: 5, spread: 0.48)
      let p3 = staggeredProgress(phase, index: 3, total: 5, spread: 0.48)
      let p4 = staggeredProgress(phase, index: 4, total: 5, spread: 0.48)
      ZStack {
        KubaiPathShape(elements: [.move(to: CGPoint(x: 9, y: 3)), .line(to: CGPoint(x: 9, y: 6))])
          .trim(from: 0, to: max(0.01, p0)).stroke(style: strokeStyle)
        KubaiPathShape(elements: [.move(to: CGPoint(x: 3, y: 6)), .line(to: CGPoint(x: 15, y: 6))])
          .trim(from: 0, to: max(0.01, p1)).stroke(style: strokeStyle)
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 12.5, y: 6)),
          .curve(to: CGPoint(x: 3.25, y: 16.5), control1: CGPoint(x: 11, y: 9.5), control2: CGPoint(x: 8, y: 13.6)),
        ])
        .trim(from: 0, to: max(0.01, p2)).stroke(style: strokeStyle)
        KubaiPathShape(elements: [.move(to: CGPoint(x: 5.75, y: 9.5)), .line(to: CGPoint(x: 11, y: 14.75))])
          .trim(from: 0, to: max(0.01, p3)).stroke(style: strokeStyle)
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 12.5, y: 21)),
          .line(to: CGPoint(x: 16.75, y: 11)),
          .line(to: CGPoint(x: 21, y: 21)),
          .move(to: CGPoint(x: 14.2, y: 17)),
          .line(to: CGPoint(x: 19.3, y: 17)),
        ])
        .trim(from: 0, to: max(0.01, p4)).stroke(style: strokeStyle)
      }

    case .clock:
      // Source: KUBAI_LINE.outline.clock — arc + head (fx -25°, scale 0.94) + min/hour hands (fx -360°)
      ZStack {
        KubaiClockRingShape()
          .stroke(style: strokeStyle)
          .rotationEffect(.degrees(phase < 1 ? (1 - phase) * -25 : 0))
          .scaleEffect(phase < 1 ? 0.94 + 0.06 * phase : 1.0)
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 12, y: 12.375)), .line(to: CGPoint(x: 12, y: 8.125)),
          .move(to: CGPoint(x: 12, y: 12.375)), .line(to: CGPoint(x: 15.312, y: 14.287)),
        ])
        .stroke(style: strokeStyle)
        .rotationEffect(
          .degrees(phase < 1 ? (1 - phase) * -180 : 0),
          anchor: UnitPoint(x: 12.0 / 24.0, y: 12.375 / 24.0)
        )
      }

    case .badgePlus:
      // Source: ICON_PATHS.badgePlus — M4 7h9M4 12h7M4 17h5M17 11v6M14 14h6
      ZStack {
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 4, y: 7)), .line(to: CGPoint(x: 13, y: 7)),
          .move(to: CGPoint(x: 4, y: 12)), .line(to: CGPoint(x: 11, y: 12)),
          .move(to: CGPoint(x: 4, y: 17)), .line(to: CGPoint(x: 9, y: 17)),
        ])
        .trim(from: 0, to: max(0.05, phase)).stroke(style: strokeStyle)
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 17, y: 11)), .line(to: CGPoint(x: 17, y: 17)),
          .move(to: CGPoint(x: 14, y: 14)), .line(to: CGPoint(x: 20, y: 14)),
        ])
        .stroke(style: strokeStyle)
        .scaleEffect(0.82 + 0.18 * phase, anchor: UnitPoint(x: 17.0 / 24.0, y: 14.0 / 24.0))
      }

    case .book:
      // Source: KUBAI_LINE.outline.book — open spreads + central spine
      let leafScale = 0.85 + 0.15 * phase
      KubaiBookShape()
        .stroke(style: strokeStyle)
        .scaleEffect(x: leafScale, y: 1, anchor: .center)

    case .sparkles:
      // Source: KUBAI_LINE.outline.sparkles — big outline star + small filled star
      ZStack {
        KubaiBigSparkleShape()
          .stroke(style: strokeStyle)
          .scaleEffect(0.84 + 0.16 * phase, anchor: UnitPoint(x: 11.0 / 24.0, y: 13.0 / 24.0))
        KubaiSmallSparkleShape()
          .fill()
          .scaleEffect(0.75 + 0.25 * phase, anchor: UnitPoint(x: 19.0 / 24.0, y: 5.0 / 24.0))
      }

    case .home:
      // House outline aligned with 24x24 1.85pt Kubai geometry
      KubaiPathShape(elements: [
        .move(to: CGPoint(x: 3.75, y: 10.5)),
        .line(to: CGPoint(x: 12, y: 3.75)),
        .line(to: CGPoint(x: 20.25, y: 10.5)),
        .move(to: CGPoint(x: 5.5, y: 9.2)),
        .line(to: CGPoint(x: 5.5, y: 19.25)),
        .curve(to: CGPoint(x: 7, y: 20.75), control1: CGPoint(x: 5.5, y: 20.08), control2: CGPoint(x: 6.17, y: 20.75)),
        .line(to: CGPoint(x: 17, y: 20.75)),
        .curve(to: CGPoint(x: 18.5, y: 19.25), control1: CGPoint(x: 17.83, y: 20.75), control2: CGPoint(x: 18.5, y: 20.08)),
        .line(to: CGPoint(x: 18.5, y: 9.2)),
      ])
      .stroke(style: strokeStyle)

    case .gear:
      // Source: ICON_PATHS.gear + KUBAI_LINE.outline.gear hole r=2.625
      ZStack {
        KubaiCircleShape(cx: 12, cy: 12, r: 2.625).stroke(style: strokeStyle)
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 12, y: 4)), .line(to: CGPoint(x: 12, y: 6.2)),
          .move(to: CGPoint(x: 12, y: 17.8)), .line(to: CGPoint(x: 12, y: 20)),
          .move(to: CGPoint(x: 4, y: 12)), .line(to: CGPoint(x: 6.2, y: 12)),
          .move(to: CGPoint(x: 17.8, y: 12)), .line(to: CGPoint(x: 20, y: 12)),
          .move(to: CGPoint(x: 6.3, y: 6.3)), .line(to: CGPoint(x: 7.9, y: 7.9)),
          .move(to: CGPoint(x: 16.1, y: 16.1)), .line(to: CGPoint(x: 17.7, y: 17.7)),
          .move(to: CGPoint(x: 17.7, y: 6.3)), .line(to: CGPoint(x: 16.1, y: 7.9)),
          .move(to: CGPoint(x: 7.9, y: 16.1)), .line(to: CGPoint(x: 6.3, y: 17.7)),
        ])
        .stroke(style: strokeStyle)
        KubaiCircleShape(cx: 12, cy: 12, r: 6.3).stroke(style: strokeStyle)
      }
      .rotationEffect(.degrees(phase < 1 ? (1 - phase) * 90 : 0))

    case .more:
      // Source: KUBAI_LINE.outline.more — d0 (cx=5), d1 (cx=12), d2 (cx=19), r=1.8
      ZStack {
        ForEach(0..<3, id: \.self) { idx in
          let p = staggeredProgress(phase, index: idx, total: 3, spread: 0.4)
          KubaiCircleShape(cx: 5 + CGFloat(idx) * 7, cy: 12, r: 1.75)
            .fill()
            .scaleEffect(0.7 + 0.3 * p, anchor: UnitPoint(x: (5 + CGFloat(idx) * 7) / 24.0, y: 0.5))
        }
      }

    case .trash:
      // Source: KUBAI_LINE.outline.trash — can + r1/r2 + hinged lid lift (o=[19.5, 6.1])
      ZStack {
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 6, y: 10)),
          .line(to: CGPoint(x: 6, y: 18.75)),
          .curve(to: CGPoint(x: 8.25, y: 21), control1: CGPoint(x: 6, y: 19.99), control2: CGPoint(x: 7.01, y: 21)),
          .line(to: CGPoint(x: 15.75, y: 21)),
          .curve(to: CGPoint(x: 18, y: 18.75), control1: CGPoint(x: 16.99, y: 21), control2: CGPoint(x: 18, y: 19.99)),
          .line(to: CGPoint(x: 18, y: 10)),
          .move(to: CGPoint(x: 10, y: 12.9)), .line(to: CGPoint(x: 10, y: 17.3)),
          .move(to: CGPoint(x: 14, y: 12.9)), .line(to: CGPoint(x: 14, y: 17.3)),
        ])
        .stroke(style: strokeStyle)
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 9, y: 6)),
          .line(to: CGPoint(x: 9, y: 4)),
          .curve(to: CGPoint(x: 10, y: 3), control1: CGPoint(x: 9, y: 3.45), control2: CGPoint(x: 9.45, y: 3)),
          .line(to: CGPoint(x: 14, y: 3)),
          .curve(to: CGPoint(x: 15, y: 4), control1: CGPoint(x: 14.55, y: 3), control2: CGPoint(x: 15, y: 3.45)),
          .line(to: CGPoint(x: 15, y: 6)),
          .move(to: CGPoint(x: 5, y: 6)), .line(to: CGPoint(x: 19, y: 6)),
        ])
        .stroke(style: strokeStyle)
        .rotationEffect(
          .degrees(phase < 1 ? (1 - phase) * 12 : 0),
          anchor: UnitPoint(x: 19.5 / 24.0, y: 6.1 / 24.0)
        )
        .offset(y: phase < 1 ? (1 - phase) * (-1.5 * size / 24.0) : 0)
      }

    case .check:
      // Source: KUBAI_LINE.outline.check — M4 11.785L9.617 17.402L20 5.998; fx draw
      KubaiPathShape(elements: [
        .move(to: CGPoint(x: 4, y: 11.785)),
        .line(to: CGPoint(x: 9.617, y: 17.402)),
        .line(to: CGPoint(x: 20, y: 5.998)),
      ])
      .trim(from: 0, to: max(0.05, phase))
      .stroke(style: strokeStyle)

    case .search:
      // Source: KUBAI_LINE.outline.search — lens cx=10 cy=10 r=6 + handle M14.243 14.243L20 20
      ZStack {
        KubaiCircleShape(cx: 10, cy: 10, r: 6).stroke(style: strokeStyle)
        KubaiPathShape(elements: [
          .move(to: CGPoint(x: 14.243, y: 14.243)),
          .line(to: CGPoint(x: 20, y: 20)),
        ])
        .stroke(style: strokeStyle)
      }

    case .checklist:
      // Source: KUBAI list-check geometry on 24x24 grid matching 1.85pt stroke
      KubaiPathShape(elements: [
        .move(to: CGPoint(x: 4, y: 7)), .line(to: CGPoint(x: 6, y: 9)), .line(to: CGPoint(x: 9.5, y: 5.5)),
        .move(to: CGPoint(x: 12.5, y: 7.5)), .line(to: CGPoint(x: 20, y: 7.5)),
        .move(to: CGPoint(x: 4, y: 13.5)), .line(to: CGPoint(x: 6, y: 15.5)), .line(to: CGPoint(x: 9.5, y: 12)),
        .move(to: CGPoint(x: 12.5, y: 14)), .line(to: CGPoint(x: 20, y: 14)),
        .move(to: CGPoint(x: 4, y: 19)), .line(to: CGPoint(x: 20, y: 19)),
      ])
      .trim(from: 0, to: max(0.05, phase))
      .stroke(style: strokeStyle)
    }
  }

  private func staggeredProgress(_ progress: CGFloat, index: Int, total: Int, spread: CGFloat) -> CGFloat {
    guard total > 1 else { return progress }
    let start = spread * CGFloat(index) / CGFloat(total - 1)
    let span = max(0.05, 1.0 - spread)
    return min(1, max(0, (progress - start) / span))
  }
}

// MARK: - Exact 24x24 ViewBox SVG Path Primitives

private nonisolated enum KubaiPathElement: Sendable {
  case move(to: CGPoint)
  case line(to: CGPoint)
  case curve(to: CGPoint, control1: CGPoint, control2: CGPoint)
}

private nonisolated struct KubaiPathShape: Shape {
  let elements: [KubaiPathElement]

  func path(in rect: CGRect) -> Path {
    let sx = rect.width / 24.0
    let sy = rect.height / 24.0
    func pt(_ p: CGPoint) -> CGPoint {
      CGPoint(x: rect.minX + p.x * sx, y: rect.minY + p.y * sy)
    }
    var path = Path()
    for element in elements {
      switch element {
      case .move(let p): path.move(to: pt(p))
      case .line(let p): path.addLine(to: pt(p))
      case .curve(let p, let c1, let c2):
        path.addCurve(to: pt(p), control1: pt(c1), control2: pt(c2))
      }
    }
    return path
  }
}

private nonisolated struct KubaiRoundedRectShape: Shape {
  let x: CGFloat
  let y: CGFloat
  let width: CGFloat
  let height: CGFloat
  let cornerRadius: CGFloat

  func path(in rect: CGRect) -> Path {
    let sx = rect.width / 24.0
    let sy = rect.height / 24.0
    let r = CGRect(x: rect.minX + x * sx, y: rect.minY + y * sy, width: width * sx, height: height * sy)
    return RoundedRectangle(cornerRadius: cornerRadius * min(sx, sy), style: .continuous).path(in: r)
  }
}

private nonisolated struct KubaiCircleShape: Shape {
  let cx: CGFloat
  let cy: CGFloat
  let r: CGFloat

  func path(in rect: CGRect) -> Path {
    let sx = rect.width / 24.0
    let sy = rect.height / 24.0
    let box = CGRect(
      x: rect.minX + (cx - r) * sx,
      y: rect.minY + (cy - r) * sy,
      width: r * 2 * sx,
      height: r * 2 * sy
    )
    return Path(ellipseIn: box)
  }
}

private nonisolated struct KubaiClockRingShape: Shape {
  func path(in rect: CGRect) -> Path {
    let sx = rect.width / 24.0
    let sy = rect.height / 24.0
    func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
      CGPoint(x: rect.minX + x * sx, y: rect.minY + y * sy)
    }
    var path = Path()
    // Source: M4.764 10.369 A 7.75 7.75 0 1 1 6.77 17.855 (center 12.25, 12.375)
    let center = pt(12.25, 12.375)
    let r = 7.75 * min(sx, sy)
    let startAngle = Angle.radians(atan2(10.369 - 12.375, 4.764 - 12.25))
    let endAngle = Angle.radians(atan2(17.855 - 12.375, 6.77 - 12.25))
    path.addArc(center: center, radius: r, startAngle: startAngle, endAngle: endAngle, clockwise: false)
    // Source head: M3.518 7.098L4.764 10.369L8.035 9.123
    path.move(to: pt(3.518, 7.098))
    path.addLine(to: pt(4.764, 10.369))
    path.addLine(to: pt(8.035, 9.123))
    return path
  }
}

private nonisolated struct KubaiBookShape: Shape {
  func path(in rect: CGRect) -> Path {
    let sx = rect.width / 24.0
    let sy = rect.height / 24.0
    func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
      CGPoint(x: rect.minX + x * sx, y: rect.minY + y * sy)
    }
    var path = Path()
    // Source: M12 9A3 3 0 0 1 15 6H19.5A1.5 1.5 0 0 1 21 7.5V15.5A1.5 1.5 0 0 1 19.5 17H15A3 3 0 0 0 12 20
    // A3 3 0 0 0 9 17H4.5A1.5 1.5 0 0 1 3 15.5V7.5A1.5 1.5 0 0 1 4.5 6H9A3 3 0 0 1 12 9Z + spine M12 9L12 20
    path.move(to: pt(12, 9))
    path.addQuadCurve(to: pt(15, 6), control: pt(12, 6))
    path.addLine(to: pt(19.5, 6))
    path.addQuadCurve(to: pt(21, 7.5), control: pt(21, 6))
    path.addLine(to: pt(21, 15.5))
    path.addQuadCurve(to: pt(19.5, 17), control: pt(21, 17))
    path.addLine(to: pt(15, 17))
    path.addQuadCurve(to: pt(12, 20), control: pt(12, 17))
    path.addQuadCurve(to: pt(9, 17), control: pt(12, 17))
    path.addLine(to: pt(4.5, 17))
    path.addQuadCurve(to: pt(3, 15.5), control: pt(3, 17))
    path.addLine(to: pt(3, 7.5))
    path.addQuadCurve(to: pt(4.5, 6), control: pt(3, 6))
    path.addLine(to: pt(9, 6))
    path.addQuadCurve(to: pt(12, 9), control: pt(12, 6))
    path.move(to: pt(12, 9))
    path.addLine(to: pt(12, 20))
    return path
  }
}

private nonisolated struct KubaiBigSparkleShape: Shape {
  func path(in rect: CGRect) -> Path {
    let sx = rect.width / 24.0
    let sy = rect.height / 24.0
    func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
      CGPoint(x: rect.minX + x * sx, y: rect.minY + y * sy)
    }
    var p = Path()
    p.move(to: pt(9.441, 8.114))
    p.addCurve(to: pt(12.559, 8.114), control1: pt(10.319, 5), control2: pt(11.681, 5))
    p.addLine(to: pt(13.154, 10.224))
    p.addCurve(to: pt(13.776, 10.846), control1: pt(13.25, 10.565), control2: pt(13.435, 10.75))
    p.addLine(to: pt(15.886, 11.441))
    p.addCurve(to: pt(15.886, 14.559), control1: pt(19, 12.319), control2: pt(19, 13.681))
    p.addLine(to: pt(13.776, 15.154))
    p.addCurve(to: pt(13.154, 15.776), control1: pt(13.435, 15.25), control2: pt(13.25, 15.435))
    p.addLine(to: pt(12.559, 17.886))
    p.addCurve(to: pt(9.441, 17.886), control1: pt(11.681, 21), control2: pt(10.319, 21))
    p.addLine(to: pt(8.846, 15.776))
    p.addCurve(to: pt(8.224, 15.154), control1: pt(8.75, 15.435), control2: pt(8.565, 15.25))
    p.addLine(to: pt(6.114, 14.559))
    p.addCurve(to: pt(6.114, 11.441), control1: pt(3, 13.681), control2: pt(3, 12.319))
    p.addLine(to: pt(8.224, 10.846))
    p.addCurve(to: pt(8.846, 10.224), control1: pt(8.565, 10.75), control2: pt(8.75, 10.565))
    p.closeSubpath()
    return p
  }
}

private nonisolated struct KubaiSmallSparkleShape: Shape {
  func path(in rect: CGRect) -> Path {
    let sx = rect.width / 24.0
    let sy = rect.height / 24.0
    func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
      CGPoint(x: rect.minX + x * sx, y: rect.minY + y * sy)
    }
    var p = Path()
    p.move(to: pt(18.396, 3.148))
    p.addCurve(to: pt(19.604, 3.148), control1: pt(18.739, 2), control2: pt(19.261, 2))
    p.addLine(to: pt(20.077, 4.165))
    p.addLine(to: pt(20.852, 4.396))
    p.addCurve(to: pt(20.852, 5.604), control1: pt(22, 4.739), control2: pt(22, 5.261))
    p.addLine(to: pt(19.835, 5.835))
    p.addLine(to: pt(19.604, 6.852))
    p.addCurve(to: pt(18.396, 6.852), control1: pt(19.261, 8), control2: pt(18.739, 8))
    p.addLine(to: pt(18.165, 5.835))
    p.addLine(to: pt(17.148, 5.604))
    p.addCurve(to: pt(17.148, 4.396), control1: pt(16, 5.261), control2: pt(16, 4.739))
    p.addLine(to: pt(18.165, 4.165))
    p.closeSubpath()
    return p
  }
}
