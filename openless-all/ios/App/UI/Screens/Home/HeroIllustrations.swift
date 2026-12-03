import SwiftUI

// MARK: - Overview Vector Hero Illustrations (SwiftUI Vector Shapes + Kubai Icons)

/// Hero 1: Miniature 1:1 OpenLess Dictus keyboard illustration showing style capsule,
/// QWERTY keycaps, and the signature `#3D7EFF` dictation trigger.
struct KeyboardHeroIllustration: View {
  @Environment(\.colorScheme) private var colorScheme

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
    VStack(spacing: 4) {
      // Toolbar strip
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

      // 3 compact QWERTY rows + space row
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

  var body: some View {
    ZStack {
      // Back translation badge card
      VStack(alignment: .leading, spacing: 5) {
        HStack(spacing: 4) {
          KubaiLineIcon(.translate, size: 10, strokeWidth: 2.0)
            .foregroundStyle(AppDesign.teal)
          RoundedRectangle(cornerRadius: 2)
            .fill(AppDesign.teal.opacity(0.25))
            .frame(width: 34, height: 5)
        }
        RoundedRectangle(cornerRadius: 2.5)
          .fill(AppDesign.inkTertiary.opacity(0.35))
          .frame(width: 82, height: 5)
        RoundedRectangle(cornerRadius: 2.5)
          .fill(AppDesign.inkTertiary.opacity(0.25))
          .frame(width: 58, height: 5)
      }
      .padding(10)
      .background(
        RoundedRectangle(cornerRadius: 12, style: .continuous)
          .fill(AppDesign.surfaceSecondary)
      )
      .overlay(
        RoundedRectangle(cornerRadius: 12, style: .continuous)
          .strokeBorder(AppDesign.cardBorder, lineWidth: 0.5)
      )
      .offset(x: 24, y: -14)
      .rotationEffect(.degrees(4))

      // Front polished output card
      VStack(alignment: .leading, spacing: 6) {
        HStack(spacing: 5) {
          ZStack {
            Circle()
              .fill(AppDesign.accentSoft)
              .frame(width: 18, height: 18)
            KubaiLineIcon(.sparkles, size: 10, strokeWidth: 2.0)
              .foregroundStyle(AppDesign.accent)
          }
          RoundedRectangle(cornerRadius: 2.5)
            .fill(AppDesign.accent.opacity(0.85))
            .frame(width: 46, height: 5.5)
          Spacer(minLength: 0)
        }
        RoundedRectangle(cornerRadius: 2.5)
          .fill(AppDesign.ink.opacity(colorScheme == .dark ? 0.72 : 0.65))
          .frame(width: 96, height: 5.5)
        RoundedRectangle(cornerRadius: 2.5)
          .fill(AppDesign.inkSecondary.opacity(0.45))
          .frame(width: 72, height: 5.5)
      }
      .padding(11)
      .frame(width: 126)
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

  var body: some View {
    ZStack {
      // Subtle encrypted sync arc
      SyncArcShape()
        .stroke(
          LinearGradient(
            colors: [AppDesign.accent.opacity(0.35), AppDesign.teal.opacity(0.75), AppDesign.accent.opacity(0.35)],
            startPoint: .leading,
            endPoint: .trailing
          ),
          style: StrokeStyle(lineWidth: 2, lineCap: .round, dash: [4, 4])
        )
        .frame(width: 108, height: 46)
        .offset(y: 4)

      // Left tile: Dictionary
      miniBadge(icon: .book, tint: AppDesign.manualGreen, label: "词典")
        .offset(x: -44, y: 14)

      // Right tile: Styles
      miniBadge(icon: .sparkles, tint: AppDesign.accent, label: "风格")
        .offset(x: 44, y: 14)

      // Top Center: E2EE Cloud + Lock Shield
      ZStack {
        RoundedRectangle(cornerRadius: 14, style: .continuous)
          .fill(AppDesign.surface)
          .frame(width: 58, height: 42)
          .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
              .strokeBorder(AppDesign.accent.opacity(0.35), lineWidth: 0.75)
          )
          .shadow(color: colorScheme == .dark ? .clear : Color.black.opacity(0.08), radius: 8, x: 0, y: 3)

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
