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

/// Shared v15 design tokens aligned with iOS 26 official Settings/Photos measurements.
enum AppDesign {
  /// Matches iOS 26 official `.systemGroupedBackground` (`rgb(237, 236, 244)` in light mode).
  static let canvas = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 19.0 / 255.0, green: 20.0 / 255.0, blue: 23.0 / 255.0, alpha: 1)
      : UIColor(red: 237.0 / 255.0, green: 236.0 / 255.0, blue: 244.0 / 255.0, alpha: 1)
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
  /// Second tone for two-tone line icons: a softer shade of the accent instead of a
  /// different hue, so blue + cyan icons no longer look loud.
  static let iconSecondary = Color(uiColor: UIColor { traits in
    traits.userInterfaceStyle == .dark
      ? UIColor(red: 122.0 / 255.0, green: 170.0 / 255.0, blue: 1.0, alpha: 1)
      : UIColor(red: 112.0 / 255.0, green: 160.0 / 255.0, blue: 245.0 / 255.0, alpha: 1)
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

  /// 62pt official UITabBar dock + 6pt bottom + 12pt clearance above.
  static let dockClearance: CGFloat = 80
  static let navButtonSize: CGFloat = 44
  static let rowMinHeight: CGFloat = 52

  enum Space {
    static let page: CGFloat = 16
    static let section: CGFloat = 24
    static let card: CGFloat = 16
    static let tight: CGFloat = 12
  }

  /// Concentric 4pt-grid continuous radii (`r = R - p` across sheets, cards, panels, controls & chips).
  enum Radius {
    static let sheet: CGFloat = 28
    static let card: CGFloat = 24
    static let panel: CGFloat = 20
    static let control: CGFloat = 12
    static let tile: CGFloat = 12
    static let inner: CGFloat = 8
    static let icon: CGFloat = 8
    static let chip: CGFloat = 4
  }
}

/// Canonical motion duration & easing curve tokens aligned with iOS HIG spring timings.
/// Reduce Motion collapses movement/springs/overshoots to a plain 140ms fade.
enum ProductMotion {
  // MARK: Duration tokens (snappy iOS HIG cadence)
  static let durationPress: Double = 0.09
  static let durationSmIn: Double = 0.18
  static let durationSmOut: Double = 0.13
  static let durationMd: Double = 0.23
  static let durationMdOut: Double = 0.17
  static let durationLg: Double = 0.28
  static let durationReduced: Double = 0.14

  // MARK: Canonical curves
  /// `--ease-out`: cubic-bezier(0, 0, .58, 1) — entrances.
  static func easeOut(_ duration: Double) -> Animation {
    .timingCurve(0.0, 0.0, 0.58, 1.0, duration: duration)
  }
  /// `--ease-out-strong`: cubic-bezier(.22, 1, .36, 1) — responsive small parts settling after tap.
  static func easeOutStrong(_ duration: Double) -> Animation {
    .timingCurve(0.22, 1.0, 0.36, 1.0, duration: duration)
  }
  /// `--ease-in`: cubic-bezier(.42, 0, 1, 1) — exits only.
  static func easeIn(_ duration: Double) -> Animation {
    .timingCurve(0.42, 0.0, 1.0, 1.0, duration: duration)
  }
  /// `--ease-in-out`: cubic-bezier(.42, 0, .58, 1) — on-screen moves & resizes.
  static func easeInOut(_ duration: Double) -> Animation {
    .timingCurve(0.42, 0.0, 0.58, 1.0, duration: duration)
  }
  /// `--ease-overshoot`: cubic-bezier(.34, 1.56, .64, 1) — small (<=64px) confirmations only.
  static func overshoot(_ duration: Double) -> Animation {
    .timingCurve(0.34, 1.56, 0.64, 1.0, duration: duration)
  }
  /// Snappy iOS spring for interactive controls, press rebounds & gesture settle.
  static let spring = Animation.spring(response: 0.25, dampingFraction: 0.86)
  /// `linear`: continuous running sweeps/spinners only.
  static func linear(_ duration: Double) -> Animation {
    .linear(duration: duration)
  }

  // MARK: Role presets
  static let press = easeOut(durationPress)
  static let enter = easeOut(durationSmIn)
  static let enterPanel = easeOut(durationMd)
  static let exit = easeIn(durationSmOut)
  static let exitPanel = easeIn(durationMdOut)
  static let settle = easeOutStrong(durationSmIn)
  static let move = Animation.spring(response: 0.24, dampingFraction: 0.90)
  static let confirm = overshoot(durationSmIn * 1.2)
  static let cornerMorph = Animation.spring(response: 0.24, dampingFraction: 0.88)
  static let quick = easeOutStrong(durationPress)
  static let standard = settle
  static let reduced = easeOut(durationReduced)

  static func resolve(_ animation: Animation, reduce: Bool) -> Animation {
    reduce ? reduced : animation
  }
}

private struct ProductDockClearanceKey: EnvironmentKey {
  static let defaultValue: CGFloat = 0
}

private struct PageEnterPulseKey: EnvironmentKey {
  static let defaultValue = 0
}

extension EnvironmentValues {
  /// Bottom clearance reserved for the floating official UITabBar dock on root tab screens only.
  var productDockClearance: CGFloat {
    get { self[ProductDockClearanceKey.self] }
    set { self[ProductDockClearanceKey.self] = newValue }
  }

  /// Bumped when a tab page is entered; Kubai icons on that page replay their motion once.
  var pageEnterPulse: Int {
    get { self[PageEnterPulseKey.self] }
    set { self[PageEnterPulseKey.self] = newValue }
  }
}

private struct DockScrollClearanceModifier: ViewModifier {
  @Environment(\.productDockClearance) private var dockClearance
  func body(content: Content) -> some View {
    content.safeAreaInset(edge: .bottom, spacing: 0) {
      Color.clear.frame(height: dockClearance)
    }
  }
}

extension View {
  /// Reserves bottom scroll clearance for screens where the floating official `UITabBar` dock stays visible.
  func dockScrollClearance() -> some View {
    modifier(DockScrollClearanceModifier())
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
        KubaiIconView(icon, size: size * 0.54, strokeWidth: 1.85, color: tint, secondaryColor: duo ? AppDesign.iconSecondary : nil)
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

enum EmptyStateSize {
  case page, card, row, menu
}

enum EmptyIllustrationKind {
  case chart
  case history
  case vocabulary
  case styles
  case search
  case alert
  case notes
  case globe
  case clock
}

/// Unified 4-size EmptyState (page / card / row / menu) with quiet-slate wireframes & two-tone icons,
/// spinning reload button, 300ms fade+6pt rise (reduced-motion safe), and VoiceOver polite announcement.
struct EmptyState: View {
  let symbol: String
  let illustration: EmptyIllustrationKind?
  let size: EmptyStateSize
  let title: String
  var titleVerbatim: Bool = false
  let message: String
  var actionTitle: String? = nil
  var actionSecondary: Bool = false
  var secondaryActionTitle: String? = nil
  var retrying: Bool = false
  var announceNoResults: Bool = false
  var action: (() -> Void)? = nil
  var secondaryAction: (() -> Void)? = nil

  @State private var appeared = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    symbol: String = "tray",
    illustration: EmptyIllustrationKind? = nil,
    size: EmptyStateSize = .page,
    title: String,
    titleVerbatim: Bool = false,
    message: String = "",
    actionTitle: String? = nil,
    actionSecondary: Bool = false,
    secondaryActionTitle: String? = nil,
    retrying: Bool = false,
    announceNoResults: Bool = false,
    action: (() -> Void)? = nil,
    secondaryAction: (() -> Void)? = nil
  ) {
    self.symbol = symbol
    self.illustration = illustration
    self.size = size
    self.title = title
    self.titleVerbatim = titleVerbatim
    self.message = message
    self.actionTitle = actionTitle
    self.actionSecondary = actionSecondary
    self.secondaryActionTitle = secondaryActionTitle
    self.retrying = retrying
    self.announceNoResults = announceNoResults
    self.action = action
    self.secondaryAction = secondaryAction
  }

  @ViewBuilder
  private var titleText: some View {
    if titleVerbatim {
      Text(verbatim: title)
    } else {
      Text(LocalizedStringKey(title))
    }
  }

  var body: some View {
    Group {
      switch size {
      case .page: pageLayout
      case .card: cardLayout
      case .row: rowLayout
      case .menu: menuLayout
      }
    }
    .opacity(appeared ? 1 : 0)
    .offset(y: appeared || reduceMotion ? 0 : 6)
    .onAppear {
      withAnimation(ProductMotion.resolve(ProductMotion.enterPanel, reduce: reduceMotion)) {
        appeared = true
      }
      if announceNoResults {
        UIAccessibility.post(notification: .announcement, argument: title)
      }
    }
  }

  private var pageLayout: some View {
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
      titleText
        .font(.headline)
        .foregroundStyle(.primary)
        .multilineTextAlignment(.center)
      if !message.isEmpty {
        Text(LocalizedStringKey(message))
          .font(.footnote)
          .foregroundStyle(AppDesign.ink2)
          .multilineTextAlignment(.center)
          .lineSpacing(3)
          .frame(maxWidth: 268)
      }
      if actionTitle != nil || secondaryActionTitle != nil {
        HStack(spacing: 10) {
          if let actionTitle, let action {
            Button(action: action) {
              HStack(spacing: 6) {
                if retrying || illustration == .alert {
                  TurningRefreshIcon(
                    spinning: retrying,
                    size: 14,
                    color: actionSecondary ? AppDesign.accent : .white
                  )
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
          }
          if let secondaryActionTitle, let secondaryAction {
            Button(action: secondaryAction) {
              Text(LocalizedStringKey(secondaryActionTitle))
                .font(.subheadline.weight(.medium))
                .foregroundStyle(AppDesign.accent)
                .lineLimit(1)
                .padding(.horizontal, 12)
                .frame(minHeight: 38)
            }
            .buttonStyle(PressFeedbackStyle())
          }
        }
        .padding(.top, 4)
      }
    }
    .frame(maxWidth: .infinity)
    .padding(.vertical, 32)
    .padding(.horizontal, 16)
  }

  private var cardLayout: some View {
    HStack(spacing: 12) {
      ZStack {
        RoundedRectangle(cornerRadius: AppDesign.Radius.tile, style: .continuous)
          .fill(AppDesign.emptySlate.opacity(0.12))
        KubaiDuotoneIconView(duotoneIconForCard, size: 22, color: AppDesign.emptySlate)
      }
      .frame(width: 40, height: 40)
      .accessibilityHidden(true)

      titleText
        .font(.subheadline.weight(.medium))
        .foregroundStyle(.primary)
        .lineLimit(2)
        .multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, alignment: .leading)

      if let actionTitle, let action {
        Button(action: action) {
          HStack(spacing: 5) {
            if retrying || illustration == .alert {
              TurningRefreshIcon(spinning: retrying, size: 13, color: AppDesign.accent)
            }
            Text(LocalizedStringKey(actionTitle))
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
              .lineLimit(1)
              .fixedSize(horizontal: true, vertical: false)
          }
          .padding(.horizontal, 8)
          .frame(minHeight: 36)
          .contentShape(Rectangle())
        }
        .buttonStyle(PressFeedbackStyle())
        .disabled(retrying)
      }
    }
    .padding(.horizontal, 12)
    .padding(.vertical, 10)
    .frame(minHeight: 56)
  }

  private var rowLayout: some View {
    HStack(spacing: 12) {
      titleText
        .font(.footnote)
        .foregroundStyle(AppDesign.ink2)
        .frame(maxWidth: .infinity, alignment: .leading)
      if let actionTitle, let action {
        Button(action: action) {
          Text(LocalizedStringKey(actionTitle))
            .font(.footnote.weight(.medium))
            .foregroundStyle(AppDesign.accent)
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
        }
        .buttonStyle(.plain)
      }
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 48)
  }

  private var menuLayout: some View {
    titleText
      .font(.footnote)
      .foregroundStyle(AppDesign.ink2)
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, 16)
      .padding(.vertical, 14)
  }

  private var duotoneIconForCard: KubaiDuotoneIconName {
    switch illustration {
    case .alert: .alert
    case .chart: .panelBottom
    case .clock: .clock
    case .globe: .globe
    case .notes: .notes
    case .search: .search
    case .styles: .sparkles
    case .vocabulary: .notes
    case .history, .none: .clock
    }
  }
}

private struct EmptySlateIllustration: View {
  let kind: EmptyIllustrationKind
  var body: some View {
    let slate = AppDesign.emptySlate
    ZStack {
      switch kind {
      case .chart:
        RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous)
          .fill(slate.opacity(0.10))
          .frame(width: 84, height: 64)
          .overlay {
            HStack(alignment: .bottom, spacing: 6) {
              RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous).fill(slate.opacity(0.32)).frame(width: 10, height: 16)
              RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous).fill(slate.opacity(0.45)).frame(width: 10, height: 28)
              RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous).fill(slate.opacity(0.28)).frame(width: 10, height: 20)
              RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous).fill(slate.opacity(0.55)).frame(width: 10, height: 34)
            }
            .padding(.bottom, 10)
          }
      case .history:
        // 120x90 miniature History card-stack wireframe
        VStack(spacing: 8) {
          ForEach(0..<2, id: \.self) { index in
            VStack(alignment: .leading, spacing: 5) {
              HStack {
                RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous)
                  .fill(slate.opacity(0.28)).frame(width: index == 0 ? 34 : 26, height: 4)
                Spacer()
                RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous)
                  .fill(slate.opacity(0.18)).frame(width: 18, height: 4)
              }
              RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous)
                .fill(slate.opacity(0.52)).frame(width: index == 0 ? 78 : 64, height: 5)
              RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous)
                .fill(slate.opacity(0.24)).frame(width: index == 0 ? 62 : 48, height: 4)
            }
            .padding(8)
            .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).strokeBorder(AppDesign.outline, lineWidth: 1))
            .shadow(color: Color.black.opacity(0.05), radius: 3, x: 0, y: 2)
          }
        }
        .frame(width: 120, height: 90)
      case .vocabulary:
        // 120x90 miniature grouped vocabulary list wireframe with quiet-slate + mark
        ZStack(alignment: .bottomTrailing) {
          VStack(spacing: 6) {
            ForEach(0..<3, id: \.self) { idx in
              HStack(spacing: 8) {
                RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous)
                  .fill(slate.opacity(idx == 0 ? 0.32 : 0.20)).frame(width: 12, height: 12)
                RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous)
                  .fill(slate.opacity(idx == 0 ? 0.52 : 0.30)).frame(width: idx == 0 ? 54 : (idx == 1 ? 42 : 48), height: 5)
                Spacer()
              }
              if idx < 2 { Divider().opacity(0.5) }
            }
          }
          .padding(10)
          .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous))
          .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).strokeBorder(AppDesign.outline, lineWidth: 1))
          .shadow(color: Color.black.opacity(0.05), radius: 3, x: 0, y: 2)

          Circle()
            .fill(slate)
            .frame(width: 22, height: 22)
            .overlay(KubaiIconView(.plus, size: 11, strokeWidth: 2.2, color: .white))
            .offset(x: 4, y: 4)
        }
        .frame(width: 112, height: 84)
      case .styles:
        // 120x90 miniature Style card wireframe with icon tile + pill button
        VStack(spacing: 8) {
          ForEach(0..<2, id: \.self) { idx in
            HStack(spacing: 8) {
              RoundedRectangle(cornerRadius: AppDesign.Radius.icon, style: .continuous)
                .fill(slate.opacity(idx == 0 ? 0.28 : 0.16)).frame(width: 20, height: 20)
              VStack(alignment: .leading, spacing: 4) {
                RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous)
                  .fill(slate.opacity(0.52)).frame(width: idx == 0 ? 40 : 32, height: 5)
                RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous)
                  .fill(slate.opacity(0.24)).frame(width: idx == 0 ? 50 : 42, height: 4)
              }
              Spacer(minLength: 4)
              Capsule()
                .fill(idx == 0 ? slate : slate.opacity(0.18))
                .frame(width: 24, height: 12)
            }
            .padding(8)
            .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).strokeBorder(AppDesign.outline, lineWidth: 1))
            .shadow(color: Color.black.opacity(0.05), radius: 3, x: 0, y: 2)
          }
        }
        .frame(width: 120, height: 90)
      case .search:
        // Compact 80x60 search-over-card wireframe
        ZStack(alignment: .bottomTrailing) {
          VStack(alignment: .leading, spacing: 5) {
            RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous).fill(slate.opacity(0.42)).frame(width: 44, height: 5)
            RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous).fill(slate.opacity(0.22)).frame(width: 56, height: 4)
            RoundedRectangle(cornerRadius: AppDesign.Radius.chip, style: .continuous).fill(slate.opacity(0.16)).frame(width: 36, height: 4)
          }
          .padding(10)
          .frame(width: 72, height: 50, alignment: .leading)
          .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous))
          .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).strokeBorder(AppDesign.outline, lineWidth: 1))
          .shadow(color: Color.black.opacity(0.05), radius: 3, x: 0, y: 2)

          KubaiDuotoneIconView(.search, size: 22, color: slate)
            .padding(4)
            .background(AppDesign.canvas, in: Circle())
            .offset(x: 6, y: 6)
        }
        .frame(width: 80, height: 60)
      case .alert:
        KubaiDuotoneIconView(.alert, size: 48, color: slate)
      case .notes:
        KubaiDuotoneIconView(.notes, size: 48, color: slate)
      case .globe:
        KubaiDuotoneIconView(.globe, size: 48, color: slate)
      case .clock:
        KubaiDuotoneIconView(.clock, size: 48, color: slate)
      }
    }
  }
}

