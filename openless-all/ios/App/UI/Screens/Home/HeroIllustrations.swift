import OpenLessShared
import SwiftUI

// MARK: - Overview Vector Hero Illustrations (SwiftUI Vector Shapes + Kubai Icons)

/// Hero 1: Miniature 1:1 OpenLess Dictus keyboard illustration showing style capsule,
/// QWERTY keycaps, and the signature `#3D7EFF` dictation trigger.
struct KeyboardHeroIllustration: View {
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor

  private var trayFill: Color {
    colorScheme == .dark
      ? Color(red: 28 / 255, green: 28 / 255, blue: 30 / 255)
      : Color(red: 214 / 255, green: 218 / 255, blue: 227 / 255)
  }

  private var keyFill: Color {
    colorScheme == .dark
      ? Color(red: 58 / 255, green: 58 / 255, blue: 62 / 255)
      : Color.white
  }

  private var modifierFill: Color {
    colorScheme == .dark
      ? Color(red: 44 / 255, green: 44 / 255, blue: 46 / 255)
      : Color(red: 194 / 255, green: 199 / 255, blue: 210 / 255)
  }

  var body: some View {
    let _ = appAccentColor
    VStack(spacing: 4) {
      HStack(spacing: 5) {
        HStack(spacing: 3) {
          KubaiLineIcon(.sparkles, size: 8, strokeWidth: 2.0)
            .foregroundStyle(AppDesign.accent)
          Text("轻度润色")
            .font(.system(size: 7.5, weight: .semibold))
            .foregroundStyle(AppDesign.ink)
        }
        .padding(.horizontal, 6)
        .frame(height: 15)
        .background(Capsule().fill(keyFill))

        Spacer(minLength: 2)

        ZStack {
          Circle()
            .fill(AppDesign.dictusBlue.opacity(0.20))
            .frame(width: 21, height: 21)
          Circle()
            .fill(AppDesign.dictusBlue)
            .frame(width: 16, height: 16)
          KubaiLineIcon(.mic, size: 8, strokeWidth: 2.1)
            .foregroundStyle(.white)
        }
      }
      .padding(.horizontal, 6)
      .padding(.top, 5)

      keyRow(count: 9)
      keyRow(count: 8)
        .padding(.horizontal, 6)

      HStack(spacing: 3) {
        RoundedRectangle(cornerRadius: 3, style: .continuous)
          .fill(modifierFill)
          .frame(width: 16, height: 13)
        ForEach(0..<6, id: \.self) { _ in
          RoundedRectangle(cornerRadius: 3, style: .continuous)
            .fill(keyFill)
            .frame(height: 13)
        }
        RoundedRectangle(cornerRadius: 3, style: .continuous)
          .fill(modifierFill)
          .frame(width: 16, height: 13)
      }

      HStack(spacing: 3) {
        RoundedRectangle(cornerRadius: 3, style: .continuous)
          .fill(modifierFill)
          .frame(width: 22, height: 13)
        RoundedRectangle(cornerRadius: 3, style: .continuous)
          .fill(keyFill)
          .frame(height: 13)
          .overlay(
            Capsule()
              .fill(AppDesign.dictusBlue.opacity(0.35))
              .frame(width: 22, height: 2.5)
          )
        RoundedRectangle(cornerRadius: 3, style: .continuous)
          .fill(AppDesign.dictusBlue)
          .frame(width: 26, height: 13)
          .overlay(
            Text("换行")
              .font(.system(size: 6, weight: .semibold))
              .foregroundStyle(.white)
          )
      }
      .padding(.bottom, 5)
    }
    .padding(.horizontal, 6)
    .frame(width: 154, height: 96)
    .background(
      RoundedRectangle(cornerRadius: 12, style: .continuous)
        .fill(trayFill)
    )
    .overlay(
      RoundedRectangle(cornerRadius: 12, style: .continuous)
        .strokeBorder(AppDesign.cardBorder, lineWidth: 0.5)
    )
    .shadow(color: colorScheme == .dark ? .clear : Color.black.opacity(0.08), radius: 8, x: 0, y: 4)
  }

  private func keyRow(count: Int) -> some View {
    HStack(spacing: 3) {
      ForEach(0..<count, id: \.self) { _ in
        RoundedRectangle(cornerRadius: 3, style: .continuous)
          .fill(keyFill)
          .frame(height: 13)
      }
    }
  }
}

/// Hero 2: Polish & multi-language translation vector showcase illustration.
struct PolishHeroIllustration: View {
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor

