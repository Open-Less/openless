import Foundation
import OpenLessDomain
import Security

public enum KeychainError: Error, Equatable, Sendable {
    case unexpectedStatus(OSStatus)
}

/// Secure Keychain store for API keys and E2EE sync credentials.
/// Never stores plaintext secrets in UserDefaults or AppSnapshot JSON.
public final class KeychainStore: ProviderCredentialStore, @unchecked Sendable {
    private let service: String
    private let accessGroup: String?

    public init(service: String = "app.openless.ios.secrets", accessGroup: String? = nil) {
        self.service = service
        self.accessGroup = accessGroup
    }

    // MARK: - ProviderCredentialStore

    public func apiKey(for providerID: String) -> String? {
        string(forAccount: "provider.\(providerID)")
    }

    public func setAPIKey(_ key: String?, for providerID: String) throws {
        try setString(key, forAccount: "provider.\(providerID)")
    }

    // MARK: - Sync Credentials

    public var syncToken: String? {
        get { string(forAccount: "sync.github.token") }
        set { try? setString(newValue, forAccount: "sync.github.token") }
    }

    public var syncPassphrase: String? {
        get { string(forAccount: "sync.e2ee.passphrase") }
        set { try? setString(newValue, forAccount: "sync.e2ee.passphrase") }
    }

    // MARK: - Generic String Operations

    public func string(forAccount account: String) -> String? {
        var query = baseQuery(account: account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        guard status == errSecSuccess, let data = result as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    public func setString(_ value: String?, forAccount account: String) throws {
        let trimmed = value?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if trimmed.isEmpty {
            let status = SecItemDelete(baseQuery(account: account) as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else {
                throw KeychainError.unexpectedStatus(status)
            }
            return
        }

        let data = Data(trimmed.utf8)
        var query = baseQuery(account: account)
        let update: [String: Any] = [kSecValueData as String: data]
        let updateStatus = SecItemUpdate(query as CFDictionary, update as CFDictionary)
        if updateStatus == errSecSuccess { return }
        if updateStatus != errSecItemNotFound {
            throw KeychainError.unexpectedStatus(updateStatus)
        }

        query[kSecValueData as String] = data
        query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let addStatus = SecItemAdd(query as CFDictionary, nil)
        guard addStatus == errSecSuccess else {
            throw KeychainError.unexpectedStatus(addStatus)
        }
    }

    private func baseQuery(account: String) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        if let accessGroup {
            query[kSecAttrAccessGroup as String] = accessGroup
        }
        return query
    }
}

/// Thread-safe in-memory credential store for unit tests and previews.
public final class InMemoryCredentialStore: ProviderCredentialStore, @unchecked Sendable {
    private let lock = NSLock()
    private var storage: [String: String] = [:]

    public init(initial: [String: String] = [:]) {
        self.storage = initial
    }

    public func apiKey(for providerID: String) -> String? {
        lock.lock()
        defer { lock.unlock() }
        return storage[providerID]
    }

    public func setAPIKey(_ key: String?, for providerID: String) throws {
        lock.lock()
        defer { lock.unlock() }
        let trimmed = key?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if trimmed.isEmpty {
            storage.removeValue(forKey: providerID)
        } else {
            storage[providerID] = trimmed
        }
    }

    public func allKeys() -> [String: String] {
        lock.lock()
        defer { lock.unlock() }
        return storage
    }
}