// MARK: - Waiting & Loading Primitives (300ms Delay / 500ms Min, Shimmer Skeletons, Turning Icons)

/// Shared 300ms show-delay + 500ms minimum-duration gate so sub-300ms operations never flicker.
@MainActor
final class DelayedLoadingGate: ObservableObject {
  @Published private(set) var visible = false
  private var isLoading = false
  private var shownAt: Date?
  private var task: Task<Void, Never>?

  func update(loading: Bool, delayMs: UInt64 = 300, minVisibleMs: UInt64 = 500) {
    if loading {
      if isLoading && (visible || task != nil) { return }
      isLoading = true
      task?.cancel()
      task = nil
      if visible { return }
      task = Task { @MainActor [weak self] in
        do { try await Task.sleep(nanoseconds: delayMs * 1_000_000) } catch { return }
        guard let self, self.isLoading else { return }
        self.task = nil
        self.shownAt = Date()
        self.visible = true
      }
    } else {
      if !isLoading && !visible && task == nil { return }
      isLoading = false
      task?.cancel()
      task = nil
      guard visible else { return }
      let elapsedMs = UInt64(max(0, Date().timeIntervalSince(shownAt ?? Date())) * 1000)
      if elapsedMs >= minVisibleMs {
        visible = false
        shownAt = nil
      } else {
        let remaining = minVisibleMs - elapsedMs
        task = Task { @MainActor [weak self] in
          do { try await Task.sleep(nanoseconds: remaining * 1_000_000) } catch { return }
          guard let self, !self.isLoading else { return }
          self.task = nil
          self.visible = false
          self.shownAt = nil
        }
      }
    }
  }
}

