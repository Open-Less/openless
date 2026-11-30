import SwiftUI
import UIKit

enum AppTheme: String, CaseIterable {
  case system, light, dark
  var title: String {
    switch self {
    case .system: "跟随系统"
    case .light: "浅色"
    case .dark: "深色"
    }
  }
  var scheme: ColorScheme? {
    switch self {
    case .system: nil
    case .light: .light
    case .dark: .dark
    }
  }
}

/// Shared v14 design tokens for iOS screens, cards, typography and motion.
enum AppDesign {
  static let canvas = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 19.0 / 255.0, green: 20.0 / 255.0, blue: 23.0 / 255.0, alpha: 1)
      : UIColor(red: 249.0 / 255.0, green: 249.0 / 255.0, blue: 252.0 / 255.0, alpha: 1)
  })
  static let surface = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 28.0 / 255.0, green: 28.0 / 255.0, blue: 30.0 / 255.0, alpha: 1)
      : UIColor.white
  })
  static let surface2 = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 44.0 / 255.0, green: 44.0 / 255.0, blue: 46.0 / 255.0, alpha: 1)
      : UIColor(red: 242.0 / 255.0, green: 242.0 / 255.0, blue: 247.0 / 255.0, alpha: 1)
  })
  static let surface3 = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 58.0 / 255.0, green: 58.0 / 255.0, blue: 60.0 / 255.0, alpha: 1)
      : UIColor(red: 229.0 / 255.0, green: 229.0 / 255.0, blue: 234.0 / 255.0, alpha: 1)
  })
  static let accent = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 112.0 / 255.0, green: 158.0 / 255.0, blue: 1.0, alpha: 1)
      : UIColor(red: 43.0 / 255.0, green: 94.0 / 255.0, blue: 237.0 / 255.0, alpha: 1)
  })
  static let accentSoft = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 112.0 / 255.0, green: 158.0 / 255.0, blue: 1.0, alpha: 0.14)
      : UIColor(red: 43.0 / 255.0, green: 94.0 / 255.0, blue: 237.0 / 255.0, alpha: 0.10)
  })
  static let accentBorder = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 112.0 / 255.0, green: 158.0 / 255.0, blue: 1.0, alpha: 0.45)
      : UIColor(red: 43.0 / 255.0, green: 94.0 / 255.0, blue: 237.0 / 255.0, alpha: 0.40)
  })
  static let teal = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 64.0 / 255.0, green: 203.0 / 255.0, blue: 224.0 / 255.0, alpha: 1)
      : UIColor(red: 48.0 / 255.0, green: 176.0 / 255.0, blue: 199.0 / 255.0, alpha: 1)
  })
  static let ink2 = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 235.0 / 255.0, green: 235.0 / 255.0, blue: 245.0 / 255.0, alpha: 0.64)
      : UIColor(red: 60.0 / 255.0, green: 60.0 / 255.0, blue: 67.0 / 255.0, alpha: 0.68)
  })
  static let ink3 = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 235.0 / 255.0, green: 235.0 / 255.0, blue: 245.0 / 255.0, alpha: 0.34)
      : UIColor(red: 60.0 / 255.0, green: 60.0 / 255.0, blue: 67.0 / 255.0, alpha: 0.34)
  })
  static let outline = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(white: 1, alpha: 0.08)
      : UIColor(white: 0, alpha: 0.06)
  })
  static let separator = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 84.0 / 255.0, green: 84.0 / 255.0, blue: 88.0 / 255.0, alpha: 0.65)
      : UIColor(red: 60.0 / 255.0, green: 60.0 / 255.0, blue: 67.0 / 255.0, alpha: 0.18)
  })
  static let emptySlate = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 154.0 / 255.0, green: 164.0 / 255.0, blue: 184.0 / 255.0, alpha: 1)
      : UIColor(red: 122.0 / 255.0, green: 134.0 / 255.0, blue: 157.0 / 255.0, alpha: 1)
  })
  static let success = Color(uiColor: .systemGreen)
  static let danger = Color(uiColor: .systemRed)

  /// 62pt dock + 8pt above + 10pt below.
  static let dockClearance: CGFloat = 80

  enum Space {
    static let page: CGFloat = 20
    static let section: CGFloat = 24
    static let card: CGFloat = 16
    static let tight: CGFloat = 12
  }

  /// Concentric 4pt-grid continuous radii (inner r = outer R - p, min 4pt).
  enum Radius {
    static let sheet: CGFloat = 24
    static let card: CGFloat = 24
    static let panel: CGFloat = 16
    static let control: CGFloat = 12
    static let tile: CGFloat = 12
    static let inner: CGFloat = 8
    static let icon: CGFloat = 8
    static let chip: CGFloat = 4
  }
}

