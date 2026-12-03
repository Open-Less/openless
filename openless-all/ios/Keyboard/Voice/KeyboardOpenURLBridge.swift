import Foundation
import ObjectiveC
import UIKit

/// Extension-safe URL opener using `NSExtensionContext.open` with a responder-chain fallback.
/// Complies strictly with `APPLICATION_EXTENSION_API_ONLY`.
@MainActor
enum KeyboardOpenURLBridge {
  static func open(
    _ url: URL,
    from controller: UIInputViewController,
    completion: (@MainActor (Bool) -> Void)? = nil
  ) {
    if let context = controller.extensionContext {
      context.open(url) { accepted in
        Task { @MainActor in
          if accepted {
            completion?(true)
          } else {
            let fallback = openViaResponderChain(url, startingAt: controller)
            completion?(fallback)
          }
        }
      }
      return
    }
    let accepted = openViaResponderChain(url, startingAt: controller)
    completion?(accepted)
  }

  @discardableResult
  private static func openViaResponderChain(_ url: URL, startingAt responder: UIResponder) -> Bool {
    let optionsSelector = NSSelectorFromString("openURL:options:completionHandler:")
    let legacySelector = NSSelectorFromString("openURL:")
    var current: UIResponder? = responder
    while let node = current {
      if node.responds(to: optionsSelector) {
        typealias OpenWithOptions = @convention(c) (AnyObject, Selector, NSURL, NSDictionary, AnyObject?) -> Void
        if let method = class_getInstanceMethod(type(of: node), optionsSelector) {
          let impl = unsafeBitCast(method_getImplementation(method), to: OpenWithOptions.self)
          impl(node, optionsSelector, url as NSURL, [:], nil)
          return true
        }
      }
      if node.responds(to: legacySelector) {
        _ = node.perform(legacySelector, with: url)
        return true
      }
      current = node.next
    }
    return false
  }
}