/// 1.2s shimmer sweep across skeleton shapes (collapses to soft opacity pulse under Reduce Motion).
struct ShimmerModifier: ViewModifier {
  @State private var phase: CGFloat = -0.6
  @State private var pulse = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme

  func body(content: Content) -> some View {
    if reduceMotion {
      content
        .opacity(pulse ? 0.55 : 0.92)
        .onAppear {
          withAnimation(ProductMotion.easeInOut(0.9).repeatForever(autoreverses: true)) {
            pulse = true
          }
        }
    } else {
      content
        .overlay {
          GeometryReader { geo in
            let bandWidth = max(140, geo.size.width * 0.65)
            LinearGradient(
              colors: [
                Color.clear,
                Color.white.opacity(colorScheme == .dark ? 0.14 : 0.72),
                Color.clear,
              ],
              startPoint: .leading,
              endPoint: .trailing
            )
            .frame(width: bandWidth)
            .offset(x: phase * (geo.size.width + bandWidth) - bandWidth * 0.5)
          }
          .allowsHitTesting(false)
        }
        .clipped()
        .onAppear {
          phase = -0.4
          withAnimation(ProductMotion.linear(1.2).repeatForever(autoreverses: false)) {
            phase = 1.4
          }
        }
    }
  }
}

struct SkeletonBar: View {
  var width: CGFloat? = nil
  var height: CGFloat = 12
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    RoundedRectangle(cornerRadius: 6, style: .continuous)
      .fill(colorScheme == .dark ? Color.white.opacity(0.08) : Color(red: 240/255, green: 240/255, blue: 242/255))
      .frame(width: width, height: height)
      .frame(maxWidth: width == nil ? .infinity : nil, alignment: .leading)
  }
}