/// Six role-based motion curves aligned with DESIGN_SPEC v14.
/// Reduce Motion always collapses to a short opacity-safe easeOut.
enum ProductMotion {
  /// Elements entering the screen (`--ease-out`).
  static let enter = Animation.timingCurve(0.0, 0.0, 0.58, 1.0, duration: 0.28)
  /// Elements leaving the screen (`--ease-in`, shorter than enter).
  static let exit = Animation.timingCurve(0.42, 0.0, 1.0, 1.0, duration: 0.20)
  /// Cards/overlays settling into final position (`--ease-out-strong`).
  static let settle = Animation.timingCurve(0.22, 1.0, 0.36, 1.0, duration: 0.34)
  /// In-screen layout/element repositioning (`--ease-in-out`).
  static let move = Animation.timingCurve(0.42, 0.0, 0.58, 1.0, duration: 0.30)
  /// Small confirmation feedback (`--ease-overshoot`).
  static let confirm = Animation.timingCurve(0.34, 1.56, 0.64, 1.0, duration: 0.28)
  /// Gesture rebound (`--ease-spring`).
  static let spring = Animation.spring(response: 0.36, dampingFraction: 0.80)
  /// Corner-Origin Morph menu curve (cubic-bezier(.32, .72, 0, 1)).
  static let cornerMorph = Animation.timingCurve(0.32, 0.72, 0.0, 1.0, duration: 0.42)
  static let quick = Animation.timingCurve(0.0, 0.0, 0.58, 1.0, duration: 0.18)
  static let standard = settle
  static let reduced = Animation.easeOut(duration: 0.15)

  static func resolve(_ animation: Animation, reduce: Bool) -> Animation {
    reduce ? reduced : animation
  }
}

/// Fades scrolled content softly behind the floating Liquid Glass dock.
struct DockScrim: View {
  var body: some View {
    LinearGradient(
      colors: [AppDesign.canvas.opacity(0), AppDesign.canvas.opacity(0.88), AppDesign.canvas],
      startPoint: .top,
      endPoint: .bottom
    )
    .frame(height: AppDesign.dockClearance + 28)
    .allowsHitTesting(false)
    .accessibilityHidden(true)
    .ignoresSafeArea(edges: .bottom)
  }
}

struct IconTile: View {
  let icon: KubaiIconName?
  let symbol: String
  var size: CGFloat = 28
  var tint: Color = AppDesign.accent
  var duo: Bool = false

  init(symbol: String, size: CGFloat = 28, tint: Color = AppDesign.accent) {
    self.icon = KubaiIconName.fromSymbol(symbol)
    self.symbol = symbol
    self.size = size
    self.tint = tint
    self.duo = false
  }

  init(icon: KubaiIconName, size: CGFloat = 28, tint: Color = AppDesign.accent, duo: Bool = false) {
    self.icon = icon
    self.symbol = icon.fallbackSymbol
    self.size = size
    self.tint = tint
    self.duo = duo
  }

  var body: some View {
    Group {
      if let icon {
        KubaiIconView(icon, size: size * 0.54, strokeWidth: 1.85, color: tint, secondaryColor: duo ? AppDesign.teal : nil)
      } else {
        Image(systemName: symbol)
          .font(.system(size: size * 0.5, weight: .medium))
          .foregroundStyle(tint)
      }
    }
    .frame(width: size, height: size)
    .background(
      tint.opacity(0.10),
      in: RoundedRectangle(cornerRadius: size > 32 ? AppDesign.Radius.tile : AppDesign.Radius.icon, style: .continuous)
    )
    .accessibilityHidden(true)
  }
}

enum EmptyIllustrationKind {
  case chart
  case history
  case vocabulary
  case search
  case alert
}

