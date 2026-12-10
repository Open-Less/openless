import SwiftUI

/// Catalog icon at a fixed size. Duotone keeps its artwork; line icons are near-black
/// templates, so they are tinted to stay legible in dark mode.
struct KubaiIcon: View {
    let name: String
    var size: CGFloat
    var tint: Color = Tokens.Palette.textPrimary

    var body: some View {
        if Kubai.hasDuo(name) {
            Kubai.duo(name)
                .renderingMode(.original)
                .resizable().scaledToFit()
                .frame(width: size, height: size)
        } else {
            Kubai.line(name)
                .renderingMode(.template)
                .resizable().scaledToFit()
                .foregroundStyle(tint)
                .frame(width: size, height: size)
        }
    }
}

/// 29×29pt Kubai duotone tile aligned with iOS 26 Settings.
struct DuoIconTile: View {
    let name: String

    var body: some View {
        KubaiIcon(name: name, size: Tokens.Metric.iconTile)
    }
}

/// Settings row: icon tile, title, trailing value, chevron. Minimum 52pt tall.
struct SettingRow: View {
    let icon: String
    let title: String
    var value: String?
    var showsChevron = true
    var tint: Color = Tokens.Palette.textPrimary

    var body: some View {
        HStack(spacing: 12) {
            DuoIconTile(name: icon)
            Text(title)
                .font(.body)
                .foregroundStyle(Tokens.Palette.textPrimary)
            Spacer(minLength: 8)
            if let value {
                Text(value)
                    .font(.system(size: 17))
                    .foregroundStyle(Tokens.Palette.textSecondary)
                    .lineLimit(1)
            }
            if showsChevron {
                Image(systemName: "chevron.right")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Tokens.Palette.textSecondary.opacity(0.6))
            }
        }
        .padding(.horizontal, 14)
        .frame(minHeight: Tokens.Metric.rowMinHeight)
        .contentShape(Rectangle())
    }
}

/// Row whose trailing control is a native iOS `Menu`.
struct MenuSettingRow<Value: Hashable>: View {
    let icon: String
    let title: String
    let selection: Value
    let options: [(value: Value, label: String)]
    let onSelect: (Value) -> Void

    var body: some View {
        HStack(spacing: 12) {
            DuoIconTile(name: icon)
            Text(title)
                .font(.body)
                .foregroundStyle(Tokens.Palette.textPrimary)
            Spacer(minLength: 8)
            Menu {
                ForEach(options, id: \.value) { option in
                    Button { onSelect(option.value) } label: {
                        HStack {
                            Text(option.label)
                            if option.value == selection { Image(systemName: "checkmark") }
                        }
                    }
                }
            } label: {
                HStack(spacing: 4) {
                    Text(options.first { $0.value == selection }?.label ?? "")
                        .font(.system(size: 17))
                        .foregroundStyle(Tokens.Palette.textSecondary)
                    Image(systemName: "chevron.up.chevron.down")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Tokens.Palette.textSecondary.opacity(0.6))
                }
                .frame(minHeight: Tokens.Metric.touchTarget)
            }
        }
        .padding(.leading, 14)
        .padding(.trailing, 10)
        .frame(minHeight: Tokens.Metric.rowMinHeight)
    }
}

struct ToggleSettingRow: View {
    let icon: String
    let title: String
    @Binding var isOn: Bool

    var body: some View {
        HStack(spacing: 12) {
            DuoIconTile(name: icon)
            Text(title)
                .font(.body)
                .foregroundStyle(Tokens.Palette.textPrimary)
            Spacer(minLength: 8)
            Toggle("", isOn: $isOn)
                .labelsHidden()
        }
        .padding(.horizontal, 14)
        .frame(minHeight: Tokens.Metric.rowMinHeight)
    }
}

struct SectionLabel: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(Tokens.Palette.textSecondary)
            .padding(.horizontal, Tokens.Metric.cardMargin)
            .padding(.top, 20)
            .padding(.bottom, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct StatTile: View {
    let title: String
    let value: String
    let unit: String

    var body: some View {
        RigidCardContainer {
            VStack(alignment: .leading, spacing: 6) {
                Text(title)
                    .font(.footnote)
                    .foregroundStyle(Tokens.Palette.textSecondary)
                HStack(alignment: .firstTextBaseline, spacing: 4) {
                    Text(value)
                        .font(.system(size: 30, weight: .semibold, design: .rounded))
                        .foregroundStyle(Tokens.Palette.textPrimary)
                    Text(unit)
                        .font(.footnote)
                        .foregroundStyle(Tokens.Palette.textSecondary)
                }
            }
        }
    }
}

struct EmptyHint: View {
    let icon: String
    let text: String

    var body: some View {
        VStack(spacing: 10) {
            KubaiIcon(name: icon, size: 40)
                .opacity(0.5)
            Text(text)
                .font(.footnote)
                .foregroundStyle(Tokens.Palette.textSecondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 40)
    }
}

/// Root-page scroll container. Reserves 104pt of clearance above the native tab bar.
struct RootScroll<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        ScrollView {
            content
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, Tokens.Metric.fabClearance)
        }
        .scrollDismissesKeyboard(.interactively)
    }
}
