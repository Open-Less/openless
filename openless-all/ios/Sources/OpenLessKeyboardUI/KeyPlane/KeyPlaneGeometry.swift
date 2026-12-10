import CoreGraphics
import OpenLessApplication
import OpenLessDomain
import UIKit

/// Dictus iOS 26 measured key plane geometry. Values are spec-fixed; do not derive them.
public struct KeyPlaneGeometry: Equatable, Sendable {
    public enum SizeClass: Sendable { case small, standard, large, pad }

    public var sizeClass: SizeClass
    public var keyGap: CGFloat = 6
    public var sideInset: CGFloat
    public var keyHeight: CGFloat
    public var rowPitch: CGFloat
    public var bottomInset: CGFloat
    public var toolbarHeight: CGFloat = 52
    public var keyCornerRadius: CGFloat
    public var popupCornerRadius: CGFloat = 12

    public var rowCount: Int { 4 }
    /// Matches the spec totals: 216pt (small/standard), 224pt (large).
    public var planeHeight: CGFloat { rowPitch * CGFloat(rowCount) }
    public var totalHeight: CGFloat { toolbarHeight + planeHeight + bottomInset }

    public static func resolve(width: CGFloat, height: CGFloat, isPad: Bool, isLandscape: Bool) -> KeyPlaneGeometry {
        let longEdge = max(width, height)
        if isPad {
            return isLandscape ? .padLandscape : .padPortrait
        }
        let sizeClass: SizeClass = longEdge < 700 ? .small : (longEdge < 900 ? .standard : .large)
        if isLandscape {
            return KeyPlaneGeometry(sizeClass: sizeClass, sideInset: 4, keyHeight: 38,
                                    rowPitch: sizeClass == .small ? 42.5 : 43.75, bottomInset: 0,
                                    keyCornerRadius: 10)
        }
        switch sizeClass {
        case .small: return .smallPortrait
        case .standard: return .standardPortrait
        case .large: return .largePortrait
        case .pad: return .padPortrait
        }
    }

    public static let smallPortrait = KeyPlaneGeometry(sizeClass: .small, sideInset: 6.5, keyHeight: 42, rowPitch: 54, bottomInset: 4, keyCornerRadius: 10)
    public static let standardPortrait = KeyPlaneGeometry(sizeClass: .standard, sideInset: 6.5, keyHeight: 43, rowPitch: 54, bottomInset: 3, keyCornerRadius: 10)
    public static let largePortrait = KeyPlaneGeometry(sizeClass: .large, sideInset: 6.5, keyHeight: 45, rowPitch: 56, bottomInset: 5.5, keyCornerRadius: 10)
    public static let padPortrait = KeyPlaneGeometry(sizeClass: .pad, sideInset: 6.5, keyHeight: 66, rowPitch: 79.5, bottomInset: 0, keyCornerRadius: 10)
    public static let padLandscape = KeyPlaneGeometry(sizeClass: .pad, sideInset: 6.5, keyHeight: 82, rowPitch: 99.5, bottomInset: 0, keyCornerRadius: 10)
}

/// A single key's resolved frame within the plane.
public struct KeyFrame: Equatable, Sendable {
    public let rect: CGRect
    public let key: Key
}

public enum Key: Equatable, Sendable {
    case character(String)
    case shift
    case backspace
    case symbols
    case shiftSymbols
    case space
    case `return`
    case globe
    case language
    case microphone

    public var isAction: Bool {
        switch self {
        case .character, .space: return false
        default: return true
        }
    }
}

/// One row is a list of (key, widthRatio) pairs. Ratios sum to 10.0.
public struct KeyRow: Equatable {
    public let entries: [(key: Key, ratio: CGFloat)]
    public let leadingSpacer: CGFloat
    public let trailingSpacer: CGFloat

    public init(leadingSpacer: CGFloat = 0, entries: [(key: Key, ratio: CGFloat)], trailingSpacer: CGFloat = 0) {
        self.leadingSpacer = leadingSpacer
        self.entries = entries
        self.trailingSpacer = trailingSpacer
    }

    public static func == (lhs: KeyRow, rhs: KeyRow) -> Bool {
        lhs.leadingSpacer == rhs.leadingSpacer && lhs.trailingSpacer == rhs.trailingSpacer
            && lhs.entries.count == rhs.entries.count
            && zip(lhs.entries, rhs.entries).allSatisfy { $0.key == $1.key && $0.ratio == $1.ratio }
    }
}

