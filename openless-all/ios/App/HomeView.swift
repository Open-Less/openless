import OpenLessShared
import SwiftUI
import UIKit

/// Pure, distraction-free Overview screen (S01 / S02).
/// Automatically refreshes silently on cold start and foreground activation;
/// no in-app recording cards, live transcription cards or manual refresh buttons.
struct HomeView: View {
  @ObservedObject var controller: AppController
  var onOpenHistory: () -> Void = {}
  var onOpenInstallation: () -> Void = {}

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        HStack(spacing: 12) {
          OpenLessMark(size: 34)
          Text("OpenLess")
            .font(.system(size: 22, weight: .semibold))
            .tracking(-0.6)
          Spacer(minLength: 8)
          LiquidGlassCircleButton(
            icon: .keyboardPlus,
            size: 38,
            iconSize: 20,
            strokeWidth: 1.85,
            tint: AppDesign.accent,
            secondaryTint: AppDesign.teal,
            label: "添加与切换键盘",
            identifier: "keyboardSetup",
            action: onOpenInstallation
          )
        }
        .padding(.top, 4)

        OverviewMetricsView(
          controller: controller,
          library: controller.library,
          onOpenHistory: onOpenHistory,
          onOpenInstallation: onOpenInstallation
        )
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 28)
    }
    .background(AppDesign.canvas)
    .toolbar(.hidden, for: .navigationBar)
    .onAppear {
      controller.refreshHistory()
    }
  }
}
