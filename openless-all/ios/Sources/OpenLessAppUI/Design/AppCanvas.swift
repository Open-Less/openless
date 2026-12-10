import SwiftUI

/// L1 persistent shared canvas. Covers the top 54pt and bottom 34pt safe areas.
/// Light is `#ECEEF2` with a sky-blue radial atmosphere at the top; dark is flat `#000000`.
struct AppCanvas: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack(alignment: .top) {
            Tokens.Palette.canvas
            if scheme == .light {
                RadialGradient(colors: [Tokens.Palette.canvasGlow.opacity(0.55), .clear],
                               center: .top,
                               startRadius: 0,
                               endRadius: 420)
                .frame(height: 420)
            }
        }
        .ignoresSafeArea(.all)
    }
}

/// L1 canvas for pushed secondary pages: same source, opaque, so push and interactive pop
/// transition along a continuous curve instead of revealing a black gap.
struct SecondaryCanvas<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        ZStack {
            AppCanvas()
            content
        }
    }
}