public enum KeyLayout {
    /// Row 4 adapts to globe availability and voice button placement. Ratios total 10.0.
    public static func bottomRow(needsGlobe: Bool, micInRow: Bool) -> KeyRow {
        switch (needsGlobe, micInRow) {
        case (false, false):
            return KeyRow(entries: [(.symbols, 1.25), (.language, 1.25), (.space, 5.0), (.return, 2.5)])
        case (true, false):
            return KeyRow(entries: [(.symbols, 1.15), (.globe, 1.05), (.language, 1.15), (.space, 4.45), (.return, 2.2)])
        case (false, true):
            return KeyRow(entries: [(.symbols, 1.25), (.language, 1.15), (.space, 3.9), (.microphone, 1.5), (.return, 2.2)])
        case (true, true):
            return KeyRow(entries: [(.symbols, 1.15), (.globe, 1.0), (.language, 1.05), (.space, 3.5), (.microphone, 1.35), (.return, 1.95)])
        }
    }

    public static func rows(page: KeyboardPage, needsGlobe: Bool, micInRow: Bool, language: TypingLanguage) -> [KeyRow] {
        let letters = letterRows(page: page, language: language)
        let home: [(key: Key, ratio: CGFloat)] = letters.home.map { (Key.character($0), 1.0) }
        return [
            KeyRow(entries: letters.top.map { (Key.character($0), 1.0) }),
            page.isSymbol ? KeyRow(entries: home)
                          : KeyRow(leadingSpacer: 0.5, entries: home, trailingSpacer: 0.5),
            KeyRow(entries: [(page.isSymbol ? .shiftSymbols : .shift, 1.5)]
                + letters.bottom.map { (Key.character($0), page.isSymbol ? 1.4 : 1.0) }
                + [(.backspace, 1.5)]),
            bottomRow(needsGlobe: needsGlobe, micInRow: micInRow),
        ]
    }

    private static func letterRows(page: KeyboardPage, language: TypingLanguage) -> (top: [String], home: [String], bottom: [String]) {
        switch page {
        case .normal, .shifted, .capslock:
            let top = Array("qwertyuiop")
            let home = Array("asdfghjkl")
            let bottom = Array("zxcvbnm")
            if page == .normal { return (top.map(String.init), home.map(String.init), bottom.map(String.init)) }
            return (top.map { $0.uppercased() }, home.map { $0.uppercased() }, bottom.map { $0.uppercased() })
        case .symbols1:
            guard language == .pinyin else {
                return (["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
                        ["-", "/", ":", ";", "(", ")", "$", "&", "@", "\""],
                        [".", ",", "?", "!", "'"])
            }
            return (["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
                    ["-", "/", "：", "；", "（", "）", "￥", "&", "@", "“"],
                    ["。", "，", "？", "！", "、"])
        case .symbols2:
            guard language == .pinyin else {
                return (["[", "]", "{", "}", "#", "%", "^", "*", "+", "="],
                        ["_", "\\", "|", "~", "<", ">", "€", "£", "¥", "•"],
                        [".", ",", "?", "!", "'"])
            }
            return (["【", "】", "《", "》", "#", "%", "^", "*", "+", "="],
                    ["_", "—", "…", "「", "」", "『", "』", "€", "£", "·"],
                    ["。", "，", "？", "！", "、"])
        }
    }
}

extension KeyboardPage {
    public var isSymbol: Bool { self == .symbols1 || self == .symbols2 }
}

/// Resolves key rects for a plane of a given width.
public enum KeyPlaneSolver {
    public static func solve(rows: [KeyRow], geometry: KeyPlaneGeometry, width: CGFloat) -> [KeyFrame] {
        let usable = width - geometry.sideInset * 2
        let unit = (usable - geometry.keyGap * 9) / 10
        var frames: [KeyFrame] = []
        for (index, row) in rows.enumerated() {
            let y = CGFloat(index) * geometry.rowPitch
            var x = geometry.sideInset + row.leadingSpacer * (unit + geometry.keyGap)
            for entry in row.entries {
                let w = entry.ratio * unit + (entry.ratio - 1) * geometry.keyGap
                frames.append(KeyFrame(rect: CGRect(x: x, y: y, width: w, height: geometry.keyHeight), key: entry.key))
                x += w + geometry.keyGap
            }
        }
        return frames
    }
}
