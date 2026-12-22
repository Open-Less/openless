import OpenLessShared
import SwiftUI
import UIKit

@main
struct OpenLessApp: App {
  private let controller = AppController.shared
  private let dialogAPI = DialogAPI.shared
  @Environment(\.scenePhase) private var scenePhase

  init() {
    UIWindow.appearance().backgroundColor = UIColor(named: "LaunchBackground") ?? .systemBackground
  }

  var body: some Scene {
    WindowGroup {
      RootShellView(controller: controller, dialogAPI: dialogAPI)
        .background(Color("LaunchBackground").ignoresSafeArea())
        .overlay(alignment: .topLeading) {
          PiPInlineSourceHost(keepAlive: controller.services.pipController)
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
