import SwiftUI

/// L3 rigid card. Plate, stroke, shadow and every inner label live in one composited group,
/// so peel-off, refill and morph transforms move the shell and its text 1:1.
struct RigidCardContainer<Content: View>: View {
    var padding: CGFloat = 14
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Tokens.Palette.card, in: RoundedRectangle(cornerRadius: Tokens.Metric.cardRadius, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Metric.cardRadius, style: .continuous)
                    .strokeBorder(Tokens.Palette.hairline, lineWidth: 0.5)
            )
            .shadow(color: .black.opacity(0.06), radius: 10, x: 0, y: 4)
            .compositingGroup()
    }
}

/// A grouped settings-style card: rows are separated by hairlines inside one rigid plate.
struct RigidGroupCard<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        VStack(spacing: 0) { content }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Tokens.Palette.card, in: RoundedRectangle(cornerRadius: Tokens.Metric.cardRadius, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Metric.cardRadius, style: .continuous)
                    .strokeBorder(Tokens.Palette.hairline, lineWidth: 0.5)
            )
            .compositingGroup()
    }
}

struct CardDivider: View {
    var body: some View {
        Tokens.Palette.hairline
            .frame(height: 0.5)
            .padding(.leading, 52)
    }
}
