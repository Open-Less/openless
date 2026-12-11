import Foundation
import OpenLessShared
import SwiftUI
import UIKit

/// Extension-safe URL opener for `OpenLessKeyboard` (`APPLICATION_EXTENSION_API_ONLY`).
///
/// Escalation priority:
/// 1. Mounted SwiftUI `@Environment(\.openURL)` (`OpenURLAction`) captured from the keyboard toolbar.
/// 2. PAC-safe Objective-C responder-chain dispatch (`OLOpenURLViaResponderChain`), strictly
///    targeting the `UIApplication` responder (skipping `UIWindowScene`).
/// 3. `NSExtensionContext.open(_:completionHandler:)` fallback.
@MainActor
final class KeyboardOpenURLBridge {
  private var environmentAction: OpenURLAction?

  var environmentCapture: some View {
    OpenURLEnvironmentCapture(
      appeared: { [weak self] action in self?.environmentAction = action },
      disappeared: { [weak self] in self?.environmentAction = nil }
    )
  }

  /// Attempts to open `url` using the 3-tier priority ladder, invoking `completion` at most once
  /// on `@MainActor`.
  func open(
    _ url: URL,
    from controller: UIInputViewController,
    completion: (@MainActor (Bool) -> Void)? = nil
  ) {
    let gate = OpenURLCompletionGate(completion)

    // Priority 1: SwiftUI @Environment(\.openURL)
    if let environmentAction, url.scheme == VoiceStartDeepLink.scheme {
      environmentAction(url) { [weak controller] accepted in
        Task { @MainActor [weak controller] in
          if accepted {
            gate.finish(true)
          } else {
            Self.openViaResponderChain(url, from: controller, gate: gate)
          }
        }
      }
      return
    }

    Self.openViaResponderChain(url, from: controller, gate: gate)
  }

  private static func openViaResponderChain(
    _ url: URL,
    from controller: UIInputViewController?,
    gate: OpenURLCompletionGate
  ) {
    #if OPENLESS_APPSTORE
    Self.openViaExtensionContext(url, from: controller, gate: gate)
    #else
    guard let controller else {
      gate.finish(false)
      return
    }
    OLOpenURLViaResponderChain(controller, url) { [weak controller] accepted in
      Task { @MainActor [weak controller] in
        if accepted {
          gate.finish(true)
        } else {
          Self.openViaExtensionContext(url, from: controller, gate: gate)
        }
      }
    }
    #endif
  }

  private static func openViaExtensionContext(
    _ url: URL,
    from controller: UIInputViewController?,
    gate: OpenURLCompletionGate
  ) {
    guard let context = controller?.extensionContext else {
      gate.finish(false)
      return
    }
    context.open(url) { accepted in
      Task { @MainActor in
        gate.finish(accepted)
      }
    }
  }
}

@MainActor
private final class OpenURLCompletionGate {
  private var completed = false
  private let completion: (@MainActor (Bool) -> Void)?

  init(_ completion: (@MainActor (Bool) -> Void)?) {
    self.completion = completion
  }

  func finish(_ accepted: Bool) {
    guard !completed else { return }
    completed = true
    completion?(accepted)
  }
}

private struct OpenURLEnvironmentCapture: View {
  @Environment(\.openURL) private var openURL
  let appeared: @MainActor (OpenURLAction) -> Void
  let disappeared: @MainActor () -> Void

  var body: some View {
    Color.clear
      .allowsHitTesting(false)
      .accessibilityHidden(true)
      .onAppear { appeared(openURL) }
      .onDisappear { disappeared() }
  }
}
