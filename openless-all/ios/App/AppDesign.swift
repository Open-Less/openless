import OpenLessShared
import SwiftUI
import UIKit

extension Color {
  init(rgb: UInt32) {
    self.init(red: Double((rgb >> 16) & 255) / 255,
              green: Double((rgb >> 8) & 255) / 255,
              blue: Double(rgb & 255) / 255)
  }
}

extension ToolbarContent {
  @ToolbarContentBuilder
  func toolbarGlassHidden() -> some ToolbarContent {
    if #available(iOS 26.0, *) {
      sharedBackgroundVisibility(.hidden)
    } else {
      self
    }
  }
}

/// Unified design tokens aligned with `docs/design/mobile-design-summary.md` and
/// `docs/design/mobile-ui-wireframe.html` (Apple Liquid Glass + Flat 2D Dark Mode).
enum AppDesign {
  // MARK: - Brand & Semantic Colors

  static var accent: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 10 / 255, green: 132 / 255, blue: 255 / 255, alpha: 1) // #0A84FF
        : UIColor(red: 43 / 255, green: 94 / 255, blue: 237 / 255, alpha: 1)  // #2B5EED
    })
  }

  static var accentSoft: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 10 / 255, green: 132 / 255, blue: 255 / 255, alpha: 0.16)
        : UIColor(red: 43 / 255, green: 94 / 255, blue: 237 / 255, alpha: 0.10)
    })
  }

  static var canvas: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor.black // Pure flat 2D #000000
        : UIColor(red: 236 / 255, green: 238 / 255, blue: 242 / 255, alpha: 1) // #ECEEF2
    })
  }

  static var surface: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 28 / 255, green: 28 / 255, blue: 30 / 255, alpha: 1) // #1C1C1E
        : UIColor(red: 248 / 255, green: 249 / 255, blue: 251 / 255, alpha: 1) // #F8F9FB
    })
  }

  static var surfaceSecondary: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 44 / 255, green: 44 / 255, blue: 46 / 255, alpha: 1) // #2C2C2E
        : UIColor(red: 227 / 255, green: 230 / 255, blue: 236 / 255, alpha: 1) // #E3E6EC
    })
  }

  static var surfaceTertiary: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 58 / 255, green: 58 / 255, blue: 60 / 255, alpha: 1) // #3A3A3C
        : UIColor(red: 213 / 255, green: 217 / 255, blue: 226 / 255, alpha: 1) // #D5D9E2
    })
  }

  static var ink: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor.white
        : UIColor(red: 17 / 255, green: 24 / 255, blue: 39 / 255, alpha: 1) // #111827
    })
  }

  static var inkSecondary: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 235 / 255, green: 235 / 255, blue: 245 / 255, alpha: 0.60)
        : UIColor(red: 31 / 255, green: 41 / 255, blue: 55 / 255, alpha: 0.62)
    })
  }

  static var inkTertiary: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 235 / 255, green: 235 / 255, blue: 245 / 255, alpha: 0.30)
        : UIColor(red: 31 / 255, green: 41 / 255, blue: 55 / 255, alpha: 0.36)
    })
  }

  static var cardBorder: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor.white.withAlphaComponent(0.08)
        : UIColor(red: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.08)
    })
  }

  static var separator: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 84 / 255, green: 84 / 255, blue: 88 / 255, alpha: 0.65)
        : UIColor(red: 31 / 255, green: 41 / 255, blue: 55 / 255, alpha: 0.14)
    })
  }

  static var success: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 48 / 255, green: 209 / 255, blue: 88 / 255, alpha: 1) // #30D158
        : UIColor(red: 52 / 255, green: 199 / 255, blue: 89 / 255, alpha: 1) // #34C759
    })
  }

  static var danger: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 255 / 255, green: 69 / 255, blue: 58 / 255, alpha: 1) // #FF453A
        : UIColor(red: 255 / 255, green: 59 / 255, blue: 48 / 255, alpha: 1) // #FF3B30
    })
  }

  static var teal: Color {
    Color(UIColor { @Sendable traits in
      traits.userInterfaceStyle == .dark
        ? UIColor(red: 64 / 255, green: 203 / 255, blue: 224 / 255, alpha: 1) // #40CBE0
        : UIColor(red: 48 / 255, green: 176 / 255, blue: 199 / 255, alpha: 1) // #30B0C7
    })
  }

  static var manualGreen: Color {
    Color(red: 36 / 255, green: 168 / 255, blue: 92 / 255)
  }

  static var dictusBlue: Color {
    Color(red: 61 / 255, green: 126 / 255, blue: 255 / 255) // #3D7EFF
  }

  // MARK: - Spacing & Radii

  enum Space {
    static let page: CGFloat = 16
    static let section: CGFloat = 24
    static let card: CGFloat = 16
    static let item: CGFloat = 12
    static let dockClearance: CGFloat = 104
    static let searchBarClearance: CGFloat = 84
  }

  enum Radius {
    static let card: CGFloat = 24
    static let panel: CGFloat = 20
    static let sheet: CGFloat = 28
    static let control: CGFloat = 12
    static let tile: CGFloat = 12
    static let inner: CGFloat = 8
    static let chip: CGFloat = 6
  }

  enum Motion {
    static let spring = Animation.spring(response: 0.36, dampingFraction: 0.82)
    static let quickSpring = Animation.spring(response: 0.28, dampingFraction: 0.86)
    static let menuOpen = Animation.spring(response: 0.38, dampingFraction: 0.78)
    static let menuClose = Animation.spring(response: 0.27, dampingFraction: 0.90)
    static let gentle = Animation.easeOut(duration: 0.22)
    static let cardPeel = Animation.timingCurve(0.2, 0.65, 0.38, 1, duration: 0.36)

    static func resolve(_ animation: Animation, reduceMotion: Bool) -> Animation {
      reduceMotion ? .easeOut(duration: 0.14) : animation
    }
  }
}