struct CardSkeletonList: View {
  var count: Int = 3
  var body: some View {
    VStack(spacing: 12) {
      ForEach(0..<count, id: \.self) { idx in
        VStack(alignment: .leading, spacing: 10) {
          SkeletonBar(width: idx % 2 == 0 ? 132 : 108, height: 14)
          SkeletonBar(height: 12)
          SkeletonBar(width: idx % 2 == 0 ? 196 : 156, height: 12)
        }
        .productCard()
      }
    }
    .modifier(ShimmerModifier())
    .accessibilityHidden(true)
  }
}

struct GroupedRowSkeletonList: View {
  var count: Int = 4
  var showLeadingTile: Bool = true
  var body: some View {
    VStack(spacing: 0) {
      ForEach(0..<count, id: \.self) { idx in
        if idx > 0 { Divider().padding(.leading, showLeadingTile ? 56 : 16) }
        HStack(spacing: 12) {
          if showLeadingTile {
            SkeletonBar(width: 32, height: 32)
              .clipShape(RoundedRectangle(cornerRadius: AppDesign.Radius.icon, style: .continuous))
          }
          SkeletonBar(width: idx % 2 == 0 ? 148 : 112, height: 14)
          Spacer()
          SkeletonBar(width: 42, height: 12)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: AppDesign.rowMinHeight)
      }
    }
    .groupedInsetCard()
    .modifier(ShimmerModifier())
    .accessibilityHidden(true)
  }
}

