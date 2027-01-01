import Foundation

// Named suites can create a host plist even after removePersistentDomain.
nonisolated final class MemoryDefaults: UserDefaults {
  private var values: [String: Any] = [:]

  override func set(_ value: Any?, forKey key: String) {
    values[key] = value
  }

  override func set(_ value: Bool, forKey key: String) {
    values[key] = value
  }

  override func removeObject(forKey key: String) {
    values.removeValue(forKey: key)
  }

  override func object(forKey key: String) -> Any? { values[key] }
  override func string(forKey key: String) -> String? { values[key] as? String }
  override func bool(forKey key: String) -> Bool { values[key] as? Bool ?? false }
}