private struct CardPeelMask: Shape {
  var progress: CGFloat
  var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func path(in rect: CGRect) -> Path {
    let cut = 2 * progress
    let width = rect.width
    let height = rect.height
    var path = Path()
    if cut < 1 {
      path.move(to: .zero)
      path.addLine(to: CGPoint(x: width, y: 0))
      path.addLine(to: CGPoint(x: width, y: height))
      path.addLine(to: CGPoint(x: width * cut, y: height))
      path.addQuadCurve(to: CGPoint(x: 0, y: height * (1 - cut)),
                        control: CGPoint(x: width * cut * 0.59, y: height * (1 - cut * 0.56)))
    } else {
      path.move(to: CGPoint(x: width * (cut - 1), y: 0))
      path.addLine(to: CGPoint(x: width, y: 0))
      path.addLine(to: CGPoint(x: width, y: height * (2 - cut)))
      path.addQuadCurve(to: CGPoint(x: width * (cut - 1), y: 0),
                        control: CGPoint(x: width * (cut - 0.45), y: height * (2 - cut) * 0.42))
    }
    path.closeSubpath()
    return path
  }
}

private struct CardPeelModifier: ViewModifier, Animatable {
  var progress: CGFloat
  var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func body(content: Content) -> some View {
    content
      .mask(CardPeelMask(progress: progress))
      .offset(x: 14 * progress, y: -10 * progress)
      .opacity(1 - 0.6 * progress)
      .allowsHitTesting(progress == 0)
  }
}

extension View {
  func cardPeel(active: Bool) -> some View {
    modifier(CardPeelModifier(progress: active ? 1 : 0))
  }
}

// MARK: - Persistent Shared Background (Iron Law 01 & 08)

/// Decoupled persistent background layer covering the full viewport and safe areas.
/// Light mode renders subtle sky-blue atmosphere over `#ECEEF2`; Dark mode renders pure flat `#000000`.
struct PersistentAppBackground: View {
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appCanvasStyle) private var canvasStyle

  var body: some View {
    ZStack {
      AppDesign.canvas
      if colorScheme == .light && canvasStyle == .sky {
        RadialGradient(
          colors: [
            Color(rgb: 0x7AB8FF).opacity(0.30),
            Color(rgb: 0xB6DAFF).opacity(0.13),
            Color.clear,
          ],
          center: UnitPoint(x: 0.5, y: 0.0),
          startRadius: 0,
          endRadius: 370
        )
      }
    }
    .ignoresSafeArea()
  }
}