struct DetailSkeletonView: View {
  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      VStack(alignment: .leading, spacing: 10) {
        SkeletonBar(width: 140, height: 18)
        SkeletonBar(height: 12)
        SkeletonBar(width: 210, height: 12)
      }
      .productCard()
      .modifier(ShimmerModifier())
      GroupedRowSkeletonList(count: 2, showLeadingTile: false)
    }
    .accessibilityHidden(true)
  }
}

/// Action icon (e.g. refresh / sync) that turns smoothly in whole turns while active,
/// honoring Reduce Motion by keeping the icon static.
struct TurningRefreshIcon: View {
  let spinning: Bool
  var size: CGFloat = 15
  var strokeWidth: CGFloat = 2.0
  var color: Color = AppDesign.accent

  @State private var angle: Double = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    KubaiIconView(.refresh, size: size, strokeWidth: strokeWidth, color: color)
      .rotationEffect(.degrees(reduceMotion ? 0 : angle))
      .onChange(of: spinning) { active in
        guard !reduceMotion else { return }
        if active {
          withAnimation(ProductMotion.linear(0.9).repeatForever(autoreverses: false)) {
            angle += 360
          }
        } else {
          let nextWhole = ceil(angle / 360.0) * 360.0
          withAnimation(ProductMotion.easeOutStrong(0.32)) {
            angle = nextWhole
          }
        }
      }
      .onAppear {
        guard spinning, !reduceMotion else { return }
        withAnimation(ProductMotion.linear(0.9).repeatForever(autoreverses: false)) {
          angle = 360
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

/// Consistent tactile press response matching iOS HIG (snappy press-in, spring rebound).
struct PressFeedbackStyle: ButtonStyle {
  var scale: CGFloat = 0.965
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .scaleEffect(configuration.isPressed && !reduceMotion ? scale : 1)
      .opacity(configuration.isPressed ? 0.84 : 1)
      .animation(
        ProductMotion.resolve(configuration.isPressed ? ProductMotion.press : ProductMotion.spring, reduce: reduceMotion),
        value: configuration.isPressed
      )
  }
}

/// List-row press feedback: a quick surface highlight, like a grouped table cell.
struct RowPressStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .background(Color.primary.opacity(configuration.isPressed ? 0.08 : 0))
      .animation(.easeOut(duration: configuration.isPressed ? 0.05 : 0.22), value: configuration.isPressed)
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
    .animation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion), value: active)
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

