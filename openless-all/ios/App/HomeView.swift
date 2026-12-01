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
  @Environment(\.productDockClearance) private var dockClearance

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        OverviewMetricsView(
          controller: controller,
          library: controller.library,
          onOpenHistory: onOpenHistory,
          onOpenInstallation: onOpenInstallation
        )
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 20)
    }
    .safeAreaInset(edge: .bottom, spacing: 0) {
      Color.clear.frame(height: dockClearance)
    }
    .background(AppDesign.canvas)
    // Same as Settings: large title at top-left, collapsing to a centered inline title on scroll.
    .navigationTitle("概览")
    .navigationBarTitleDisplayMode(.large)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        TopBarCircleButton(
          icon: .keyboardPlus,
          iconSize: 26,
          strokeWidth: 2.05,
          tint: AppDesign.accent,
          secondaryTint: AppDesign.iconSecondary,
          label: "添加与切换键盘",
          identifier: "keyboardSetup",
          action: onOpenInstallation
        )
      }
    }
    .onAppear {
      controller.refreshHistory()
    }
  }
}