// MARK: - Flat 2D Card Surface Modifier

struct FlatCardModifier: ViewModifier {
  var cornerRadius: CGFloat = AppDesign.Radius.card
  var padding: CGFloat = AppDesign.Space.card
  @Environment(\.colorScheme) private var colorScheme

  func body(content: Content) -> some View {
    content
      .padding(padding)
      .background(
        RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
          .fill(AppDesign.surface)
      )
      .overlay(
        RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
          .strokeBorder(AppDesign.cardBorder, lineWidth: 0.5)
      )
      .shadow(
        color: colorScheme == .dark ? .clear : Color.black.opacity(0.04),
        radius: colorScheme == .dark ? 0 : 10,
        x: 0,
        y: colorScheme == .dark ? 0 : 2
      )
  }
}

extension View {
  @ViewBuilder
  func appTopBar<Bar: View>(@ViewBuilder _ bar: () -> Bar) -> some View {
    if #available(iOS 26.0, *) {
      safeAreaBar(edge: .top, spacing: 0, content: bar)
    } else {
      safeAreaInset(edge: .top, spacing: 0, content: bar)
    }
  }

  @ViewBuilder
  func appBottomBar<Bar: View>(@ViewBuilder _ bar: () -> Bar) -> some View {
    if #available(iOS 26.0, *) {
      safeAreaBar(edge: .bottom, spacing: 0, content: bar)
    } else {
      safeAreaInset(edge: .bottom, spacing: 0, content: bar)
    }
  }

  func flatCard(cornerRadius: CGFloat = AppDesign.Radius.card, padding: CGFloat = AppDesign.Space.card) -> some View {
    modifier(FlatCardModifier(cornerRadius: cornerRadius, padding: padding))
  }

  /// Applies SwiftUI's native soft scroll edge effect on iOS 26+ (zero hard divider lines).
  @ViewBuilder
  func softScrollEdges(_ edges: Edge.Set = [.top, .bottom]) -> some View {
    if #available(iOS 26.0, *) {
      self.scrollEdgeEffectStyle(.soft, for: edges)
    } else {
      self
    }
  }

  /// Hides the default NavigationStack background so the persistent shared background shines through.
  @ViewBuilder
  func transparentNavigationCanvas() -> some View {
    if #available(iOS 18.0, *) {
      self.containerBackground(.clear, for: .navigation)
    } else {
      self.scrollContentBackground(.hidden)
    }
  }

  @ViewBuilder
  func sheetCornerRadius(_ radius: CGFloat) -> some View {
    if #available(iOS 16.4, *) {
      self.presentationCornerRadius(radius)
    } else {
      self
    }
  }

  @ViewBuilder
  func cardTransitionSource(_ id: String, in namespace: Namespace.ID) -> some View {
    if #available(iOS 18.0, *) {
      matchedTransitionSource(id: id, in: namespace) { source in
        source.clipShape(RoundedRectangle(cornerRadius: AppDesign.Radius.card))
      }
    } else {
      self
    }
  }

  @ViewBuilder
  func cardTransition(_ id: String, in namespace: Namespace.ID, reduceMotion: Bool) -> some View {
    if #available(iOS 18.0, *), !reduceMotion {
      navigationTransition(.zoom(sourceID: id, in: namespace))
    } else {
      self
    }
  }
}

// MARK: - Interface Preferences Modifier

struct InterfacePreferenceModifier: ViewModifier {
  @ObservedObject var preferences: InterfacePreferences

  func body(content: Content) -> some View {
    content
      .environment(\.locale, preferences.locale)
      .environment(\.appAccent, preferences.accent)
      .environment(\.appCanvasStyle, preferences.canvasStyle)
      .tint(preferences.accent.foreground)
      .preferredColorScheme(preferences.colorScheme)
  }
}

// MARK: - Brand Logo & Haptics

