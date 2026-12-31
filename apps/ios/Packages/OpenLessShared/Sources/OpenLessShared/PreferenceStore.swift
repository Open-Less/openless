import Foundation

/// Port for key-value preference persistence so domain and presentation types can
/// run against an in-memory store in tests instead of real `UserDefaults` suites.
public protocol PreferenceStore: Sendable {
  func object(forKey key: String) -> Any?
  func string(forKey key: String) -> String?
  func bool(forKey key: String) -> Bool
  func set(_ value: Any?, forKey key: String)
  func removeObject(forKey key: String)
}

/// `UserDefaults` already satisfies every requirement, including `Sendable`
/// (the SDK declares it `@unchecked Sendable`), so the conformance is empty.
extension UserDefaults: PreferenceStore {}

/// Thread-safe in-memory `PreferenceStore` mirroring `UserDefaults` semantics:
/// `set(nil, forKey:)` removes the key, `string` mirrors NSNumber-backed values
/// through `stringValue`, `bool` coerces numbers and returns `false` for any
/// other stored type, and `object` returns the stored value unchanged.
public final class MemoryPreferenceStore: PreferenceStore, @unchecked Sendable {
  private var storage: [String: Any] = [:]
  private let lock = NSLock()

  public init() {}

  public func object(forKey key: String) -> Any? {
    lock.lock()
    defer { lock.unlock() }
    return storage[key]
  }

  public func string(forKey key: String) -> String? {
    lock.lock()
    defer { lock.unlock() }
    let value = storage[key]
    if let string = value as? String { return string }
    return (value as? NSNumber)?.stringValue
  }

  public func bool(forKey key: String) -> Bool {
    lock.lock()
    defer { lock.unlock() }
    let value = storage[key]
    if let bool = value as? Bool { return bool }
    if let number = value as? NSNumber { return number.boolValue }
    return false
  }

  public func set(_ value: Any?, forKey key: String) {
    lock.lock()
    defer { lock.unlock() }
    // `UserDefaults.set(nil, forKey:)` removes the entry; mirror that exactly.
    if let value {
      storage[key] = value
    } else {
      storage.removeValue(forKey: key)
    }
  }

  public func removeObject(forKey key: String) {
    lock.lock()
    defer { lock.unlock() }
    storage.removeValue(forKey: key)
  }
}
