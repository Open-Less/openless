import Foundation
import OpenLessDomain

@MainActor public struct CoreEncryptedAccount: EncryptedAccountPort {
    private let send: @MainActor (String, [String: Any]) async throws -> Data

    public init(send: @escaping @MainActor (String, [String: Any]) async throws -> Data) { self.send = send }

    public func request(_ action: EncryptedAccountAction) async throws -> Data {
        switch action {
        case .identity: try await send("getAuthStatus", [:])
        case .state: try await send("getSyncStatus", [:])
        case .beginSignIn: try await send("startGithubDeviceFlow", [:])
        case .poll(let id): try await send("pollGithubDeviceFlow", ["deviceCode": id])
        case .signOut: try await send("signOutGithub", [:])
        case .enable(let password): try await send("enableEncryptedSync", ["password": password])
        case .unlock(let password): try await send("unlockEncryptedSync", ["password": password])
        case .lock: try await send("lockEncryptedSync", [:])
        case .synchronize:
            try await send("syncNow", [:])
        }
    }
}