/// Observes the enclosing `UINavigationController` stack depth across interactive swipe-back,
/// pull-down zoom return, and cancelled edge-pop transitions so root dock visibility always
/// recovers cleanly without getting stuck hidden.
struct NavigationRootObserver: UIViewControllerRepresentable {
  let onRootVisible: () -> Void

  func makeUIViewController(context: Context) -> ObserverController {
    ObserverController(onRootVisible: onRootVisible)
  }

  func updateUIViewController(_ uiViewController: ObserverController, context: Context) {
    uiViewController.onRootVisible = onRootVisible
  }

  final class ObserverController: UIViewController {
    var onRootVisible: () -> Void

    init(onRootVisible: @escaping () -> Void) {
      self.onRootVisible = onRootVisible
      super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func viewWillAppear(_ animated: Bool) {
      super.viewWillAppear(animated)
      if let coordinator = transitionCoordinator {
        coordinator.animate(alongsideTransition: nil) { [weak self] context in
          guard let self, !context.isCancelled else { return }
          self.notifyIfAtRoot()
        }
        coordinator.notifyWhenInteractionChanges { [weak self] context in
          guard let self, !context.isCancelled else { return }
          self.notifyIfAtRoot()
        }
      } else {
        notifyIfAtRoot()
      }
    }

    override func viewDidAppear(_ animated: Bool) {
      super.viewDidAppear(animated)
      notifyIfAtRoot()
    }

    private func notifyIfAtRoot() {
      guard let nav = navigationController else { return }
      if nav.viewControllers.count <= 1 {
        DispatchQueue.main.async { [weak self] in
          guard let self, (self.navigationController?.viewControllers.count ?? 0) <= 1 else { return }
          self.onRootVisible()
        }
      }
    }
  }
}

/// Reusable iOS 26 Capsule segmented control with spring thumb AND continuous horizontal drag-to-slide switching (#10).
struct OpenLessSegmentedControl<Value: Hashable>: View {
  let items: [(value: Value, title: String)]
  @Binding var selection: Value
  var hapticsEnabled: Bool = true
  @Namespace private var namespace
  @GestureState private var dragIndex: Int? = nil
  @State private var trackWidth: CGFloat = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var activeIndex: Int {
    if let dragIndex, items.indices.contains(dragIndex) { return dragIndex }
    return items.firstIndex(where: { $0.value == selection }) ?? 0
  }

