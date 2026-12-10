import OpenLessApplication
import OpenLessDomain
import OpenLessKeyboardUI
import SwiftUI
import UIKit

/// Keyboard settings. The preview is drawn by the real `KeyPlaneView`, so proportions,
/// toolbar height, colours and corner radii are 1:1 with the shipping keyboard.
struct KeyboardSettingsScreen: View {
    let session: AppSession
    @Environment(\.dialogs) private var dialogs

    private var preferences: KeyboardPreferences { session.snapshot.preferences.keyboard }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    preview
                    SectionLabel(text: "高度")
                    heightControl
                    SectionLabel(text: "语音按钮")
                    placementControl
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, 40)
            }
        }
        .navigationTitle("键盘设置")
        .navigationBarTitleDisplayMode(.inline)
    }

    private var scale: CGFloat { CGFloat(preferences.height.rawValue) / 100 }

    private var preview: some View {
        VStack(spacing: 0) {
            KeyboardPreviewToolbar(showsMicrophone: preferences.voicePlacement == .toolbar)
            KeyboardPreviewPlane(micInRow: preferences.voicePlacement == .bottom)
        }
        .frame(width: 340)
        .scaleEffect(scale, anchor: .top)
        .frame(height: (52 + KeyPlaneGeometry.standardPortrait.planeHeight) * scale, alignment: .top)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 16)
        .background(Color.black.opacity(0.04), in: RoundedRectangle(cornerRadius: 20, style: .continuous))
    }

    private var heightControl: some View {
        RigidGroupCard {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text("键盘高度")
                        .font(.body)
                        .foregroundStyle(Tokens.Palette.textPrimary)
                    Spacer(minLength: 8)
                    Text("\(preferences.height.rawValue)%")
                        .font(.system(size: 17))
                        .foregroundStyle(Tokens.Palette.textSecondary)
                    if preferences.height != .standard {
                        Button("重置") { set(\.height, to: KeyboardHeight.standard) }
                            .font(.system(size: 15))
                            .buttonStyle(.borderless)
                    }
                }
                Slider(value: Binding(get: { Double(preferences.height.rawValue) },
                                      set: { value in
                                          let snapped = KeyboardHeight.allCases.min { abs(Double($0.rawValue) - value) < abs(Double($1.rawValue) - value) } ?? .standard
                                          set(\.height, to: snapped)
                                      }),
                       in: 90...120,
                       step: 10)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
        }
    }

    private var placementControl: some View {
        RigidGroupCard {
            MenuSettingRow(icon: "waveform",
                           title: "语音按钮位置",
                           selection: preferences.voicePlacement,
                           options: [(.toolbar, "工具栏"), (.bottom, "底行"), (.space, "长按空格")],
                           onSelect: { set(\.voicePlacement, to: $0) })
        }
    }

    private func set<Value>(_ keyPath: WritableKeyPath<KeyboardPreferences, Value>, to value: Value) {
        var next = session.snapshot.preferences
        next.keyboard[keyPath: keyPath] = value
        try? session.change(\.keyboard, to: next.keyboard)
    }
}

private struct KeyboardPreviewToolbar: View {
    let showsMicrophone: Bool

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "doc.on.clipboard")
                .font(.system(size: 18))
                .foregroundStyle(Tokens.Palette.textPrimary)
                .frame(width: 36, height: 36)
            Spacer(minLength: 0)
            HStack(spacing: 4) {
                Image(systemName: "wand.and.stars")
                    .font(.system(size: 13))
                Text("原文")
                    .font(.system(size: 13))
            }
            .padding(.horizontal, 10)
            .frame(height: 30)
            .background(Color.primary.opacity(0.08), in: Capsule())
            if showsMicrophone {
                Image(systemName: "mic.fill")
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 56, height: 36)
                    .background(Tokens.Palette.brand, in: Capsule())
            }
        }
        .padding(.horizontal, 8)
        .frame(height: 52)
    }
}

private struct KeyboardPreviewPlane: UIViewRepresentable {
    let micInRow: Bool

    func makeUIView(context: Context) -> PreviewPlane {
        let view = PreviewPlane()
        view.micInRow = micInRow
        return view
    }

    func updateUIView(_ view: PreviewPlane, context: Context) {
        view.micInRow = micInRow
        view.setNeedsLayout()
    }
}

private final class PreviewPlane: UIView {
    let plane = KeyPlaneView()
    var micInRow = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        addSubview(plane)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    override var intrinsicContentSize: CGSize {
        CGSize(width: UIView.noIntrinsicMetric, height: KeyPlaneGeometry.standardPortrait.planeHeight)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        plane.frame = bounds
        plane.apply(page: .normal,
                    geometry: .standardPortrait,
                    needsGlobe: true,
                    micInRow: micInRow,
                    language: .english,
                    returnTitle: "换行",
                    returnHighlighted: false)
    }
}
