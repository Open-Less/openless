import OpenLessShared
import SwiftUI
import UIKit

@main
struct OpenLessApp: App {
  @StateObject private var controller = AppController.shared
  private let dialogAPI = DialogAPI.shared
  @Environment(\.scenePhase) private var scenePhase

  init() {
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
          DelayedRestartOverlay(restarting: controller.restarting)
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

private struct DelayedRestartOverlay: View {
  let restarting: Bool
  @StateObject private var gate = DelayedLoadingController()

  var body: some View {
    Group {
      if gate.isVisible {
        HStack(spacing: 10) {
          CompactRingSpinner(color: AppDesign.accent, size: 15)
          Text("正在重载应用…")
            .font(.subheadline.weight(.medium))
            .foregroundStyle(AppDesign.ink)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 14)
        .liquidGlass(
          in: RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous),
          interactive: false
        )
        .transition(.opacity)
      }
    }
    .onAppear { gate.update(active: restarting) }
    .onChange(of: restarting) { active in
      gate.update(active: active)
      if !active {
        VoiceOverAnnouncer.announce("应用重载完成")
      }
    }
  }
}