  var body: some View {
    HStack(spacing: 2) {
      ForEach(Array(items.enumerated()), id: \.element.value) { idx, item in
        let selected = activeIndex == idx
        Button {
          guard selection != item.value else { return }
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
            selection = item.value
          }
        } label: {
          Text(LocalizedStringKey(item.title))
            .font(.subheadline.weight(selected ? .semibold : .medium))
            .foregroundStyle(selected ? Color.primary : AppDesign.ink2)
            .lineLimit(1)
            .minimumScaleFactor(0.85)
            .frame(maxWidth: .infinity, minHeight: 34)
            .background {
              if selected {
                Capsule(style: .continuous)
                  .fill(AppDesign.surface)
                  .shadow(color: Color.black.opacity(0.08), radius: 3, x: 0, y: 1)
                  .matchedGeometryEffect(id: "segThumb", in: namespace)
              }
            }
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
    .padding(3)
    .background(AppDesign.surface2, in: Capsule(style: .continuous))
    .background(
      GeometryReader { geo in
        Color.clear
          .onAppear { trackWidth = geo.size.width }
          .onChange(of: geo.size.width) { trackWidth = $0 }
      }
    )
    .contentShape(Capsule())
    .simultaneousGesture(
      DragGesture(minimumDistance: 8)
        .updating($dragIndex) { value, state, _ in
          guard items.count > 1, trackWidth > 1 else { return }
          let idx = min(max(Int(floor((value.location.x / trackWidth) * CGFloat(items.count))), 0), items.count - 1)
          if state != idx {
            state = idx
            InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          }
        }
        .onEnded { value in
          guard items.count > 1, trackWidth > 1 else { return }
          let idx = min(max(Int(floor((value.location.x / trackWidth) * CGFloat(items.count))), 0), items.count - 1)
          let chosen = items[idx].value
          guard selection != chosen else { return }
          withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
            selection = chosen
          }
        }
    )
    .animation(
      ProductMotion.resolve(dragIndex != nil ? ProductMotion.settle : ProductMotion.move, reduce: reduceMotion),
      value: activeIndex
    )
  }
}

/// Standard iOS Settings horizontal push selection list with blue checkmarks (replaces popup menus).
struct SettingsOptionSelectionView<Value: Hashable>: View {
  struct Option: Identifiable {
    let value: Value
    let title: String
    var localized: Bool = true
    var id: Value { value }
  }

