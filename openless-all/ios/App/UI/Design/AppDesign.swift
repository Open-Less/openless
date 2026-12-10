import OpenLessShared
import SwiftUI
import UIKit
import os

private struct AppAccentColorKey: EnvironmentKey {
  static let defaultValue: AppAccentColor = .blue
}

private struct RootSafeAreaTopKey: EnvironmentKey {
  static let defaultValue: CGFloat = 54
}

extension EnvironmentValues {
  var appAccentColor: AppAccentColor {
    get { self[AppAccentColorKey.self] }
    set { self[AppAccentColorKey.self] = newValue }
  }

  var rootSafeAreaTop: CGFloat {
    get { self[RootSafeAreaTopKey.self] }
    set { self[RootSafeAreaTopKey.self] = newValue }
  }
}

extension Color {
  init(rgb: UInt32, alpha: Double = 1.0) {
    self.init(
      .sRGB,
      red: Double((rgb >> 16) & 0xFF) / 255.0,
      green: Double((rgb >> 8) & 0xFF) / 255.0,
      blue: Double(rgb & 0xFF) / 255.0,
      opacity: alpha
    )
  }
}

/// Unified L1–L7 design tokens aligned with `ios-ui-architecture-redesign.md`
/// and `mobile-ui-wireframe.html` (Apple Liquid Glass + Flat 2D Dark Mode).
/// Marked `nonisolated` so iOS 26/27 SwiftUI `renderAsync` background threads can safely
/// resolve dynamic `UIColor` providers without tripping `SWIFT_DEFAULT_ACTOR_ISOLATION = MainActor`.
nonisolated enum AppDesign {
  // MARK: - Brand & Semantic Colors

  private static func dynamicColor(
    light: @escaping @Sendable () -> UIColor,
    dark: @escaping @Sendable () -> UIColor
  ) -> Color {
    Color(UIColor { traits in
      traits.userInterfaceStyle == .dark ? dark() : light()
    })
  }

  private static let activeAccentLock = OSAllocatedUnfairLock<AppAccentColor>(initialState: .blue)

  static var currentAccent: AppAccentColor {
    activeAccentLock.withLock { $0 }
  }

  static func setAccentColor(_ accent: AppAccentColor) {
    activeAccentLock.withLock { $0 = accent }
    let uiColor = accentUIColor(for: accent)
    let applyTint: @MainActor () -> Void = {
      UIView.appearance().tintColor = uiColor
      for scene in UIApplication.shared.connectedScenes {
        guard let windowScene = scene as? UIWindowScene else { continue }
        for window in windowScene.windows {
          window.tintColor = uiColor
        }
      }
    }
    if Thread.isMainThread {
      MainActor.assumeIsolated(applyTint)
    } else {
      Task { @MainActor in applyTint() }
    }
  }

  private static func accentRGB(for accent: AppAccentColor) -> (light: UInt32, dark: UInt32) {
    switch accent {
    case .blue: return (0x2B5EED, 0x0A84FF)
    case .indigo: return (0x5856D6, 0x7D7AFF)
    case .teal: return (0x0D9488, 0x2DD4BF)
    case .green: return (0x16A34A, 0x34D399)
    case .orange: return (0xEA580C, 0xFB923C)
    case .pink: return (0xDB2777, 0xF472B6)
    case .graphite: return (0x475569, 0x94A3B8)
    }
  }

  private static func uiColor(rgb: UInt32, alpha: CGFloat = 1.0) -> UIColor {
    UIColor(
      red: CGFloat((rgb >> 16) & 0xFF) / 255.0,
      green: CGFloat((rgb >> 8) & 0xFF) / 255.0,
      blue: CGFloat(rgb & 0xFF) / 255.0,
      alpha: alpha
    )
  }

  static func accentUIColor(for accent: AppAccentColor) -> UIColor {
    let pair = accentRGB(for: accent)
    return UIColor { traits in
      traits.userInterfaceStyle == .dark ? uiColor(rgb: pair.dark) : uiColor(rgb: pair.light)
    }
  }

  static func accentColor(for accent: AppAccentColor) -> Color {
    Color(accentUIColor(for: accent))
  }

  static func accentSoftColor(for accent: AppAccentColor) -> Color {
    let pair = accentRGB(for: accent)
    return Color(UIColor { traits in
      traits.userInterfaceStyle == .dark
        ? uiColor(rgb: pair.dark, alpha: 0.16)
        : uiColor(rgb: pair.light, alpha: 0.10)
    })
  }

  static var accent: Color {
    accentColor(for: currentAccent)
  }

  static var accentSoft: Color {
    accentSoftColor(for: currentAccent)
  }

  static let canvas: Color = dynamicColor(
    light: { UIColor(red: 236 / 255, green: 238 / 255, blue: 242 / 255, alpha: 1) }, // #ECEEF2
    dark: { UIColor.black } // Pure flat 2D #000000
  )

  static let surface: Color = dynamicColor(
    light: { UIColor(red: 248 / 255, green: 249 / 255, blue: 251 / 255, alpha: 1) }, // #F8F9FB
    dark: { UIColor(red: 28 / 255, green: 28 / 255, blue: 30 / 255, alpha: 1) }     // #1C1C1E
  )

  static let surfaceSecondary: Color = dynamicColor(
    light: { UIColor(red: 227 / 255, green: 230 / 255, blue: 236 / 255, alpha: 1) }, // #E3E6EC
    dark: { UIColor(red: 44 / 255, green: 44 / 255, blue: 46 / 255, alpha: 1) }      // #2C2C2E
  )

  static let surfaceTertiary: Color = dynamicColor(
    light: { UIColor(red: 213 / 255, green: 217 / 255, blue: 226 / 255, alpha: 1) }, // #D5D9E2
    dark: { UIColor(red: 58 / 255, green: 58 / 255, blue: 60 / 255, alpha: 1) }      // #3A3A3C
  )

  static let ink: Color = dynamicColor(
    light: { UIColor(red: 17 / 255, green: 24 / 255, blue: 39 / 255, alpha: 1) }, // #111827
    dark: { UIColor.white }
  )

  static let inkSecondary: Color = dynamicColor(
    light: { UIColor(red: 31 / 255, green: 41 / 255, blue: 55 / 255, alpha: 0.62) },
    dark: { UIColor(red: 235 / 255, green: 235 / 255, blue: 245 / 255, alpha: 0.60) }
  )

  static let inkTertiary: Color = dynamicColor(
    light: { UIColor(red: 31 / 255, green: 41 / 255, blue: 55 / 255, alpha: 0.36) },
    dark: { UIColor(red: 235 / 255, green: 235 / 255, blue: 245 / 255, alpha: 0.30) }
  )

  static let cardBorder: Color = dynamicColor(
    light: { UIColor(red: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.08) },
    dark: { UIColor.white.withAlphaComponent(0.08) }
  )

  static let separator: Color = dynamicColor(
    light: { UIColor(red: 31 / 255, green: 41 / 255, blue: 55 / 255, alpha: 0.14) },
    dark: { UIColor(red: 84 / 255, green: 84 / 255, blue: 88 / 255, alpha: 0.65) }
  )

  static let success: Color = dynamicColor(
    light: { UIColor(red: 52 / 255, green: 199 / 255, blue: 89 / 255, alpha: 1) }, // #34C759
    dark: { UIColor(red: 48 / 255, green: 209 / 255, blue: 88 / 255, alpha: 1) }   // #30D158
  )

  static let danger: Color = dynamicColor(
    light: { UIColor(red: 255 / 255, green: 59 / 255, blue: 48 / 255, alpha: 1) }, // #FF3B30
    dark: { UIColor(red: 255 / 255, green: 69 / 255, blue: 58 / 255, alpha: 1) }   // #FF453A
  )

  static let teal: Color = dynamicColor(
    light: { UIColor(red: 48 / 255, green: 176 / 255, blue: 199 / 255, alpha: 1) }, // #30B0C7
    dark: { UIColor(red: 64 / 255, green: 203 / 255, blue: 224 / 255, alpha: 1) }   // #40CBE0
  )

  static let manualGreen = Color(red: 36 / 255, green: 168 / 255, blue: 92 / 255)
  static var dictusBlue: Color { accent }
  static var undoBlue: Color { accent }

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
    static let fabMetaballOpen = Animation.spring(response: 0.44, dampingFraction: 0.78)
    static let fabMetaballClose = Animation.easeInOut(duration: 0.26)
    static let fabGlyphRotate = Animation.spring(response: 0.34, dampingFraction: 0.72)
    static let peelDuration: TimeInterval = 0.36
    static let gentle = Animation.easeOut(duration: 0.22)

    static func resolve(_ animation: Animation, reduceMotion: Bool) -> Animation {
      reduceMotion ? .easeOut(duration: 0.14) : animation
    }
  }
}

