import SwiftUI
import UIKit

/// Kubai Line rounded hollow 24x24 vector icon catalog (MIT, icons.kubai.design)
/// with optional two-accent `line-duo` mode for Overview highlights.
enum KubaiIconName: String, CaseIterable {
  case chart, clock, book, sparkles, sparkle, sliders, grid, translate
  case mic, keyboard, keyboardPlus, globe, refresh, copy, check, checkCircle
  case search, plus, leaf, chevR, chevL, chevD, chevU, more
  case brush, person, userCheck, help, notes, shield, doc, braces
  case waveform, cpu, tap, speaker, pip, updown, panels
  case play, stop, share, wand, trash, xmark, extLink, drag, undo, info, calendar, listCheck, alert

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
    default: nil
    }
  }
}

/// Crisp vector SwiftUI view drawing Kubai Line 24-grid hollow outline geometry.
struct KubaiIconView: View {
  let name: KubaiIconName
  var size: CGFloat = 20
  var strokeWidth: CGFloat = 1.85
  var color: Color = .primary
  var secondaryColor: Color? = nil

  init(
    _ name: KubaiIconName,
    size: CGFloat = 20,
    strokeWidth: CGFloat = 1.85,
    color: Color = .primary,
    secondaryColor: Color? = nil
  ) {
    self.name = name
    self.size = size
    self.strokeWidth = strokeWidth
    self.color = color
    self.secondaryColor = secondaryColor
  }

  var body: some View {
    Canvas { context, canvasSize in
      let scale = min(canvasSize.width, canvasSize.height) / 24.0
      let line = strokeWidth * scale
      let strokeStyle = StrokeStyle(lineWidth: line, lineCap: .round, lineJoin: .round)
      let primary = context.resolve(.color(color))
      let accent = context.resolve(.color(secondaryColor ?? color))
      KubaiVectorDrawer.draw(
        name: name,
        in: &context,
        scale: scale,
        strokeStyle: strokeStyle,
        primary: primary,
        secondary: accent
      )
    }
    .frame(width: size, height: size)
    .accessibilityHidden(true)
  }

  /// Renders the vector icon as a crisp UIImage for UIKit controls such as `UITabBar`.
  static func uiImage(
    _ name: KubaiIconName,
    size: CGFloat = 24,
    strokeWidth: CGFloat = 1.85,
    color: UIColor = .label,
    secondaryColor: UIColor? = nil,
    renderingMode: UIImage.RenderingMode = .alwaysTemplate
  ) -> UIImage {
    let format = UIGraphicsImageRendererFormat()
    format.opaque = false
    let renderer = UIGraphicsImageRenderer(size: CGSize(width: size, height: size), format: format)
    let image = renderer.image { ctx in
      let cg = ctx.cgContext
      cg.setLineCap(.round)
      cg.setLineJoin(.round)
      let scale = size / 24.0
      cg.setLineWidth(strokeWidth * scale)
      KubaiVectorDrawer.drawCG(
        name: name,
        in: cg,
        scale: scale,
        primary: color,
        secondary: secondaryColor ?? color
      )
    }
    return image.withRenderingMode(renderingMode)
  }
}

private enum KubaiVectorDrawer {
  private static func pt(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat) -> CGPoint {
    CGPoint(x: x * s, y: y * s)
  }

