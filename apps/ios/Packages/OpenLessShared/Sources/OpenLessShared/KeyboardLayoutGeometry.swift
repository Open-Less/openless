import CoreGraphics
import Foundation

/// Coordinates are in the input view, or the preview's unscaled local plane.
public struct KeyPlaneSlot: Sendable, Equatable {
  public let hit: CGRect
  public let cap: CGRect
}

public struct KeyPlaneGeometry: Equatable, Sendable {
  public static let toolbarHeight = CGFloat(KeyboardSizing.toolbarHeight)
  public static let keyGap: CGFloat = 6
  public static let popupCornerRadius: CGFloat = 12

  public let width: CGFloat
  public let keyHeight: CGFloat
  public let rowPitch: CGFloat
  public let bottomInset: CGFloat
  public let leadingInset: CGFloat
  public let trailingInset: CGFloat
  public let baseKeyPlaneHeight: CGFloat
  public let division: CGRect?

  public init(
    width: CGFloat, compactHeight: Bool = false, regularPad: Bool = false,
    hasSideRail: Bool = false, safeLeft: CGFloat = 0, safeRight: CGFloat = 0,
    division: CGRect? = nil
  ) {
    let width = width.isFinite && width > 1 ? width : 393
    self.width = width
    let margin: CGFloat
    if regularPad && width >= 600 {
      let wide = width >= 900 || compactHeight
      margin = wide ? 10 : 8
      baseKeyPlaneHeight = wide ? 398 : 318
      rowPitch = floor(baseKeyPlaneHeight / 4)
      keyHeight = rowPitch - 12
      bottomInset = 6
    } else if compactHeight && !hasSideRail && division == nil {
      // A wide, regular-height inner pane is not a landscape phone.
      margin = width < 560 ? 6.5 : 8
      baseKeyPlaneHeight = width < 560 ? 170 : 175
      rowPitch = width < 560 ? 42 : 43
      keyHeight = rowPitch - 7
      bottomInset = baseKeyPlaneHeight - 4 * rowPitch
    } else if width >= 800 {
      (margin, keyHeight, rowPitch, bottomInset, baseKeyPlaneHeight) = (10, 43, 53, 4, 212)
    } else if width >= 560 {
      (margin, keyHeight, rowPitch, bottomInset, baseKeyPlaneHeight) = (8, 45, 56, 5.5, 224)
    } else if hasSideRail || width < 380 {
      (margin, keyHeight, rowPitch, bottomInset, baseKeyPlaneHeight) = (6.5, 42, 54, 4, 216)
    } else if width < 420 {
      (margin, keyHeight, rowPitch, bottomInset, baseKeyPlaneHeight) = (6.5, 43, 54, 3, 216)
    } else {
      (margin, keyHeight, rowPitch, bottomInset, baseKeyPlaneHeight) = (6.5, 45, 56, 5.5, 224)
    }

    // Only physical inset constraints from this input view belong in its key
    // plane. The host app's navigation strip ends above a docked keyboard.
    leadingInset = max(margin, min(safeLeft, width / 5))
    trailingInset = max(margin, min(safeRight, width / 5))
    if let region = division, region.height > region.width, region.width > 0,
       region.minX - leadingInset >= 150, width - trailingInset - region.maxX >= 150 {
      self.division = region
    } else {
      self.division = nil
    }
  }

  public func scaledKeyPlaneHeight(scale: KeyboardHeightScale) -> CGFloat {
    CGFloat(KeyboardSizing.scaled(Double(baseKeyPlaneHeight), scale: scale))
  }

  public func totalKeyboardHeight(scale: KeyboardHeightScale) -> CGFloat {
    Self.toolbarHeight + scaledKeyPlaneHeight(scale: scale)
  }

  /// A zero-width spacer marks the inactive division. Positive units partition
  /// each pane independently. Edge keys retain their entire hit area.
  public func slots(for rows: [[KeyDefinition]], height: CGFloat) -> [[KeyPlaneSlot]] {
    guard height > 0, !rows.isEmpty else { return [] }
    let scale = height / baseKeyPlaneHeight
    let gap = (rowPitch - keyHeight) * scale / 2
    let last = rows.count - 1
    return rows.enumerated().map { row, keys in
      let units = keys.map(\.widthUnits)
      let y = height - (bottomInset + CGFloat(last - row) * rowPitch + keyHeight) * scale
      let top = row == 0 ? 0 : y - gap
      let bottom = row == last ? height : y + keyHeight * scale + gap
      var result: [KeyPlaneSlot] = []
      result.reserveCapacity(units.count)
      func fill(_ part: ArraySlice<CGFloat>, start: CGFloat, end: CGFloat) {
        let total = part.reduce(0, +)
        guard total > 0 else { return }
        let left = start == 0 ? leadingInset : start + Self.keyGap / 2
        let right = end == width ? end - trailingInset : end - Self.keyGap / 2
        let unit = (right - left + Self.keyGap) / total
        var x = left - Self.keyGap / 2
        for index in part.indices {
          let next = x + part[index] * unit
          let hitStart = index == part.startIndex ? start : x
          let hitEnd = index == part.endIndex - 1 ? end : next
          let hit = CGRect(x: hitStart, y: top, width: hitEnd - hitStart, height: bottom - top)
          let cap = CGRect(
            x: x + Self.keyGap / 2, y: y,
            width: max(1, next - x - Self.keyGap), height: keyHeight * scale
          )
          result.append(KeyPlaneSlot(hit: hit, cap: cap))
          x = next
        }
      }
      if let division, let seam = units.firstIndex(of: 0) {
        fill(units[..<seam], start: 0, end: division.minX)
        let band = CGRect(x: division.minX, y: top, width: division.width, height: bottom - top)
        result.append(KeyPlaneSlot(hit: band, cap: band))
        fill(units[(seam + 1)...], start: division.maxX, end: width)
      } else {
        fill(units[...], start: 0, end: width)
      }
      return result
    }
  }
}

/// The hit area extends beyond the visible capsule. Measure the recording row
/// with the same insets, spacing and tap target that its SwiftUI view uses.
public enum DictusCapsuleMetrics {
  public static let width: CGFloat = 56
  public static let height: CGFloat = 36
  public static let cornerRadius: CGFloat = 18
  public static let touchWidth: CGFloat = 64
  public static let rowInset: CGFloat = 8
  public static let itemSpacing: CGFloat = 10

  public static func waveformWidth(beforeDivisionAt x: CGFloat) -> CGFloat {
    max(1, x - rowInset - touchWidth - 2 * itemSpacing)
  }
}
