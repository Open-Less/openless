import Foundation
import ObjectiveC
import OpenLessShared
import UIKit

/// Passively resolves the host application's bundle identifier at the exact instant of a
/// Mode A cold-start mic tap so the main app can automatically return the user to that app.
///
/// Safety invariants (learned from `getdictus/dictus-ios` `HostAppResolver`):
/// - NEVER calls `stopConnection` or `checkConnection` on `_UIKeyboardArbiterClient` (no XPC disruption).
/// - NEVER trusts `sourceBundleIdentifier` directly (which can stay stale across app switches);
///   harvests `(processIdentifier -> sourceBundleIdentifier)` into an in-memory PID table and
///   looks up `_hostProcessIdentifier` on the live `UIInputViewController`.
/// - Degrades cleanly to `nil` if any runtime property changes on a future iOS release.
@MainActor
enum HostAppResolver {
  private static var pidToBundleID: [Int: String] = [:]

  private static let arbiterClassNames = [
    "_UIKeyboardArbiterClientInputDestination",
    "_UIKeyboardArbiterClient",
  ]

  static func resolveCurrentHostBundleID(for controller: UIInputViewController) -> String? {
    harvestArbiterStateIfAvailable()
    guard let hostPID = hostProcessIdentifier(of: controller) else { return nil }
    guard let bundleID = pidToBundleID[hostPID] else { return nil }
    return VoiceStartDeepLink.validatedBundleID(bundleID)
  }

  private static func harvestArbiterStateIfAvailable() {
    guard let state = currentClientState() else { return }
    let pid = (safeValue(forKey: "processIdentifier", on: state) as? NSNumber)?.intValue
    let bundle = safeValue(forKey: "sourceBundleIdentifier", on: state) as? String
    if let pid, pid > 0, let bundle = VoiceStartDeepLink.validatedBundleID(bundle) {
      pidToBundleID[pid] = bundle
    }
  }

  private static func currentClientState() -> NSObject? {
    for className in arbiterClassNames {
      guard let arbiterClass = NSClassFromString(className) as? NSObject.Type else { continue }
      let selector = NSSelectorFromString("sharedInstance")
      let classObject = arbiterClass as AnyObject
      guard classObject.responds(to: selector),
        let client = classObject.perform(selector)?.takeUnretainedValue() as? NSObject,
        let state = safeValue(forKey: "currentClientState", on: client) as? NSObject
      else { continue }
      return state
    }
    return nil
  }

  private static func hostProcessIdentifier(of controller: UIInputViewController) -> Int? {
    guard let pid = (safeValue(forKey: "_hostProcessIdentifier", on: controller) as? NSNumber)?.intValue,
      pid > 0
    else { return nil }
    return pid
  }

  private static func safeValue(forKey key: String, on object: NSObject) -> Any? {
    guard object.responds(to: NSSelectorFromString(key)) else { return nil }
    return object.value(forKey: key)
  }
}
