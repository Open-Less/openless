import Foundation
#if !OPENLESS_APPSTORE
import ObjectiveC
#endif
import UIKit

/// Passively resolves the host application's bundle identifier at the instant of a
/// voice cold-start launch so the main app can automatically return the user to that app.
///
/// Safety invariants (adapted from `getdictus/dictus-ios`):
/// - NEVER calls `stopConnection` or `checkConnection` on `_UIKeyboardArbiterClient` (no XPC disruption).
/// - NEVER trusts `sourceBundleIdentifier` directly (which can stay stale across app switches);
///   harvests `(processIdentifier -> sourceBundleIdentifier)` into an in-memory PID table and
///   looks up `_hostProcessIdentifier` on the live `UIInputViewController`.
/// - Degrades cleanly to `nil` if any runtime property changes on a future iOS release.
@MainActor
enum HostAppResolver {
  static func resolveCurrentHostBundleID(for controller: UIInputViewController) -> String? {
    #if OPENLESS_APPSTORE
    return nil
    #else
    harvestArbiterStateIfAvailable()
    guard let hostPID = hostProcessIdentifier(of: controller) else { return nil }
    guard let bundleID = pidToBundleID[hostPID] else { return nil }
    return validatedBundleID(bundleID)
    #endif
  }

  static func clearCache() {
    #if !OPENLESS_APPSTORE
    pidToBundleID.removeAll()
    #endif
  }

  #if !OPENLESS_APPSTORE
  private static var pidToBundleID: [Int: String] = [:]

  private static let arbiterClassNames = [
    "_UIKeyboardArbiterClientInputDestination",
    "_UIKeyboardArbiterClient",
  ]

  private static func validatedBundleID(_ raw: String?) -> String? {
    guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines),
      !trimmed.isEmpty,
      trimmed.count <= 160,
      trimmed.contains(".")
    else { return nil }
    let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-_")
    guard trimmed.unicodeScalars.allSatisfy({ allowed.contains($0) }) else { return nil }
    return trimmed
  }

  private static func harvestArbiterStateIfAvailable() {
    guard let state = currentClientState() else { return }
    let pid = (safeValue(forKey: "processIdentifier", on: state) as? NSNumber)?.intValue
    let bundle = safeValue(forKey: "sourceBundleIdentifier", on: state) as? String
    if let pid, pid > 0, let bundle = validatedBundleID(bundle) {
      if pidToBundleID.count >= 64 {
        pidToBundleID.removeAll(keepingCapacity: true)
      }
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
  #endif
}
