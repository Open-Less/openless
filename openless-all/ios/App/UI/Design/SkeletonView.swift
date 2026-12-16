import SwiftUI

// MARK: - Reusable Flat 2D Shimmer Skeleton Primitives (iOS 16.0+)

/// Single synchronized diagonal shimmer sweep applied once at the list container level,
/// replacing dozens of per-block `GeometryReader`s and out-of-phase infinite animations.
struct SynchronizedSkeletonShimmerModifier: ViewModifier {
  @State private var phase: CGFloat = -0.7
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func body(content: Content) -> some View {
    if reduceMotion {
      content
    } else {
      content
        .overlay {
          LinearGradient(
            stops: [
              .init(color: .clear, location: max(0, phase - 0.28)),
              .init(
                color: colorScheme == .dark
                  ? Color.white.opacity(0.14)
                  : Color.white.opacity(0.75),
                location: min(1, max(0, phase))
              ),
              .init(color: .clear, location: min(1, phase + 0.28)),
            ],
            startPoint: .topLeading,
            endPoint: .bottomTrailing
          )
          .allowsHitTesting(false)
        }
        .onAppear {
          phase = -0.45
          withAnimation(.linear(duration: 1.2).repeatForever(autoreverses: false)) {
            phase = 1.45
          }
        }
        .onDisappear {
          phase = -0.45
        }
    }
  }
}

/// Single shimmer skeleton bar or badge matching OpenLess's flat 2D card surfaces.
struct SkeletonBlock: View {
  var width: CGFloat? = nil
  let height: CGFloat
  var cornerRadius: CGFloat = 6

  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var baseFill: Color {
    if colorScheme == .dark {
      return Color.white.opacity(reduceMotion ? 0.06 : 0.08)
    }
    return Color(red: 240 / 255, green: 240 / 255, blue: 242 / 255)
      .opacity(reduceMotion ? 0.85 : 1.0)
  }

  var body: some View {
    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
      .fill(baseFill)
      .frame(width: width, height: height)
      .frame(maxWidth: width == nil ? .infinity : nil, alignment: .leading)
      .accessibilityHidden(true)
  }
}

// MARK: - Screen-Matched Skeleton Card Lists

enum SkeletonListStyle {
  case vocabulary
  case styles
  case market
  case history
  case recentHistory
  case translation
}

struct SkeletonCardListView: View {
  let style: SkeletonListStyle

  var body: some View {
    Group {
      switch style {
      case .vocabulary:
        vocabularySkeleton
      case .styles:
        stylesSkeleton
      case .market:
        marketSkeleton
      case .history:
        historySkeleton
      case .recentHistory:
        recentHistorySkeleton
      case .translation:
        translationSkeleton
      }
    }
    .modifier(SynchronizedSkeletonShimmerModifier())
    .allowsHitTesting(false)
    .accessibilityHidden(true)
  }

  // MARK: - Vocabulary (5 cards matching vocabularyRow)