struct OpenLessBrandMark: View {
  var size: CGFloat = 34

  var body: some View {
    Group {
      if let uiImage = UIImage(named: "OpenLessBrand") {
        Image(uiImage: uiImage)
          .resizable()
          .scaledToFit()
      } else {
        Image(systemName: "waveform.circle.fill")
          .resizable()
          .scaledToFit()
          .foregroundStyle(AppDesign.accent)
      }
    }
    .frame(width: size, height: size)
    .clipShape(RoundedRectangle(cornerRadius: size >= 40 ? AppDesign.Radius.tile : AppDesign.Radius.inner, style: .continuous))
  }
}

enum AppHaptics {
  static func selection() {
    let gen = UISelectionFeedbackGenerator()
    gen.selectionChanged()
  }

  static func impact(_ style: UIImpactFeedbackGenerator.FeedbackStyle = .light) {
    let gen = UIImpactFeedbackGenerator(style: style)
    gen.impactOccurred()
  }

  static func notify(_ type: UINotificationFeedbackGenerator.FeedbackType) {
    let gen = UINotificationFeedbackGenerator()
    gen.notificationOccurred(type)
  }
}

// MARK: - Reusable Flat 2D Section & Row Components

struct FlatSectionHeader: View {
  let title: String
  var trailing: String? = nil

  var body: some View {
    HStack(alignment: .firstTextBaseline) {
      Text(LocalizedStringKey(title))
        .font(.footnote.weight(.semibold))
        .foregroundStyle(AppDesign.inkSecondary)
      Spacer()
      if let trailing {
        Text(trailing)
          .font(.footnote)
          .foregroundStyle(AppDesign.inkTertiary)
      }
    }
    .padding(.horizontal, 6)
    .padding(.bottom, 6)
  }
}

struct FlatGroupContainer<Content: View>: View {
  @ViewBuilder let content: Content
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(spacing: 0) {
      content
    }
    .background(
      RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
        .fill(AppDesign.surface)
    )
    .overlay(
      RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
        .strokeBorder(AppDesign.cardBorder, lineWidth: 0.5)
    )
    .clipShape(RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
    .shadow(
      color: colorScheme == .dark ? .clear : Color.black.opacity(0.035),
      radius: colorScheme == .dark ? 0 : 8,
      x: 0,
      y: colorScheme == .dark ? 0 : 2
    )
  }
}

struct FlatRowDivider: View {
  var leadingInset: CGFloat = 16
  var body: some View {
    Rectangle()
      .fill(AppDesign.separator.opacity(0.45))
      .frame(height: 0.5)
      .padding(.leading, leadingInset)
  }
}

struct FlatEmptyStateView: View {
  let icon: String
  let title: String
  var subtitle: String? = nil
  var actionTitle: String? = nil
  var action: (() -> Void)? = nil
  var compact = false

  var body: some View {
    VStack(spacing: 12) {
      Image(systemName: icon)
        .font(.system(size: compact ? 22 : 34, weight: .light))
        .foregroundStyle(AppDesign.inkTertiary)
        .padding(.bottom, 2)
        .accessibilityHidden(true)
      Text(LocalizedStringKey(title))
        .font(compact ? .subheadline.weight(.semibold) : .headline)
        .foregroundStyle(AppDesign.ink)
        .multilineTextAlignment(.center)
      if let subtitle {
        Text(LocalizedStringKey(subtitle))
          .font(.subheadline)
          .foregroundStyle(AppDesign.inkSecondary)
          .multilineTextAlignment(.center)
          .fixedSize(horizontal: false, vertical: true)
      }
      if let actionTitle, let action {
        Button(action: action) {
          Text(LocalizedStringKey(actionTitle))
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(compact ? AppDesign.accent : .white)
            .padding(.horizontal, 18)
            .padding(.vertical, 10)
            .background(compact ? AppDesign.accentSoft : AppDesign.accent, in: Capsule())
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.top, 4)
      }
    }
    .frame(maxWidth: .infinity)
    .padding(.vertical, compact ? 14 : 44)
    .padding(.horizontal, 24)
  }
}