// MARK: - L1 Persistent Shared Canvas & Opaque Secondary Route Surface

/// L1 root canvas covering the full viewport and safe areas (`54pt` top / `34pt` bottom).
/// Light mode renders `#ECEEF2` with subtle sky-blue atmosphere; Dark mode renders pure flat `#000000` (zero glow, zero 3D shadow).
struct PersistentAppBackground: View {
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor

  var body: some View {
    let accent = AppDesign.accentColor(for: appAccentColor)
    ZStack {
      AppDesign.canvas
      if colorScheme == .light {
        RadialGradient(
          colors: [
            accent.opacity(0.085),
            accent.opacity(0.035),
            Color.clear,
          ],
          center: UnitPoint(x: 0.5, y: 0.0),
          startRadius: 20,
          endRadius: 420
        )
      }
    }
    .ignoresSafeArea(.all)
  }
}

/// Ensures every pushed secondary page owns an opaque L1-matched background surface so
/// pushing never shows a black screen and interactive swipe-back never flickers or jumps brightness.
struct OpaqueRouteSurfaceModifier: ViewModifier {
  func body(content: Content) -> some View {
    ZStack {
      PersistentAppBackground()
      content
        .scrollContentBackground(.hidden)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    .toolbarBackground(.automatic, for: .navigationBar)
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

  /// Gives every secondary / detail view an opaque L1 surface.
  func opaqueRouteSurface() -> some View {
    modifier(OpaqueRouteSurfaceModifier())
  }

  @ViewBuilder
  func sheetCornerRadius(_ radius: CGFloat) -> some View {
    if #available(iOS 16.4, *) {
      self.presentationCornerRadius(radius)
    } else {
      self
    }
  }
}

// MARK: - Interface Preferences Modifier

struct InterfacePreferenceModifier: ViewModifier {
  @ObservedObject var preferences: AppInterfacePreferences