struct EmptyState: View {
  let symbol: String
  let illustration: EmptyIllustrationKind?
  let title: String
  let message: String
  var actionTitle: String? = nil
  var actionSecondary: Bool = false
  var retrying: Bool = false
  var action: (() -> Void)? = nil

  init(
    symbol: String = "tray",
    illustration: EmptyIllustrationKind? = nil,
    title: String,
    message: String = "",
    actionTitle: String? = nil,
    actionSecondary: Bool = false,
    retrying: Bool = false,
    action: (() -> Void)? = nil
  ) {
    self.symbol = symbol
    self.illustration = illustration
    self.title = title
    self.message = message
    self.actionTitle = actionTitle
    self.actionSecondary = actionSecondary
    self.retrying = retrying
    self.action = action
  }

  var body: some View {
    VStack(spacing: 12) {
      if let illustration {
        EmptySlateIllustration(kind: illustration)
          .accessibilityHidden(true)
      } else {
        Image(systemName: symbol)
          .font(.system(size: 24, weight: .regular))
          .foregroundStyle(AppDesign.emptySlate)
          .frame(width: 56, height: 56)
          .background(AppDesign.emptySlate.opacity(0.12), in: Circle())
          .accessibilityHidden(true)
      }
      Text(LocalizedStringKey(title))
        .font(.headline)
        .foregroundStyle(.primary)
        .multilineTextAlignment(.center)
      if !message.isEmpty {
        Text(LocalizedStringKey(message))
          .font(.footnote)
          .foregroundStyle(AppDesign.ink2)
          .multilineTextAlignment(.center)
          .lineSpacing(3)
          .frame(maxWidth: 260)
      }
      if let actionTitle, let action {
        Button(action: action) {
          HStack(spacing: 6) {
            if retrying {
              ProgressView()
                .controlSize(.small)
                .tint(actionSecondary ? AppDesign.accent : .white)
            }
            Text(LocalizedStringKey(actionTitle))
              .font(.subheadline.weight(.semibold))
              .lineLimit(1)
          }
          .padding(.horizontal, 18)
          .frame(minHeight: 38)
          .foregroundStyle(actionSecondary ? AppDesign.accent : Color.white)
          .background(
            actionSecondary ? AppDesign.accentSoft : AppDesign.accent,
            in: Capsule()
          )
        }
        .buttonStyle(PressFeedbackStyle())
        .disabled(retrying)
        .padding(.top, 4)
      }
    }
    .frame(maxWidth: .infinity)
    .padding(.vertical, 36)
    .padding(.horizontal, 16)
  }
}

