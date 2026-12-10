import Foundation

public struct DeviceCodeChallenge: Decodable, Sendable {
    public let deviceCode: String
    public let userCode: String
    public let verificationUri: URL
    public let expiresInSecs: Int
    public let intervalSecs: Int
}

public struct EncryptedAccountStatus: Decodable, Sendable {
    public let enabled: Bool
    public let keyState: String
    public let syncState: String
    public let nextStep: String?
}

public enum EncryptedAccountAction: Sendable {
    case identity, state, beginSignIn, poll(String), signOut
    case enable(String), unlock(String), lock, synchronize
}

@MainActor public protocol EncryptedAccountPort {
    func request(_ action: EncryptedAccountAction) async throws -> Data
}