  func body(content: Content) -> some View {
    content
      .environment(\.locale, preferences.locale)
      .environment(\.appAccentColor, preferences.accentColor)
      .preferredColorScheme(preferences.colorScheme)
      .tint(preferences.accentSwiftUIColor)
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
        OpenLessVectorLogo(size: size)
      }
    }
    .frame(width: size, height: size)
    .clipShape(RoundedRectangle(cornerRadius: size >= 40 ? AppDesign.Radius.tile : AppDesign.Radius.inner, style: .continuous))
  }
}

/// Crisp vector fallback matching the official OpenLess brand mark.
struct OpenLessVectorLogo: View {
  let size: CGFloat

  var body: some View {
    ZStack {
      Color.white
      Canvas { context, canvasSize in
        let scale = min(canvasSize.width, canvasSize.height) / 100.0
        var arc = Path()
        arc.addArc(
          center: CGPoint(x: 50 * scale, y: 50 * scale),
          radius: 32 * scale,
          startAngle: .degrees(-20),
          endAngle: .degrees(20),
          clockwise: true
        )
        context.stroke(
          arc,
          with: .color(Color(red: 30 / 255, green: 35 / 255, blue: 48 / 255)),
          style: StrokeStyle(lineWidth: 11.5 * scale, lineCap: .butt)
        )
        let barRect = CGRect(x: 65 * scale, y: 45.5 * scale, width: 23 * scale, height: 9 * scale)
        let barPath = Path(roundedRect: barRect, cornerRadius: 4.5 * scale)
        context.fill(
          barPath,
          with: .linearGradient(
            Gradient(colors: [
              Color(red: 11 / 255, green: 60 / 255, blue: 232 / 255),
              Color(red: 53 / 255, green: 123 / 255, blue: 1.0),
            ]),
            startPoint: CGPoint(x: barRect.minX, y: barRect.midY),
            endPoint: CGPoint(x: barRect.maxX, y: barRect.midY)
          )
        )
      }
    }
    .overlay(
      RoundedRectangle(cornerRadius: size >= 40 ? AppDesign.Radius.tile : AppDesign.Radius.inner, style: .continuous)
        .strokeBorder(Color.black.opacity(0.08), lineWidth: 0.5)
    )
  }
}