private struct EmptySlateIllustration: View {
  let kind: EmptyIllustrationKind
  var body: some View {
    let slate = AppDesign.emptySlate
    ZStack {
      switch kind {
      case .chart:
        RoundedRectangle(cornerRadius: 16, style: .continuous)
          .fill(slate.opacity(0.10))
          .frame(width: 64, height: 56)
          .overlay {
            HStack(alignment: .bottom, spacing: 6) {
              RoundedRectangle(cornerRadius: 3).fill(slate.opacity(0.32)).frame(width: 8, height: 14)
              RoundedRectangle(cornerRadius: 3).fill(slate.opacity(0.45)).frame(width: 8, height: 24)
              RoundedRectangle(cornerRadius: 3).fill(slate.opacity(0.28)).frame(width: 8, height: 18)
              RoundedRectangle(cornerRadius: 3).fill(slate.opacity(0.55)).frame(width: 8, height: 30)
            }
            .padding(.bottom, 10)
          }
      case .history:
        VStack(spacing: 6) {
          ForEach(0..<2, id: \.self) { index in
            HStack(spacing: 8) {
              Circle().fill(slate.opacity(index == 0 ? 0.35 : 0.22)).frame(width: 10, height: 10)
              VStack(alignment: .leading, spacing: 4) {
                RoundedRectangle(cornerRadius: 2).fill(slate.opacity(0.45)).frame(width: index == 0 ? 52 : 38, height: 5)
                RoundedRectangle(cornerRadius: 2).fill(slate.opacity(0.22)).frame(width: index == 0 ? 74 : 58, height: 4)
              }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .background(slate.opacity(0.09), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
          }
        }
      case .vocabulary:
        ZStack {
          RoundedRectangle(cornerRadius: 16, style: .continuous)
            .fill(slate.opacity(0.10))
            .frame(width: 72, height: 64)
          KubaiIconView(.book, size: 28, strokeWidth: 1.85, color: slate)
        }
      case .search:
        ZStack {
          Circle().fill(slate.opacity(0.10)).frame(width: 60, height: 60)
          KubaiIconView(.search, size: 26, strokeWidth: 1.85, color: slate)
        }
      case .alert:
        ZStack {
          Circle().fill(AppDesign.danger.opacity(0.10)).frame(width: 60, height: 60)
          KubaiIconView(.alert, size: 28, strokeWidth: 1.9, color: AppDesign.danger)
        }
      }
    }
  }
}

extension View {
  func productCard(padding: CGFloat = AppDesign.Space.card, cornerRadius: CGFloat = AppDesign.Radius.card) -> some View {
    self.padding(padding)
      .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
      .overlay(
        RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
          .strokeBorder(AppDesign.outline, lineWidth: 0.5)
      )
  }

  /// Grouped inset card matching iOS Inset Grouped rows without List's gesture conflicts.
  func groupedInsetCard(cornerRadius: CGFloat = AppDesign.Radius.card) -> some View {
    self
      .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
      .overlay(
        RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
          .strokeBorder(AppDesign.outline, lineWidth: 0.5)
      )
  }
}

/// Consistent tactile press response for buttons and interactive cards.
struct PressFeedbackStyle: ButtonStyle {
  var scale: CGFloat = 0.975
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .scaleEffect(configuration.isPressed && !reduceMotion ? scale : 1)
      .opacity(configuration.isPressed ? 0.84 : 1)
      .animation(ProductMotion.resolve(ProductMotion.quick, reduce: reduceMotion), value: configuration.isPressed)
  }
}

/// Fixed-width action pill (`80pt`) that locks card dimensions across all states.
struct FixedActionPill: View {
  let title: String
  let active: Bool
  var busy: Bool = false
  var disabled: Bool = false
  var width: CGFloat = 80
  let action: () -> Void

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    Button(action: action) {
      HStack(spacing: 4) {
        if active {
          KubaiIconView(.check, size: 12, strokeWidth: 2.5, color: .white)
        }
        Text(LocalizedStringKey(title))
          .font(.footnote.weight(.semibold))
          .lineLimit(1)
          .minimumScaleFactor(0.85)
      }
      .opacity(busy ? 0 : 1)
      .overlay {
        if busy {
          ProgressView()
            .controlSize(.small)
            .tint(active ? .white : AppDesign.accent)
        }
      }
      .frame(width: width, height: 32)
      .foregroundStyle(active ? Color.white : AppDesign.accent)
      .background(active ? AppDesign.accent : Color.clear, in: Capsule())
      .overlay(Capsule().strokeBorder(active ? Color.clear : AppDesign.accentBorder, lineWidth: 1))
      .frame(minHeight: 44)
      .contentShape(Rectangle())
    }
    .buttonStyle(PressFeedbackStyle())
    .opacity(!active && disabled ? 0.45 : 1)
    .disabled(disabled || busy)
    .animation(ProductMotion.resolve(ProductMotion.quick, reduce: reduceMotion), value: active)
  }
}

struct OpenLessMark: View {
  var size: CGFloat = 34
  var body: some View {
    Image("OpenLessBrand")
      .renderingMode(.original)
      .resizable()
      .scaledToFit()
      .frame(width: size, height: size)
      .background(Color.white, in: RoundedRectangle(cornerRadius: size >= 40 ? AppDesign.Radius.tile : AppDesign.Radius.icon, style: .continuous))
      .clipShape(RoundedRectangle(cornerRadius: size >= 40 ? AppDesign.Radius.tile : AppDesign.Radius.icon, style: .continuous))
      .overlay(
        RoundedRectangle(cornerRadius: size >= 40 ? AppDesign.Radius.tile : AppDesign.Radius.icon, style: .continuous)
          .strokeBorder(AppDesign.outline, lineWidth: 0.5)
      )
      .accessibilityHidden(true)
  }
}