  var body: some View {
    let _ = appAccentColor
    ZStack {
      VStack(alignment: .leading, spacing: 4) {
        HStack(spacing: 4) {
          KubaiLineIcon(.translate, size: 10, strokeWidth: 2.0)
            .foregroundStyle(AppDesign.teal)
          Text("实时翻译")
            .font(.system(size: 8.5, weight: .semibold))
            .foregroundStyle(AppDesign.teal)
            .lineLimit(1)
        }
        Text("多语种一键切换")
          .font(.system(size: 7.5, weight: .medium))
          .foregroundStyle(AppDesign.inkSecondary)
          .lineLimit(1)
        Text("中英日韩即时输出")
          .font(.system(size: 7, weight: .regular))
          .foregroundStyle(AppDesign.inkTertiary)
          .lineLimit(1)
      }
      .padding(9)
      .frame(width: 108, alignment: .leading)
      .background(
        RoundedRectangle(cornerRadius: 12, style: .continuous)
          .fill(AppDesign.surfaceSecondary)
      )
      .overlay(
        RoundedRectangle(cornerRadius: 12, style: .continuous)
          .strokeBorder(AppDesign.cardBorder, lineWidth: 0.5)
      )
      .offset(x: 24, y: -15)
      .rotationEffect(.degrees(4))

      VStack(alignment: .leading, spacing: 4) {
        HStack(spacing: 5) {
          ZStack {
            Circle()
              .fill(AppDesign.accentSoft)
              .frame(width: 18, height: 18)
            KubaiLineIcon(.sparkles, size: 10, strokeWidth: 2.0)
              .foregroundStyle(AppDesign.accent)
          }
          Text("轻度润色")
            .font(.system(size: 9, weight: .semibold))
            .foregroundStyle(AppDesign.accent)
            .lineLimit(1)
          Spacer(minLength: 0)
        }
        Text("自然清晰表达")
          .font(.system(size: 8.5, weight: .medium))
          .foregroundStyle(AppDesign.ink)
          .lineLimit(1)
        Text("自动去除口语赘词")
          .font(.system(size: 7.5, weight: .regular))
          .foregroundStyle(AppDesign.inkSecondary)
          .lineLimit(1)
      }
      .padding(10)
      .frame(width: 126, alignment: .leading)
      .background(
        RoundedRectangle(cornerRadius: 13, style: .continuous)
          .fill(AppDesign.surface)
      )
      .overlay(
        RoundedRectangle(cornerRadius: 13, style: .continuous)
          .strokeBorder(AppDesign.accent.opacity(0.30), lineWidth: 0.75)
      )
      .shadow(color: colorScheme == .dark ? .clear : Color.black.opacity(0.08), radius: 8, x: 0, y: 4)
      .offset(x: -14, y: 12)
    }
    .frame(width: 154, height: 96)
  }
}

/// Hero 3: End-to-End Encrypted styles & dictionary cloud sync vector illustration.
struct CloudSyncHeroIllustration: View {
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor

  var body: some View {
    let _ = appAccentColor
    ZStack {
      // Soft ambient backdrop halo harmonized with the blue banner gradient
      Ellipse()
        .fill(
          RadialGradient(
            colors: colorScheme == .dark
              ? [AppDesign.accent.opacity(0.18), AppDesign.accent.opacity(0.0)]
              : [Color.white.opacity(0.62), Color.white.opacity(0.0)],
            center: .center,
            startRadius: 6,
            endRadius: 62
          )
        )
        .frame(width: 132, height: 82)
        .offset(y: -4)

      SyncArcShape()
        .stroke(
          LinearGradient(
            colors: [
              AppDesign.accent.opacity(colorScheme == .dark ? 0.38 : 0.45),
              AppDesign.accent.opacity(colorScheme == .dark ? 0.72 : 0.80),
              AppDesign.accent.opacity(colorScheme == .dark ? 0.38 : 0.45),
            ],
            startPoint: .leading,
            endPoint: .trailing
          ),
          style: StrokeStyle(lineWidth: 1.8, lineCap: .round, dash: [4, 4])
        )
        .frame(width: 88, height: 34)
        .offset(y: -2)

      miniBadge(icon: .book, tint: AppDesign.manualGreen, label: "词典")
        .offset(x: -44, y: 15)

      miniBadge(icon: .sparkles, tint: AppDesign.accent, label: "风格")
        .offset(x: 44, y: 15)

      ZStack {
        RoundedRectangle(cornerRadius: 14, style: .continuous)
          .fill(AppDesign.surface)
          .frame(width: 58, height: 42)
          .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
              .strokeBorder(AppDesign.accent.opacity(0.32), lineWidth: 0.75)
          )
          .shadow(color: colorScheme == .dark ? .clear : Color.black.opacity(0.08), radius: 8, x: 0, y: 4)

        HStack(spacing: 4) {
          KubaiLineIcon(.cloud, size: 17, strokeWidth: 1.9)
            .foregroundStyle(AppDesign.accent)
          KubaiLineIcon(.lock, size: 13, strokeWidth: 2.0)
            .foregroundStyle(AppDesign.teal)
        }
      }
      .offset(y: -18)
    }
    .frame(width: 154, height: 96)
  }

  private func miniBadge(icon: KubaiLineName, tint: Color, label: String) -> some View {
    HStack(spacing: 4) {
      KubaiLineIcon(icon, size: 12, strokeWidth: 2.0)
        .foregroundStyle(tint)
      Text(label)
        .font(.system(size: 10, weight: .semibold))
        .foregroundStyle(AppDesign.ink)
    }
    .padding(.horizontal, 9)
    .padding(.vertical, 6)
    .background(
      RoundedRectangle(cornerRadius: 10, style: .continuous)
        .fill(AppDesign.surface)
    )
    .overlay(
      RoundedRectangle(cornerRadius: 10, style: .continuous)
        .strokeBorder(AppDesign.cardBorder, lineWidth: 0.5)
    )
    .shadow(color: colorScheme == .dark ? .clear : Color.black.opacity(0.05), radius: 5, x: 0, y: 2)
  }
}

private nonisolated struct SyncArcShape: Shape {
  nonisolated func path(in rect: CGRect) -> Path {
    var path = Path()
    path.move(to: CGPoint(x: rect.minX, y: rect.maxY))
    path.addQuadCurve(
      to: CGPoint(x: rect.maxX, y: rect.maxY),
      control: CGPoint(x: rect.midX, y: rect.minY - 8)
    )
    return path
  }
}
