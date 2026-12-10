import UIKit

/// Dictus iOS 26 palette. All values are spec-fixed.
public enum KeyboardTheme {
    public static func color(light: UIColor, dark: UIColor) -> UIColor {
        UIColor { $0.userInterfaceStyle == .dark ? dark : light }
    }

    private static func rgb(_ r: Int, _ g: Int, _ b: Int) -> UIColor {
        UIColor(red: CGFloat(r) / 255, green: CGFloat(g) / 255, blue: CGFloat(b) / 255, alpha: 1)
    }

    // Keys
    public static let keyFill = color(light: .white, dark: rgb(61, 61, 61))
    public static let functionKeyFill = color(light: .white, dark: rgb(61, 61, 61))
    public static let keyPressed = color(light: rgb(231, 232, 236), dark: rgb(38, 38, 38))
    public static let keySelected = color(light: rgb(0, 136, 255), dark: rgb(0, 145, 255))
    public static let popupFill = color(light: .white, dark: rgb(83, 83, 83))
    public static let keyText = color(light: .black, dark: .white)

    // Brand and voice
    public static let voiceBlue = UIColor(red: 0x3D / 255, green: 0x7E / 255, blue: 0xFF / 255, alpha: 1)
    public static let voiceHighlight = UIColor(red: 0x6B / 255, green: 0xA3 / 255, blue: 0xFF / 255, alpha: 1)
    public static let voiceGradientEnd = UIColor(red: 0x25 / 255, green: 0x63 / 255, blue: 0xEB / 255, alpha: 1)
    public static let recordingRed = UIColor(red: 0xEF / 255, green: 0x44 / 255, blue: 0x44 / 255, alpha: 1)
    public static let confirmGreen = UIColor(red: 0x22 / 255, green: 0xC5 / 255, blue: 0x5E / 255, alpha: 1)

    /// iOS 26+ uses 10pt key corners; older systems fall back to 5pt.
    public static func keyCornerRadius(isLiquidGlass: Bool) -> CGFloat { isLiquidGlass ? 10 : 5 }
}