@MainActor
enum AppHaptics {
  private static let selectionGenerator: UISelectionFeedbackGenerator = {
    let gen = UISelectionFeedbackGenerator()
    gen.prepare()
    return gen
  }()

  private static let lightImpact: UIImpactFeedbackGenerator = {
    let gen = UIImpactFeedbackGenerator(style: .light)
    gen.prepare()
    return gen
  }()

  private static let mediumImpact: UIImpactFeedbackGenerator = {
    let gen = UIImpactFeedbackGenerator(style: .medium)
    gen.prepare()
    return gen
  }()

  private static let heavyImpact: UIImpactFeedbackGenerator = {
    let gen = UIImpactFeedbackGenerator(style: .heavy)
    gen.prepare()
    return gen
  }()

  private static let softImpact: UIImpactFeedbackGenerator = {
    let gen = UIImpactFeedbackGenerator(style: .soft)
    gen.prepare()
    return gen
  }()

  private static let rigidImpact: UIImpactFeedbackGenerator = {
    let gen = UIImpactFeedbackGenerator(style: .rigid)
    gen.prepare()
    return gen
  }()

  private static let notificationGenerator: UINotificationFeedbackGenerator = {
    let gen = UINotificationFeedbackGenerator()
    gen.prepare()
    return gen
  }()

  static func selection() {
    selectionGenerator.selectionChanged()
    selectionGenerator.prepare()
  }

  static func impact(_ style: UIImpactFeedbackGenerator.FeedbackStyle = .light) {
    let gen: UIImpactFeedbackGenerator
    switch style {
    case .light: gen = lightImpact
    case .medium: gen = mediumImpact
    case .heavy: gen = heavyImpact
    case .soft: gen = softImpact
    case .rigid: gen = rigidImpact
    @unknown default: gen = lightImpact
    }
    gen.impactOccurred()
    gen.prepare()
  }

  static func notify(_ type: UINotificationFeedbackGenerator.FeedbackType) {
    notificationGenerator.notificationOccurred(type)
    notificationGenerator.prepare()
  }
}

// MARK: - Reusable Flat 2D Section & Row Components

struct FlatSectionHeader: View {
  let title: String
  var trailing: String? = nil

  var body: some View {
    HStack(alignment: .firstTextBaseline) {
      Text(title)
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
  let icon: KubaiLineName
  let title: String
  var subtitle: String? = nil
  var actionTitle: String? = nil
  var action: (() -> Void)? = nil

  init(
    icon: KubaiLineName,
    title: String,
    subtitle: String? = nil,
    actionTitle: String? = nil,
    action: (() -> Void)? = nil
  ) {
    self.icon = icon
    self.title = title
    self.subtitle = subtitle
    self.actionTitle = actionTitle
    self.action = action
  }

  init(
    icon systemName: String,
    title: String,
    subtitle: String? = nil,
    actionTitle: String? = nil,
    action: (() -> Void)? = nil
  ) {
    self.icon = KubaiLineName.fromLegacySymbol(systemName)
    self.title = title
    self.subtitle = subtitle
    self.actionTitle = actionTitle
    self.action = action
  }

  var body: some View {
    VStack(spacing: 12) {
      KubaiLineIcon(icon, size: 34, strokeWidth: 1.7)
        .foregroundStyle(AppDesign.inkTertiary)
        .padding(.bottom, 2)
      Text(title)
        .font(.headline)
        .foregroundStyle(AppDesign.ink)
      if let subtitle {
        Text(subtitle)
          .font(.subheadline)
          .foregroundStyle(AppDesign.inkSecondary)
          .multilineTextAlignment(.center)
          .fixedSize(horizontal: false, vertical: true)
      }
      if let actionTitle, let action {
        Button {
          AppHaptics.selection()
          action()
        } label: {
          Text(actionTitle)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 18)
            .padding(.vertical, 10)
            .contentShape(Capsule())
            .liquidGlassProminent(tint: AppDesign.accent)
        }
        .buttonStyle(LiquidGlassPressButtonStyle())
        .padding(.top, 4)
      }
    }
    .frame(maxWidth: .infinity)
    .padding(.vertical, 44)
    .padding(.horizontal, 24)
  }
}