  private static func rect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ s: CGFloat) -> CGRect {
    CGRect(x: x * s, y: y * s, width: w * s, height: h * s)
  }

  private static func paths(for name: KubaiIconName, scale s: CGFloat) -> (primary: Path, secondary: Path, fills: Path, secondaryFills: Path) {
    var p = Path()
    var sec = Path()
    var fill = Path()
    var secFill = Path()

    func line(_ target: inout Path, _ x1: CGFloat, _ y1: CGFloat, _ x2: CGFloat, _ y2: CGFloat) {
      target.move(to: pt(x1, y1, s))
      target.addLine(to: pt(x2, y2, s))
    }
    func circle(_ target: inout Path, cx: CGFloat, cy: CGFloat, r: CGFloat) {
      target.addEllipse(in: rect(cx - r, cy - r, r * 2, r * 2, s))
    }
    func rrect(_ target: inout Path, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, r: CGFloat) {
      target.addRoundedRect(in: rect(x, y, w, h, s), cornerSize: CGSize(width: r * s, height: r * s), style: .continuous)
    }

    switch name {
    case .chart:
      line(&p, 4, 20, 20, 20)
      line(&p, 7, 17, 7, 13)
      line(&sec, 12, 17, 12, 8)
      line(&p, 17, 17, 17, 4)
    case .clock:
      circle(&p, cx: 12, cy: 12, r: 8.2)
      line(&sec, 12, 7.6, 12, 12.2)
      line(&sec, 12, 12.2, 15.2, 14.1)
    case .book:
      p.move(to: pt(12, 8.5, s))
      p.addQuadCurve(to: pt(15, 6, s), control: pt(12.8, 6, s))
      p.addLine(to: pt(19.5, 6, s))
      p.addQuadCurve(to: pt(21, 7.5, s), control: pt(21, 6, s))
      p.addLine(to: pt(21, 15.5, s))
      p.addQuadCurve(to: pt(19.5, 17, s), control: pt(21, 17, s))
      p.addLine(to: pt(15, 17, s))
      p.addQuadCurve(to: pt(12, 19.5, s), control: pt(12.8, 17, s))
      p.addQuadCurve(to: pt(9, 17, s), control: pt(11.2, 17, s))
      p.addLine(to: pt(4.5, 17, s))
      p.addQuadCurve(to: pt(3, 15.5, s), control: pt(3, 17, s))
      p.addLine(to: pt(3, 7.5, s))
      p.addQuadCurve(to: pt(4.5, 6, s), control: pt(3, 6, s))
      p.addLine(to: pt(9, 6, s))
      p.addQuadCurve(to: pt(12, 8.5, s), control: pt(11.2, 6, s))
      line(&sec, 12, 8.5, 12, 19.5)
    case .sparkles:
      p.move(to: pt(11, 4.5, s))
      p.addQuadCurve(to: pt(18.5, 12.5, s), control: pt(12.6, 11, s))
      p.addQuadCurve(to: pt(11, 20.5, s), control: pt(12.6, 14, s))
      p.addQuadCurve(to: pt(3.5, 12.5, s), control: pt(9.4, 14, s))
      p.addQuadCurve(to: pt(11, 4.5, s), control: pt(9.4, 11, s))
      secFill.move(to: pt(19, 2.2, s))
      secFill.addQuadCurve(to: pt(21.8, 5, s), control: pt(19.6, 4.4, s))
      secFill.addQuadCurve(to: pt(19, 7.8, s), control: pt(19.6, 5.6, s))
      secFill.addQuadCurve(to: pt(16.2, 5, s), control: pt(18.4, 5.6, s))
      secFill.addQuadCurve(to: pt(19, 2.2, s), control: pt(18.4, 4.4, s))
    case .sparkle:
      p.move(to: pt(12, 3.5, s))
      p.addQuadCurve(to: pt(20.5, 12, s), control: pt(13.8, 10.2, s))
      p.addQuadCurve(to: pt(12, 20.5, s), control: pt(13.8, 13.8, s))
      p.addQuadCurve(to: pt(3.5, 12, s), control: pt(10.2, 13.8, s))
      p.addQuadCurve(to: pt(12, 3.5, s), control: pt(10.2, 10.2, s))
    case .sliders:
      line(&p, 4, 7, 13, 7)
      line(&p, 19, 7, 20, 7)
      circle(&sec, cx: 16, cy: 7, r: 2.5)
      line(&p, 4, 17, 5.5, 17)
      line(&p, 11, 17, 20, 17)
      circle(&sec, cx: 8, cy: 17, r: 2.5)
    case .grid:
      rrect(&p, 4, 4, 6.4, 6.4, r: 1.8)
      rrect(&sec, 13.6, 4, 6.4, 6.4, r: 1.8)
      rrect(&p, 4, 13.6, 6.4, 6.4, r: 1.8)
      rrect(&p, 13.6, 13.6, 6.4, 6.4, r: 1.8)
    case .translate:
      line(&p, 9, 3.5, 9, 6)
      line(&p, 3.5, 6, 14.5, 6)
      p.move(to: pt(12.2, 6, s))
      p.addQuadCurve(to: pt(3.6, 16.2, s), control: pt(9.5, 12.2, s))
      line(&p, 6, 9.6, 11, 14.5)
      sec.move(to: pt(12.5, 20.5, s))
      sec.addLine(to: pt(16.6, 11, s))
      sec.addLine(to: pt(20.7, 20.5, s))
      line(&sec, 14.2, 17, 19, 17)
    case .mic:
      rrect(&p, 9, 3.2, 6, 10.8, r: 3)
      p.addArc(center: pt(12, 11, s), radius: 6.5 * s, startAngle: .degrees(10), endAngle: .degrees(170), clockwise: false)
      line(&p, 12, 17.5, 12, 20.8)
      line(&p, 9, 20.8, 15, 20.8)
    case .keyboard:
      rrect(&p, 3, 6, 18, 12, r: 3)
      for x in [6.8, 10.3, 13.7, 17.2] {
        circle(&fill, cx: x, cy: 10, r: 0.95)
      }
      line(&sec, 8, 14.2, 16, 14.2)
    case .keyboardPlus:
      // Keyboard outline with badge cut-away at bottom-right
      p.move(to: pt(11.5, 18, s))
      p.addLine(to: pt(6, 18, s))
      p.addQuadCurve(to: pt(3, 15, s), control: pt(3, 18, s))
      p.addLine(to: pt(3, 9, s))
      p.addQuadCurve(to: pt(6, 6, s), control: pt(3, 6, s))
      p.addLine(to: pt(18, 6, s))
      p.addQuadCurve(to: pt(21, 9, s), control: pt(21, 6, s))
      p.addLine(to: pt(21, 10.5, s))
      for x in [6.8, 10.3, 13.7, 17.2] {
        circle(&fill, cx: x, cy: 10, r: 0.95)
      }
      line(&p, 7.8, 14.2, 11.5, 14.2)
      line(&sec, 18, 13, 18, 19.2)
      line(&sec, 14.9, 16.1, 21.1, 16.1)
    case .globe:
      circle(&p, cx: 12, cy: 12, r: 8.5)
      line(&p, 3.8, 12, 20.2, 12)
      p.addEllipse(in: rect(8.2, 3.5, 7.6, 17, s))
    case .refresh:
      p.addArc(center: pt(12, 12, s), radius: 7.6 * s, startAngle: .degrees(20), endAngle: .degrees(305), clockwise: false)
      p.move(to: pt(15.2, 3.4, s))
      p.addLine(to: pt(16.4, 6.4, s))
      p.addLine(to: pt(13.2, 7.4, s))
    case .copy:
      rrect(&sec, 9, 9, 11, 11, r: 2.5)
      p.move(to: pt(6.5, 15, s))
      p.addQuadCurve(to: pt(4, 12.5, s), control: pt(4, 15, s))
      p.addLine(to: pt(4, 6.5, s))
      p.addQuadCurve(to: pt(6.5, 4, s), control: pt(4, 4, s))
      p.addLine(to: pt(12.5, 4, s))
      p.addQuadCurve(to: pt(15, 6.5, s), control: pt(15, 4, s))
    case .check:
      p.move(to: pt(5.2, 12.5, s))
      p.addLine(to: pt(9.8, 17.1, s))
      p.addLine(to: pt(19, 7.6, s))
    case .checkCircle:
      circle(&p, cx: 12, cy: 12, r: 8.5)
      sec.move(to: pt(8, 12.3, s))
      sec.addLine(to: pt(10.8, 15.1, s))
      sec.addLine(to: pt(16.2, 9.4, s))
    case .search:
      circle(&p, cx: 10.5, cy: 10.5, r: 6.2)
      line(&sec, 15.2, 15.2, 20, 20)
    case .plus:
      line(&p, 12, 5, 12, 19)
      line(&p, 5, 12, 19, 12)
    case .leaf:
      p.move(to: pt(7, 17, s))
      p.addCurve(to: pt(19.5, 4.5, s), control1: pt(6.5, 9, s), control2: pt(11.5, 4.5, s))
      p.addCurve(to: pt(7, 17, s), control1: pt(19.5, 12.5, s), control2: pt(15, 17, s))
      line(&p, 4.2, 19.8, 13.5, 10.5)
    case .chevR:
      p.move(to: pt(9.5, 6.5, s))
      p.addLine(to: pt(15, 12, s))
      p.addLine(to: pt(9.5, 17.5, s))
    case .chevL:
      p.move(to: pt(14.5, 6.5, s))
      p.addLine(to: pt(9, 12, s))
      p.addLine(to: pt(14.5, 17.5, s))
    case .chevD:
      p.move(to: pt(6.5, 9.5, s))
      p.addLine(to: pt(12, 15, s))
      p.addLine(to: pt(17.5, 9.5, s))
    case .chevU:
      p.move(to: pt(6.5, 14.5, s))
      p.addLine(to: pt(12, 9, s))
      p.addLine(to: pt(17.5, 14.5, s))
    case .more:
      // Pure 3-dot Kubai more-horizontal (no redundant outer ring)
      circle(&fill, cx: 6.2, cy: 12, r: 1.55)
      circle(&fill, cx: 12, cy: 12, r: 1.55)
      circle(&fill, cx: 17.8, cy: 12, r: 1.55)
    case .brush:
      circle(&p, cx: 12, cy: 12, r: 8.5)
      line(&p, 12, 3.5, 12, 20.5)
      line(&sec, 4.5, 8.5, 12, 8.5)
      line(&sec, 3.6, 12, 12, 12)
      line(&sec, 4.5, 15.5, 12, 15.5)
    case .person:
      circle(&p, cx: 12, cy: 12, r: 8.5)
      circle(&p, cx: 12, cy: 9.2, r: 2.6)
      p.move(to: pt(6.6, 18.6, s))
      p.addQuadCurve(to: pt(17.4, 18.6, s), control: pt(12, 14.2, s))
    case .userCheck:
      circle(&p, cx: 12, cy: 7.6, r: 3.6)
      p.move(to: pt(11.6, 19.8, s))
      p.addLine(to: pt(6.2, 19.8, s))
      p.addQuadCurve(to: pt(5.2, 18.6, s), control: pt(5.2, 19.8, s))
      p.addQuadCurve(to: pt(9.2, 14.8, s), control: pt(5.5, 15.2, s))
      sec.move(to: pt(14, 17.2, s))
      sec.addLine(to: pt(16, 19.2, s))
      sec.addLine(to: pt(20, 15, s))
    case .help:
      circle(&p, cx: 12, cy: 12, r: 8.5)
      p.move(to: pt(9.7, 9.2, s))
      p.addCurve(to: pt(12, 12.8, s), control1: pt(10.2, 6.8, s), control2: pt(15.2, 7.6, s))
      circle(&fill, cx: 12, cy: 16.5, r: 1.0)
    case .notes:
      rrect(&p, 5, 3.5, 14, 17, r: 2.8)
      line(&p, 8.8, 8.5, 15.2, 8.5)
      line(&p, 8.8, 12, 15.2, 12)
      line(&sec, 8.8, 15.5, 12.6, 15.5)
    case .shield:
      p.move(to: pt(12, 3.5, s))
      p.addLine(to: pt(18.8, 6.2, s))
      p.addLine(to: pt(18.8, 11.4, s))
      p.addQuadCurve(to: pt(12, 20.5, s), control: pt(18.6, 17.2, s))
      p.addQuadCurve(to: pt(5.2, 11.4, s), control: pt(5.4, 17.2, s))
      p.addLine(to: pt(5.2, 6.2, s))
      p.closeSubpath()
      sec.move(to: pt(8.8, 11.8, s))
      sec.addLine(to: pt(11.1, 14.1, s))
      sec.addLine(to: pt(15.4, 9.6, s))
    case .doc:
      rrect(&p, 5, 3.5, 14, 17, r: 2.8)
      p.move(to: pt(10.2, 9.2, s))
      p.addLine(to: pt(8.3, 12, s))
      p.addLine(to: pt(10.2, 14.8, s))
      sec.move(to: pt(13.8, 9.2, s))
      sec.addLine(to: pt(15.7, 12, s))
      sec.addLine(to: pt(13.8, 14.8, s))
    case .braces:
      p.move(to: pt(9.8, 4.5, s))
      p.addQuadCurve(to: pt(7, 6.8, s), control: pt(7, 4.5, s))
      p.addLine(to: pt(7, 9.4, s))
      p.addQuadCurve(to: pt(4.5, 12, s), control: pt(7, 12, s))
      p.addQuadCurve(to: pt(7, 14.6, s), control: pt(7, 12, s))
      p.addLine(to: pt(7, 17.2, s))
      p.addQuadCurve(to: pt(9.8, 19.5, s), control: pt(7, 19.5, s))
      p.move(to: pt(14.2, 4.5, s))
      p.addQuadCurve(to: pt(17, 6.8, s), control: pt(17, 4.5, s))
      p.addLine(to: pt(17, 9.4, s))
      p.addQuadCurve(to: pt(19.5, 12, s), control: pt(17, 12, s))
      p.addQuadCurve(to: pt(17, 14.6, s), control: pt(17, 12, s))
      p.addLine(to: pt(17, 17.2, s))
      p.addQuadCurve(to: pt(14.2, 19.5, s), control: pt(17, 19.5, s))
    case .waveform:
      line(&p, 4.5, 10, 4.5, 14)
      line(&p, 8.2, 7.5, 8.2, 16.5)
      line(&sec, 12, 4.5, 12, 19.5)
      line(&p, 15.8, 7.5, 15.8, 16.5)
      line(&p, 19.5, 10, 19.5, 14)
    case .cpu:
      rrect(&p, 6.5, 6.5, 11, 11, r: 2.2)
      rrect(&sec, 10, 10, 4, 4, r: 0.8)
      line(&p, 9.5, 3.8, 9.5, 6.5); line(&p, 14.5, 3.8, 14.5, 6.5)
      line(&p, 9.5, 17.5, 9.5, 20.2); line(&p, 14.5, 17.5, 14.5, 20.2)
      line(&p, 3.8, 9.5, 6.5, 9.5); line(&p, 3.8, 14.5, 6.5, 14.5)
      line(&p, 17.5, 9.5, 20.2, 9.5); line(&p, 17.5, 14.5, 20.2, 14.5)
    case .tap:
      rrect(&p, 7.2, 3.5, 9.6, 17, r: 2.5)
      line(&p, 10.5, 6.8, 13.5, 6.8)
      line(&sec, 3.5, 9, 3.5, 15)
      line(&sec, 20.5, 9, 20.5, 15)
    case .speaker:
      p.move(to: pt(4, 9.5, s))
      p.addLine(to: pt(8, 9.5, s))
      p.addLine(to: pt(12.2, 6, s))
      p.addLine(to: pt(12.2, 18, s))
      p.addLine(to: pt(8, 14.5, s))
      p.addLine(to: pt(4, 14.5, s))
      p.closeSubpath()
      sec.addArc(center: pt(13.5, 12, s), radius: 3.4 * s, startAngle: .degrees(-45), endAngle: .degrees(45), clockwise: false)
      sec.addArc(center: pt(13.5, 12, s), radius: 6.2 * s, startAngle: .degrees(-48), endAngle: .degrees(48), clockwise: false)
    case .pip:
      rrect(&p, 3.2, 5.2, 17.6, 13.6, r: 2.8)
      rrect(&sec, 11.4, 11, 6.2, 4.6, r: 1.2)
    case .updown:
      line(&p, 8, 19.5, 8, 4.5)
      p.move(to: pt(4.8, 7.8, s)); p.addLine(to: pt(8, 4.5, s)); p.addLine(to: pt(11.2, 7.8, s))
      line(&sec, 16, 4.5, 16, 19.5)
      sec.move(to: pt(12.8, 16.2, s)); sec.addLine(to: pt(16, 19.5, s)); sec.addLine(to: pt(19.2, 16.2, s))
    case .panels:
      rrect(&p, 3.5, 5, 17, 14, r: 2.6)
      line(&sec, 4, 14.5, 20, 14.5)
    case .play:
      fill.move(to: pt(7.5, 5.8, s))
      fill.addLine(to: pt(18.5, 12, s))
      fill.addLine(to: pt(7.5, 18.2, s))
      fill.closeSubpath()
    case .stop:
      rrect(&fill, 6.5, 6.5, 11, 11, r: 2.2)
    case .share:
      line(&p, 12, 14.2, 12, 4.5)
      p.move(to: pt(8.5, 8, s)); p.addLine(to: pt(12, 4.5, s)); p.addLine(to: pt(15.5, 8, s))
      p.move(to: pt(6, 12.2, s)); p.addLine(to: pt(6, 18, s))
      p.addQuadCurve(to: pt(8, 20, s), control: pt(6, 20, s))
      p.addLine(to: pt(16, 20, s))
      p.addQuadCurve(to: pt(18, 18, s), control: pt(18, 20, s))
      p.addLine(to: pt(18, 12.2, s))
    case .wand:
      line(&p, 4.2, 19.8, 14.2, 9.8)
      line(&p, 16.5, 7.5, 19.8, 4.2)
      line(&sec, 7, 4.2, 7, 9.2); line(&sec, 4.5, 6.7, 9.5, 6.7)
      line(&sec, 17.5, 15, 17.5, 19); line(&sec, 15.5, 17, 19.5, 17)
    case .trash:
      line(&p, 4.8, 7, 19.2, 7)
      p.move(to: pt(9, 7, s)); p.addLine(to: pt(9, 5, s))
      p.addQuadCurve(to: pt(10, 4, s), control: pt(9, 4, s))
      p.addLine(to: pt(14, 4, s))
      p.addQuadCurve(to: pt(15, 5, s), control: pt(15, 4, s))
      p.addLine(to: pt(15, 7, s))
      p.move(to: pt(6.8, 7, s)); p.addLine(to: pt(7.8, 18.8, s))
      p.addQuadCurve(to: pt(9.5, 20.4, s), control: pt(8, 20.4, s))
      p.addLine(to: pt(14.5, 20.4, s))
      p.addQuadCurve(to: pt(16.2, 18.8, s), control: pt(16, 20.4, s))
      p.addLine(to: pt(17.2, 7, s))
    case .xmark:
      line(&p, 6.5, 6.5, 17.5, 17.5)
      line(&p, 17.5, 6.5, 6.5, 17.5)
    case .extLink:
      line(&p, 7, 17, 17, 7)
      p.move(to: pt(10, 7, s)); p.addLine(to: pt(17, 7, s)); p.addLine(to: pt(17, 14, s))
    case .drag:
      line(&p, 5, 8.5, 19, 8.5)
      line(&p, 5, 12, 19, 12)
      line(&p, 5, 15.5, 19, 15.5)
    case .undo:
      p.move(to: pt(8.5, 6.5, s)); p.addLine(to: pt(4.5, 10.5, s)); p.addLine(to: pt(8.5, 14.5, s))
      p.move(to: pt(4.5, 10.5, s)); p.addLine(to: pt(14, 10.5, s))
      p.addArc(center: pt(14, 15, s), radius: 4.5 * s, startAngle: .degrees(-90), endAngle: .degrees(90), clockwise: false)
      p.addLine(to: pt(11.5, 19.5, s))
    case .info:
      circle(&p, cx: 12, cy: 12, r: 8.5)
      line(&p, 12, 11.2, 12, 16.2)
      circle(&fill, cx: 12, cy: 8.2, r: 1.0)
    case .calendar:
      rrect(&p, 4, 5.5, 16, 14.5, r: 2.5)
      line(&p, 8, 3.5, 8, 7); line(&p, 16, 3.5, 16, 7)
      line(&sec, 4.5, 10, 19.5, 10)
    case .listCheck:
      p.move(to: pt(4.5, 7.5, s)); p.addLine(to: pt(6.2, 9.2, s)); p.addLine(to: pt(9.2, 6, s))
      p.move(to: pt(4.5, 12.5, s)); p.addLine(to: pt(6.2, 14.2, s)); p.addLine(to: pt(9.2, 11, s))
      p.move(to: pt(4.5, 17.5, s)); p.addLine(to: pt(6.2, 19.2, s)); p.addLine(to: pt(9.2, 16, s))
      line(&p, 12.2, 7.5, 19.5, 7.5)
      line(&p, 12.2, 12.5, 19.5, 12.5)
      line(&p, 12.2, 17.5, 19.5, 17.5)
    case .alert:
      circle(&p, cx: 12, cy: 12, r: 8.5)
      line(&sec, 12, 7.8, 12, 13.2)
      circle(&secFill, cx: 12, cy: 16.2, r: 1.05)
    }

    return (p, sec, fill, secFill)
  }

  static func draw(
    name: KubaiIconName,
    in context: inout GraphicsContext,
    scale: CGFloat,
    strokeStyle: StrokeStyle,
    primary: GraphicsContext.Shading,
    secondary: GraphicsContext.Shading
  ) {
    let result = paths(for: name, scale: scale)
    if !result.primary.isEmpty { context.stroke(result.primary, with: primary, style: strokeStyle) }
    if !result.secondary.isEmpty { context.stroke(result.secondary, with: secondary, style: strokeStyle) }
    if !result.fills.isEmpty { context.fill(result.fills, with: primary) }
    if !result.secondaryFills.isEmpty { context.fill(result.secondaryFills, with: secondary) }
  }

  static func drawCG(
    name: KubaiIconName,
    in cg: CGContext,
    scale: CGFloat,
    primary: UIColor,
    secondary: UIColor
  ) {
    let result = paths(for: name, scale: scale)
    if !result.primary.isEmpty {
      cg.setStrokeColor(primary.cgColor)
      cg.addPath(result.primary.cgPath)
      cg.strokePath()
    }
    if !result.secondary.isEmpty {
      cg.setStrokeColor(secondary.cgColor)
      cg.addPath(result.secondary.cgPath)
      cg.strokePath()
    }
    if !result.fills.isEmpty {
      cg.setFillColor(primary.cgColor)
      cg.addPath(result.fills.cgPath)
      cg.fillPath()
    }
    if !result.secondaryFills.isEmpty {
      cg.setFillColor(secondary.cgColor)
      cg.addPath(result.secondaryFills.cgPath)
      cg.fillPath()
    }
  }
}
