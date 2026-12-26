// Ported from getdictus/dictus-ios (MIT License):
// DictusCore/Sources/DictusCore/TrackpadCursor.swift
// (itself adapted from anomalyco/hex, MIT License).
import CoreGraphics
import Foundation

nonisolated enum TrackpadCursor: Sendable {
  static let holdDelay: TimeInterval = 0.35
  static let holdSlop: CGFloat = 10
  static let maxGain: CGFloat = 4
  static let speedWindow: TimeInterval = 0.03
  static let lineMargins: CGFloat = 40
  static let edgeTimeout: TimeInterval = 0.1

  static func gain(speed: CGFloat) -> CGFloat {
    guard speed > 1000 else { return 1 + max(0, speed - 40) / 960 }
    return min(maxGain, 2 + (speed - 1000) / 1690)
  }

  struct Sample: Equatable, Sendable {
    var time: TimeInterval
    var point: CGPoint
  }

  static func speed(along path: [Sample]) -> CGFloat {
    guard let last = path.last, path.count > 1 else { return 0 }
    var first = path.count - 2
    while first > 0, last.time - path[first - 1].time <= speedWindow { first -= 1 }
    var distance: CGFloat = 0
    for i in (first + 1)..<path.count {
      let dx = path[i].point.x - path[i - 1].point.x
      let dy = path[i].point.y - path[i - 1].point.y
      distance += (dx * dx + dy * dy).squareRoot()
    }
    return distance / max(last.time - path[first].time, 1.0 / 120)
  }

  static func isVertical(_ path: [Sample]) -> Bool {
    guard let first = path.first, let last = path.last else { return false }
    return abs(last.point.y - first.point.y) > abs(last.point.x - first.point.x)
  }

  static func wrapWidth(forWidth width: CGFloat) -> CGFloat {
    max(120, width - lineMargins)
  }

  struct Row: Equatable, Sendable {
    var start: Int
    var end: Int
    var wraps: Bool
    var x: [CGFloat]
    var width: CGFloat { x.last ?? 0 }

    func nearest(_ point: CGFloat) -> Int {
      var low = 0, high = x.count - 1
      while low < high {
        let mid = (low + high) / 2
        if x[mid] < point { low = mid + 1 } else { high = mid }
      }
      if low > 0, point - x[low - 1] <= x[low] - point { low -= 1 }
      return start + low
    }
  }

  final class Layout: Equatable, Sendable {
    let text: [Character]
    let rows: [Row]
    let lineHeight: CGFloat
    let wrapWidth: CGFloat
    let utf16: [Int]

    init(text: [Character], wrapWidth: CGFloat, lineHeight: CGFloat, width: (Character) -> CGFloat) {
      self.text = text
      self.wrapWidth = wrapWidth
      self.lineHeight = lineHeight
      var utf16 = [0]
      utf16.reserveCapacity(text.count + 1)
      for character in text { utf16.append(utf16[utf16.count - 1] + character.utf16.count) }
      self.utf16 = utf16
      var rows: [Row] = []
      var lineStart = 0
      while lineStart <= text.count {
        var lineEnd = lineStart
        while lineEnd < text.count, !text[lineEnd].isNewline { lineEnd += 1 }
        rows += Self.wrap(text, lineStart, lineEnd, wrapWidth, width)
        lineStart = lineEnd + 1
      }
      self.rows = rows
    }

    private static func wrap(
      _ text: [Character],
      _ start: Int,
      _ end: Int,
      _ wrapWidth: CGFloat,
      _ width: (Character) -> CGFloat
    ) -> [Row] {
      var rows: [Row] = []
      var row = Row(start: start, end: start, wraps: false, x: [0])
      var lastBreak: Int?
      for i in start..<end {
        let character = text[i]
        let advance = width(character)
        let isSpace = character.isWhitespace
        if !isSpace, row.width + advance > wrapWidth, i > row.start {
          let cut = lastBreak.flatMap { $0 > row.start ? $0 : nil } ?? i
          let kept = cut - row.start
          rows.append(Row(start: row.start, end: cut, wraps: true, x: Array(row.x[...kept])))
          let offset = row.x[kept]
          row = Row(start: cut, end: i, wraps: false, x: row.x[kept...].map { $0 - offset })
          lastBreak = nil
        }
        row.x.append(row.width + advance)
        row.end = i + 1
        if isSpace { lastBreak = i + 1 }
      }
      rows.append(row)
      return rows
    }

    func row(of position: Int) -> Int {
      var low = 0, high = rows.count - 1
      while low < high {
        let mid = (low + high + 1) / 2
        if rows[mid].start <= position { low = mid } else { high = mid - 1 }
      }
      return low
    }

    static func == (a: Layout, b: Layout) -> Bool { a === b }
  }

  struct State: Equatable, Sendable {
    private(set) var layout: Layout
    private(set) var cursor: Int
    private(set) var point: CGPoint
    private(set) var knowsStart: Bool
    private(set) var knowsEnd = false
    private(set) var endsLine: Bool
    private(set) var crossing: TimeInterval?
    private var crossingUp = false
    private(set) var hostCaughtUp = true
    private(set) var waiting = false

    init(before: String, after: String, wrapWidth: CGFloat, lineHeight: CGFloat, width: (Character) -> CGFloat) {
      let head = Array(before)
      layout = Layout(text: head + Array(after), wrapWidth: wrapWidth, lineHeight: lineHeight, width: width)
      cursor = head.count
      knowsStart = head.isEmpty
      endsLine = !(after.last?.isWhitespace ?? false)
      point = .zero
      point = caret
    }

    private var position: Int {
      guard crossing != nil else { return layout.utf16[cursor] }
      return crossingUp ? -1 : layout.utf16[layout.text.count] + 1
    }

    private var host: Int {
      guard crossing != nil else { return cursor }
      return crossingUp ? -1 : layout.text.count + 1
    }

    private var caret: CGPoint {
      let row = layout.row(of: cursor)
      return CGPoint(
        x: layout.rows[row].x[cursor - layout.rows[row].start],
        y: (CGFloat(row) + 0.5) * layout.lineHeight
      )
    }

    private var height: CGFloat { CGFloat(layout.rows.count) * layout.lineHeight }
    private var pastAbove: Bool { !knowsStart && point.y <= -layout.lineHeight / 2 }
    private var pastBelow: Bool { !knowsEnd && point.y >= height + layout.lineHeight / 2 }

    mutating func move(by delta: CGVector, at time: TimeInterval, vertical: Bool = true) -> Int {
      expire(at: time)
      let start = position
      let lineHeight = layout.lineHeight
      var y = point.y + delta.dy
      if y < 0 {
        y = knowsStart ? 0 : max(y, -2 * lineHeight)
      } else if y >= height {
        y = knowsEnd ? height - 0.001 : min(y, height + 2 * lineHeight)
      }
      point.y = y
      waiting = (pastAbove || pastBelow) && (vertical || waiting)
      if crossing != nil || waiting {
        point.x = min(max(0, point.x + delta.dx), layout.wrapWidth)
        cross(at: time)
        return position - start
      }
      place(dx: delta.dx)
      return position - start
    }

    private mutating func cross(at time: TimeInterval) {
      guard waiting, crossing == nil, hostCaughtUp else { return }
      crossing = time
      crossingUp = pastAbove
    }

    private mutating func place(dx: CGFloat) {
      let rows = layout.rows
      let lineHeight = layout.lineHeight
      let waitingY = point.y
      var y = min(max(0, point.y), height - 0.001)
      var row = Int(y / lineHeight)
      var x = point.x
      if dx > 0, rows[row].wraps {
        x = min(x, rows[row].width) + dx
        while x > rows[row].width, rows[row].wraps, row + 1 < rows.count {
          x -= rows[row].width
          row += 1
          y += lineHeight
        }
      } else if dx < 0, row > 0, rows[row - 1].wraps {
        x = min(x, rows[row].width) + dx
        while x < 0, row > 0, rows[row - 1].wraps {
          row -= 1
          x += rows[row].width
          y -= lineHeight
        }
      } else {
        x += dx
      }
      if waitingY < 0 || waitingY >= height { y = waitingY }
      let width = rows[row].width
      if row == rows.count - 1, !knowsEnd, !endsLine, x > width {
        point = CGPoint(x: min(x, width + layout.wrapWidth), y: y)
        cursor = rows[row].end
      } else if row == 0, !knowsStart, x < 0 {
        point = CGPoint(x: max(x, -layout.wrapWidth), y: y)
        cursor = rows[row].start
      } else {
        point = CGPoint(x: min(max(0, x), layout.wrapWidth), y: y)
        cursor = rows[row].nearest(point.x)
      }
    }

    private mutating func expire(at time: TimeInterval) {
      guard let crossing, time - crossing > TrackpadCursor.edgeTimeout else { return }
      self.crossing = nil
      if crossingUp { knowsStart = true } else { knowsEnd = true }
      waiting = false
      point.y = min(max(0, point.y), height - 0.001)
    }

    mutating func settle(at time: TimeInterval, lifting: Bool = false) -> Int {
      expire(at: time)
      let start = position
      if lifting {
        crossing = nil
        waiting = false
        point.y = min(max(0, point.y), height - 0.001)
        point.x = min(max(0, point.x), layout.wrapWidth)
      } else if crossing != nil {
        return 0
      } else if waiting, pastAbove || pastBelow {
        cross(at: time)
        return position - start
      } else if waiting {
        waiting = false
        point.y = min(max(0, point.y), height - 0.001)
      }
      place(dx: 0)
      return position - start
    }

    @discardableResult
    mutating func catchUp(before: String, after: String, width: (Character) -> CGFloat, keepingX: Bool = false) -> Bool {
      let text = layout.text
      var fresh = Array(before) + Array(after)
      let host = self.host
      var low = host - before.count
      var high = low + fresh.count
      if crossing != nil, !crossingUp, low == text.count + 1 {
        fresh.insert("\n", at: 0)
        low -= 1
      } else if crossing != nil, crossingUp, high == -1 {
        fresh.append("\n")
        high = 0
      }
      let overlap = (max(low, 0), min(high, text.count))
      hostCaughtUp = false
      guard overlap.0 <= overlap.1 else { return false }
      var near = (max(overlap.0, host - 48), min(overlap.1, host + 48))
      if near.0 >= near.1 { near = (max(overlap.0, overlap.1 - 48), overlap.1) }
      guard near.0 >= near.1 || fresh[(near.0 - low)..<(near.1 - low)].elementsEqual(text[near.0..<near.1]) else {
        return false
      }
      hostCaughtUp = true
      guard low < 0 || high > text.count else {
        var learned = false
        if host == 0, before.isEmpty, !knowsStart { knowsStart = true; learned = true }
        if host == text.count, after.isEmpty, !endsLine { endsLine = true; learned = true }
        return learned || waiting
      }
      let shift = max(0, -low)
      let offset = CGVector(dx: point.x - caret.x, dy: point.y - caret.y)
      let row = layout.rows[layout.row(of: cursor)]
      let keepsPlace = crossing != nil || waiting || row.start == row.end
      let head = low > 0 ? Array(text[..<low]) : []
      let tail = high < text.count ? Array(text[high...]) : []
      if high > text.count { endsLine = !(after.last?.isWhitespace ?? false) }
      if low < 0, before.isEmpty { knowsStart = true }
      let lastRow = layout.rows.count - 1
      layout = Layout(text: head + fresh + tail, wrapWidth: layout.wrapWidth, lineHeight: layout.lineHeight, width: width)
      cursor = host + shift
      crossing = nil
      if keepsPlace {
        point.y += CGFloat(layout.row(of: shift)) * layout.lineHeight
      } else if keepingX {
        point.y += CGFloat(layout.row(of: shift + text.count) - lastRow) * layout.lineHeight
      } else {
        point = CGPoint(x: caret.x + offset.dx, y: caret.y + offset.dy)
      }
      return true
    }

    var nearsEdge: Bool {
      let row = layout.row(of: cursor)
      return crossing != nil || row <= 1 || row >= layout.rows.count - 2 || point.y < 0 || point.y >= height
    }
  }

  struct Gesture: Equatable, Sendable {
    private(set) var state: State
    private(set) var path: [Sample]

    init(state: State, at point: CGPoint, time: TimeInterval) {
      self.state = state
      path = [Sample(time: time, point: point)]
    }

    mutating func move(
      to point: CGPoint,
      at time: TimeInterval,
      context: () -> (before: String, after: String),
      width: (Character) -> CGFloat
    ) -> Int {
      let last = path.last ?? Sample(time: time, point: point)
      let sample = Sample(time: time, point: point)
      path = time > last.time ? path.suffix(7) + [sample] : [sample]
      let gain = TrackpadCursor.gain(speed: TrackpadCursor.speed(along: path))
      let dx = point.x - last.point.x
      let dy = point.y - last.point.y
      let vertical = path.count > 1 ? TrackpadCursor.isVertical(path) : abs(dy) > abs(dx)
      var offset = state.move(by: CGVector(dx: dx * gain, dy: dy * gain), at: time, vertical: vertical)
      if state.nearsEdge {
        let shown = context()
        if state.catchUp(before: shown.before, after: shown.after, width: width, keepingX: vertical) {
          offset += state.settle(at: time)
        }
      }
      return offset
    }

    mutating func refresh(
      at time: TimeInterval,
      context: () -> (before: String, after: String),
      width: (Character) -> CGFloat
    ) -> Int {
      if state.nearsEdge {
        let shown = context()
        let vertical = path.count > 1 && TrackpadCursor.isVertical(path)
        state.catchUp(before: shown.before, after: shown.after, width: width, keepingX: vertical)
      }
      return state.settle(at: time)
    }

    mutating func lift(at time: TimeInterval) -> Int {
      state.settle(at: time, lifting: true)
    }
  }
}
