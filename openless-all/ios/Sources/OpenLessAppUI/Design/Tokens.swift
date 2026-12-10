import OpenLessDomain
import SwiftUI
import UIKit

extension UIColor {
    /// Six digits are opaque RGB; eight digits are ARGB, so hairline alphas survive.
    convenience init(hex: UInt32) {
        let alpha: CGFloat = hex > 0xFFFFFF ? CGFloat((hex >> 24) & 0xFF) / 255 : 1
        self.init(red: CGFloat((hex >> 16) & 0xFF) / 255,
                  green: CGFloat((hex >> 8) & 0xFF) / 255,
                  blue: CGFloat(hex & 0xFF) / 255,
                  alpha: alpha)
    }
}

extension Color {
    init(light: UInt32, dark: UInt32) {
        self.init(uiColor: UIColor { $0.userInterfaceStyle == .dark ? UIColor(hex: dark) : UIColor(hex: light) })
    }
}

/// Design tokens. Light is the elevated 2.5D canvas; dark is flat 2D.
enum Tokens {
    enum Palette {
        static let canvas = Color(light: 0xECEEF2, dark: 0x000000)
        static let canvasGlow = Color(light: 0x8EC5FF, dark: 0x000000)
        static let card = Color(light: 0xFFFFFF, dark: 0x1C1C1E)
        static let cardRaised = Color(light: 0xFFFFFF, dark: 0x2C2C2E)
        static let hairline = Color(light: 0x0F000000, dark: 0x26FFFFFF)
        static let textPrimary = Color(light: 0x000000, dark: 0xFFFFFF)
        static let textSecondary = Color(light: 0x6B6B70, dark: 0x9A9AA0)
        static let destructive = Color(light: 0xFF3B30, dark: 0xFF453A)
        static let brand = Color(light: 0x3D7EFF, dark: 0x3D7EFF)
        static let capsuleBlue = Color(light: 0x2563EB, dark: 0x3D7EFF)
    }

    enum Metric {
        static let cardMargin: CGFloat = 16
        static let cardRadius: CGFloat = 18
        static let rowRadius: CGFloat = 12
        static let rowMinHeight: CGFloat = 52
        static let iconTile: CGFloat = 29
        static let tabBottomClearance: CGFloat = 104
        static let fabClearance: CGFloat = 144
        static let toastTopOffset: CGFloat = 56
        static let fabSize: CGFloat = 56
        static let touchTarget: CGFloat = 44
    }

    static func accent(_ accent: Accent) -> Color {
        switch accent {
        case .blue: Color(light: 0x3D7EFF, dark: 0x3D7EFF)
        case .purple: Color(light: 0x8B5CF6, dark: 0xA78BFA)
        case .teal: Color(light: 0x14B8A6, dark: 0x2DD4BF)
        case .orange: Color(light: 0xF97316, dark: 0xFB923C)
        case .pink: Color(light: 0xEC4899, dark: 0xF472B6)
        case .sky: Color(light: 0x0EA5E9, dark: 0x38BDF8)
        case .cyan: Color(light: 0x06B6D4, dark: 0x22D3EE)
        case .emerald: Color(light: 0x10B981, dark: 0x34D399)
        }
    }
}

/// Official Kubai vector icons shipped in `Design.xcassets`.
enum Kubai {
    static func line(_ name: String) -> Image { Image("Line-\(name)", bundle: .module) }
    static func duo(_ name: String) -> Image { Image("Duo-\(name)", bundle: .module) }
    static var brand: Image { Image("OpenLessBrand", bundle: .module) }

    /// The catalog ships a duotone variant for some names only.
    static func hasDuo(_ name: String) -> Bool {
        UIImage(named: "Duo-\(name)", in: .module, compatibleWith: nil) != nil
    }
}