  private var vocabularySkeleton: some View {
    let phraseWidths: [CGFloat] = [118, 152, 96, 138, 110]
    return VStack(spacing: 10) {
      ForEach(0..<5, id: \.self) { index in
        RigidCardContainer {
          HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 6) {
              HStack(spacing: 6) {
                SkeletonBlock(width: phraseWidths[index], height: 14, cornerRadius: 6)
                if index == 1 || index == 3 {
                  SkeletonBlock(width: 48, height: 14, cornerRadius: 7)
                }
              }
              SkeletonBlock(width: 64, height: 11, cornerRadius: 6)
                .opacity(index == 0 || index == 2 ? 1 : 0)
            }
            Spacer()
            SkeletonBlock(width: 38, height: 12, cornerRadius: 6)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 60)
        }
      }
    }
  }

  // MARK: - Installed Styles (4 cards matching compactStyleCard)

  private var stylesSkeleton: some View {
    let titleWidths: [CGFloat] = [94, 128, 108, 140]
    let metaWidths: [CGFloat] = [52, 86, 68, 76]
    return VStack(spacing: 10) {
      ForEach(0..<4, id: \.self) { index in
        RigidCardContainer {
          HStack(spacing: 12) {
            SkeletonBlock(width: 36, height: 36, cornerRadius: AppDesign.Radius.inner)

            VStack(alignment: .leading, spacing: 6) {
              SkeletonBlock(width: titleWidths[index], height: 16, cornerRadius: 5)
              SkeletonBlock(width: metaWidths[index], height: 11, cornerRadius: 4)
            }

            Spacer()

            SkeletonBlock(
              width: index == 0 ? 68 : 52,
              height: 28,
              cornerRadius: 14
            )
            .frame(minHeight: 44)
          }
          .padding(.horizontal, 14)
          .padding(.vertical, 12)
        }
      }
    }
  }

  // MARK: - Style Market (14 full-viewport compact cards matching marketRow)

  private var marketSkeleton: some View {
    let titleWidths: [CGFloat] = [
      126, 104, 148, 114, 136, 98, 152,
      118, 140, 108, 144, 122, 134, 112,
    ]
    let authorWidths: [CGFloat] = [
      58, 66, 52, 72, 60, 56, 68,
      54, 64, 70, 58, 62, 50, 66,
    ]
    let metaWidths: [CGFloat] = [
      72, 66, 78, 68, 74, 64, 76,
      70, 68, 74, 66, 72, 70, 68,
    ]
    return VStack(spacing: 10) {
      ForEach(0..<titleWidths.count, id: \.self) { index in
        RigidCardContainer {
          HStack(spacing: 12) {
            SkeletonBlock(width: 36, height: 36, cornerRadius: AppDesign.Radius.inner)

            VStack(alignment: .leading, spacing: 6) {
              SkeletonBlock(width: titleWidths[index], height: 14, cornerRadius: 6)
              HStack(spacing: 8) {
                SkeletonBlock(width: authorWidths[index], height: 11, cornerRadius: 6)
                SkeletonBlock(width: metaWidths[index], height: 11, cornerRadius: 6)
              }
            }

            Spacer()

            SkeletonBlock(width: 56, height: 30, cornerRadius: 15)
              .frame(minHeight: 44)
          }
          .padding(.horizontal, 14)
          .padding(.vertical, 12)
          .frame(minHeight: 70)
        }
      }
    }
  }

  // MARK: - History (day section header + 4 cards matching historyCardRow)

  private var historySkeleton: some View {
    let secondLineInsets: [CGFloat] = [56, 92, 36, 78]
    return VStack(alignment: .leading, spacing: 10) {
      SkeletonBlock(width: 44, height: 16, cornerRadius: 5)
        .padding(.horizontal, 6)

      ForEach(0..<4, id: \.self) { index in
        RigidCardContainer(shadowEnabled: true) {
          VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 6) {
              SkeletonBlock(height: 17, cornerRadius: 5)
              SkeletonBlock(height: 17, cornerRadius: 5)
                .padding(.trailing, secondLineInsets[index])
            }

            HStack(spacing: 8) {
              SkeletonBlock(width: 42, height: 14, cornerRadius: 4)
              SkeletonBlock(width: 34, height: 14, cornerRadius: 4)
              Spacer()
              SkeletonBlock(width: 14, height: 14, cornerRadius: 4)
                .opacity(index.isMultiple(of: 2) ? 1 : 0)
            }
          }
          .padding(14)
        }
      }
    }
  }

  // MARK: - Recent History (2 compact cards for HomeScreen)

  private var recentHistorySkeleton: some View {
    let secondLineInsets: [CGFloat] = [68, 104]
    return VStack(spacing: 10) {
      ForEach(0..<2, id: \.self) { index in
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 7) {
            VStack(alignment: .leading, spacing: 6) {
              SkeletonBlock(height: 14, cornerRadius: 5)
              SkeletonBlock(height: 14, cornerRadius: 5)
                .padding(.trailing, secondLineInsets[index])
            }

            HStack(spacing: 8) {
              SkeletonBlock(width: 82, height: 11, cornerRadius: 4)
              SkeletonBlock(width: 36, height: 11, cornerRadius: 4)
              Spacer()
              SkeletonBlock(width: 10, height: 10, cornerRadius: 3)
            }
          }
          .padding(14)
        }
      }
    }
  }

  // MARK: - Translation (default target card + 3 language row cards)

  private var translationSkeleton: some View {
    let languageWidths: [CGFloat] = [74, 88, 66]
    return VStack(alignment: .leading, spacing: AppDesign.Space.section) {
      VStack(alignment: .leading, spacing: 0) {
        SkeletonBlock(width: 64, height: 16, cornerRadius: 5)
          .padding(.horizontal, 6)
          .padding(.bottom, 6)

        FlatGroupContainer {
          HStack {
            SkeletonBlock(width: 76, height: 16, cornerRadius: 5)
            Spacer()
            SkeletonBlock(width: 78, height: 30, cornerRadius: 15)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 52)
        }
      }

      VStack(alignment: .leading, spacing: 0) {
        SkeletonBlock(width: 64, height: 16, cornerRadius: 5)
          .padding(.horizontal, 6)
          .padding(.bottom, 6)

        VStack(spacing: 10) {
          ForEach(0..<3, id: \.self) { index in
            RigidCardContainer(cornerRadius: AppDesign.Radius.panel) {
              HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 5) {
                  SkeletonBlock(width: languageWidths[index], height: 16, cornerRadius: 5)
                  if index == 0 {
                    SkeletonBlock(width: 48, height: 10, cornerRadius: 4)
                  }
                }
                Spacer()
                if index == 0 {
                  SkeletonBlock(width: 18, height: 18, cornerRadius: 9)
                }
              }
              .padding(.horizontal, 16)
              .frame(minHeight: 54)
            }
          }
        }
      }
    }
  }
}

// MARK: - Market Style Detail Prompt Skeleton

struct SkeletonPromptCardView: View {
  private let lineTrailingInsets: [CGFloat] = [18, 52, 10, 68, 116]

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      SkeletonBlock(width: 136, height: 16, cornerRadius: 5)
        .padding(.horizontal, 6)
        .padding(.bottom, 6)

      RigidCardContainer {
        VStack(alignment: .leading, spacing: 10) {
          ForEach(0..<lineTrailingInsets.count, id: \.self) { index in
            SkeletonBlock(height: 12, cornerRadius: 4)
              .padding(.trailing, lineTrailingInsets[index])
          }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(14)
      }
    }
    .modifier(SynchronizedSkeletonShimmerModifier())
    .allowsHitTesting(false)
    .accessibilityHidden(true)
  }
}

// MARK: - Account Identity Card Skeleton

struct SkeletonAccountCardView: View {
  var body: some View {
    FlatGroupContainer {
      HStack(spacing: 14) {
        SkeletonBlock(width: 48, height: 48, cornerRadius: 24)

        VStack(alignment: .leading, spacing: 6) {
          SkeletonBlock(width: 108, height: 17, cornerRadius: 5)
          SkeletonBlock(width: 164, height: 12, cornerRadius: 4)
        }

        Spacer()
      }
      .padding(16)

      FlatRowDivider()

      SkeletonBlock(height: 46, cornerRadius: 23)
        .padding(12)
    }
    .modifier(SynchronizedSkeletonShimmerModifier())
    .allowsHitTesting(false)
    .accessibilityHidden(true)
  }
}