struct ProductRow: View {
  let title: String
  let subtitle: String
  let symbol: String
  @Environment(\.dynamicTypeSize) private var typeSize

  private var icon: some View {
    IconTile(symbol: symbol, size: 44)
  }
  private var chevron: some View {
    KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
      .accessibilityHidden(true)
  }
  private var details: some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(LocalizedStringKey(title)).font(.body.weight(.semibold)).foregroundStyle(.primary)
        .fixedSize(horizontal: false, vertical: true)
      Text(LocalizedStringKey(subtitle)).font(.footnote).foregroundStyle(.secondary)
        .fixedSize(horizontal: false, vertical: true)
    }
  }
  var body: some View {
    Group {
      if typeSize.isAccessibilitySize {
        VStack(alignment: .leading, spacing: 14) {
          HStack { icon; Spacer(); chevron }
          details
        }
      } else {
        HStack(spacing: 14) { icon; details; Spacer(minLength: 4); chevron }
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .contentShape(Rectangle())
  }
}

struct AdaptiveRow<Content: View>: View {
  let title: String
  var icon: String? = nil
  var font: Font = .body
  @ViewBuilder var content: Content
  @Environment(\.dynamicTypeSize) private var typeSize

  @ViewBuilder private var titleView: some View {
    if let icon { SettingsLabel(title, symbol: icon).font(font) }
    else { Text(LocalizedStringKey(title)).font(font) }
  }
  var body: some View {
    if typeSize.isAccessibilitySize {
      VStack(alignment: .leading, spacing: 10) {
        titleView
        content.frame(maxWidth: .infinity, alignment: .leading)
      }
    } else {
      HStack {
        titleView
        Spacer()
        content
      }
    }
  }
}

struct SettingsCard<Content: View>: View {
  let title: String
  @ViewBuilder var content: Content
  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text(LocalizedStringKey(title))
        .font(.footnote.weight(.medium))
        .foregroundStyle(AppDesign.ink2)
        .padding(.leading, 8)
        .accessibilityAddTraits(.isHeader)
      VStack(alignment: .leading, spacing: 0) { content }
        .groupedInsetCard()
    }
  }
}

/// Preserves iOS native interactive edge-swipe back gesture when subpages hide
/// the default back button to render a Liquid Glass circular back control.
struct InteractivePopEnabler: UIViewControllerRepresentable {
  func makeUIViewController(context: Context) -> PopGestureController { PopGestureController() }
  func updateUIViewController(_ uiViewController: PopGestureController, context: Context) {
    uiViewController.enableInteractivePop()
  }

  final class PopGestureController: UIViewController, UIGestureRecognizerDelegate {
    override func viewDidAppear(_ animated: Bool) {
      super.viewDidAppear(animated)
      enableInteractivePop()
    }

    func enableInteractivePop() {
      guard let nav = navigationController, let gesture = nav.interactivePopGestureRecognizer else { return }
      gesture.isEnabled = true
      gesture.delegate = self
    }

    func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
      (navigationController?.viewControllers.count ?? 0) > 1
    }
  }
}

/// Reusable iOS segmented control with smooth spring thumb indicator.
struct OpenLessSegmentedControl<Value: Hashable>: View {
  let items: [(value: Value, title: String)]
  @Binding var selection: Value
  var hapticsEnabled: Bool = true
  @Namespace private var namespace
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    HStack(spacing: 2) {
      ForEach(items, id: \.value) { item in
        let selected = selection == item.value
        Button {
          guard selection != item.value else { return }
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
            selection = item.value
          }
        } label: {
          Text(LocalizedStringKey(item.title))
            .font(.subheadline.weight(selected ? .semibold : .medium))
            .foregroundStyle(selected ? Color.primary : AppDesign.ink2)
            .lineLimit(1)
            .minimumScaleFactor(0.85)
            .frame(maxWidth: .infinity, minHeight: 32)
            .background {
              if selected {
                RoundedRectangle(cornerRadius: AppDesign.Radius.inner, style: .continuous)
                  .fill(AppDesign.surface)
                  .shadow(color: Color.black.opacity(0.08), radius: 3, x: 0, y: 1)
                  .matchedGeometryEffect(id: "segThumb", in: namespace)
              }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
    .padding(3)
    .background(AppDesign.surface2, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
  }
}
