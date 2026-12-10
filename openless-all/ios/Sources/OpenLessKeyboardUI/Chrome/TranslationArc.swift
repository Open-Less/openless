import OpenLessDomain
import SwiftUI

/// Arc selector for translation target languages, shown on long press.
/// The bottom strip is an explicit cancel zone.
public struct TranslationArc: View {
    public var targets: [TargetLanguage]
    public var selected: TargetLanguage?
    public var onSelect: (TargetLanguage) -> Void
    public var onCancel: () -> Void

    @State private var page = 0

    private let pageSize = 6
    private let chipWidth: CGFloat = 52
    private let radiusY: CGFloat = 78
    private let baseline: CGFloat = 34

    public init(targets: [TargetLanguage], selected: TargetLanguage?, onSelect: @escaping (TargetLanguage) -> Void, onCancel: @escaping () -> Void) {
        self.targets = targets
        self.selected = selected
        self.onSelect = onSelect
        self.onCancel = onCancel
    }

    private var pages: [[TargetLanguage]] {
        guard !targets.isEmpty else { return [] }
        return stride(from: 0, to: targets.count, by: pageSize).map {
            Array(targets[$0..<min($0 + pageSize, targets.count)])
        }
    }

    private var current: [TargetLanguage] {
        guard !pages.isEmpty else { return [] }
        return pages[min(page, pages.count - 1)]
    }

    public var body: some View {
        VStack(spacing: 10) {
            GeometryReader { proxy in
                let radiusX = max(60, proxy.size.width / 2 - chipWidth / 2 - 8)
                ZStack {
                    ForEach(Array(current.enumerated()), id: \.element.id) { index, language in
                        let angle = angle(for: index, count: current.count)
                        chip(language)
                            .offset(x: cos(angle) * radiusX, y: sin(angle) * radiusY + baseline)
                    }
                }
                .frame(width: proxy.size.width, height: proxy.size.height)
            }
            .frame(height: 150)

            if pages.count > 1 {
                HStack(spacing: 6) {
                    ForEach(pages.indices, id: \.self) { index in
                        Circle()
                            .fill(index == page ? KeyboardPalette.voiceBlue : Color.secondary.opacity(0.3))
                            .frame(width: 6, height: 6)
                    }
                }
                .onTapGesture { page = (page + 1) % pages.count }
            }

            Button(action: onCancel) {
                Text("取消")
                    .font(.system(size: 14))
                    .frame(maxWidth: .infinity)
                    .frame(height: 36)
            }
            .buttonStyle(.plain)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .padding(12)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    private func angle(for index: Int, count: Int) -> CGFloat {
        guard count > 1 else { return -.pi / 2 }
        let span: CGFloat = .pi
        let step = span / CGFloat(count - 1)
        return .pi + step * CGFloat(index)
    }

    private func chip(_ language: TargetLanguage) -> some View {
        Button { onSelect(language) } label: {
            Text(language.code)
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(language == selected ? .white : .primary)
                .frame(width: chipWidth, height: 40)
                .background(language == selected ? KeyboardPalette.voiceBlue : Color.primary.opacity(0.08),
                            in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .buttonStyle(.plain)
    }
}
