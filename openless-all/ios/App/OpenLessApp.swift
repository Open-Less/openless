import OpenLessShared
import SwiftUI
import UIKit

@main
struct OpenLessApp: App {
  @StateObject private var controller = AppController.shared
  @StateObject private var dialogAPI = DialogAPI.shared
  @Environment(\.scenePhase) private var scenePhase

  init() {
    UIScrollView.appearance().showsVerticalScrollIndicator = false
    UIScrollView.appearance().showsHorizontalScrollIndicator = false
    UIWindow.appearance().backgroundColor = UIColor(named: "LaunchBackground") ?? .systemBackground
  }

  var body: some Scene {
    WindowGroup {
      RootShellView(controller: controller, dialogAPI: dialogAPI)
        .id(controller.runtimeID)
        .background(Color("LaunchBackground").ignoresSafeArea())
        .overlay(alignment: .topLeading) {
          PiPInlineSourceHost(keepAlive: controller.services.pipController)
            .id(controller.runtimeID)
        }
        .overlay {
          if controller.restarting {
            HStack(spacing: 10) {
              ProgressView()
                .controlSize(.small)
              Text("正在重载应用…")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(AppDesign.ink)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)
            .liquidGlass(in: RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous), interactive: false)
          }
        }
        .modifier(InterfacePreferenceModifier(preferences: controller.interfacePreferences))
        .onChange(of: scenePhase) { phase in
          controller.handleScenePhaseChanged(phase)
          if phase != .active {
            dialogAPI.flushPendingDeletionImmediately()
          }
        }
        .onOpenURL { url in
          guard url.scheme == VoiceStartDeepLink.scheme else { return }
          _ = controller.handleVoiceDeepLink(url)
        }
    }
  }
}

private struct PiPInlineSourceHost: View {
  @ObservedObject var keepAlive: PiPKeepAliveController

  var body: some View {
    if keepAlive.shouldMountSource {
      PiPInlineSource(keepAlive: keepAlive)
        .frame(width: 300, height: 1)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
  }
}