  let title: String
  var caption: String? = nil
  let options: [Option]
  @Binding var selection: Value
  var hapticsEnabled: Bool = true
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: title)

      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          if let caption, !caption.isEmpty {
            Text(LocalizedStringKey(caption))
              .font(.footnote)
              .foregroundStyle(AppDesign.ink2)
              .padding(.horizontal, 8)
          }

          VStack(spacing: 0) {
            ForEach(Array(options.enumerated()), id: \.element.value) { idx, option in
              if idx > 0 { Divider().padding(.leading, 16) }
              let isSelected = selection == option.value
              Button {
                InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
                selection = option.value
              } label: {
                HStack(spacing: 12) {
                  Group {
                    if option.localized {
                      Text(LocalizedStringKey(option.title))
                    } else {
                      Text(verbatim: option.title)
                    }
                  }
                  .font(.body)
                  .foregroundStyle(.primary)
                  Spacer()
                  if isSelected {
                    KubaiIconView(.check, size: 17, strokeWidth: 2.3, color: AppDesign.accent)
                  }
                }
                .padding(.horizontal, 16)
                .frame(minHeight: AppDesign.rowMinHeight)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
          }
          .groupedInsetCard()
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
  }
}

extension View {
  @ViewBuilder
  func navigationDestinationCompat<V: Hashable, D: View>(
    item: Binding<V?>,
    @ViewBuilder destination: @escaping (V) -> D
  ) -> some View {
    if #available(iOS 17.0, *) {
      navigationDestination(item: item, destination: destination)
    } else {
      navigationDestination(
        isPresented: Binding(
          get: { item.wrappedValue != nil },
          set: { if !$0 { item.wrappedValue = nil } }
        )
      ) {
        if let value = item.wrappedValue {
          destination(value)
        }
      }
    }
  }
}
