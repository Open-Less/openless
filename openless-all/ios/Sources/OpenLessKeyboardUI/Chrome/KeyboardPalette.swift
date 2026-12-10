import SwiftUI

/// SwiftUI bridge over the spec-fixed UIKit palette. Single source of truth stays in `KeyboardTheme`.
enum KeyboardPalette {
    static var keyText: Color { Color(uiColor: KeyboardTheme.keyText) }
    static var voiceBlue: Color { Color(uiColor: KeyboardTheme.voiceBlue) }
    static var voiceHighlight: Color { Color(uiColor: KeyboardTheme.voiceHighlight) }
    static var voiceGradientEnd: Color { Color(uiColor: KeyboardTheme.voiceGradientEnd) }
    static var recordingRed: Color { Color(uiColor: KeyboardTheme.recordingRed) }
    static var confirmGreen: Color { Color(uiColor: KeyboardTheme.confirmGreen) }
}
