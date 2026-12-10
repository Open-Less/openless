import Foundation
import Observation
import OpenLessDomain

@MainActor @Observable public final class AccountSyncUseCase {
    public private(set) var login: String?
    public private(set) var challenge: DeviceCodeChallenge?
    public private(set) var status: EncryptedAccountStatus?
    public private(set) var busy = false
    public private(set) var error: String?

    private let service: (any EncryptedAccountPort)?
    private var polling: Task<Void, Never>?

    public init(service: (any EncryptedAccountPort)? = nil) { self.service = service }

    public func refresh() async {
        await perform { service in
            struct Identity: Decodable { let login: String? }
            let identity = try await service.request(.identity)
            login = try JSONDecoder().decode(Identity.self, from: identity).login
            let data = try await service.request(.state)
            status = try JSONDecoder().decode(EncryptedAccountStatus.self, from: data)
        }
    }

    public func signIn() async {
        await perform { service in
            let data = try await service.request(.beginSignIn)
            let code = try JSONDecoder().decode(DeviceCodeChallenge.self, from: data)
            guard code.verificationUri.scheme == "https", code.verificationUri.host == "github.com",
                  code.expiresInSecs > 0 else { throw URLError(.badServerResponse) }
            challenge = code
            poll(code, using: service)
        }
    }

    public func cancelSignIn() {
        polling?.cancel()
        polling = nil
        challenge = nil
    }

    public func signOut() async {
        cancelSignIn()
        await perform { service in
            _ = try await service.request(.signOut)
            login = nil
            status = nil
        }
    }

    public func change(_ action: EncryptedAccountAction) async {
        await perform { service in
            let data = try await service.request(action)
            status = try JSONDecoder().decode(EncryptedAccountStatus.self, from: data)
        }
    }

    private func poll(_ code: DeviceCodeChallenge, using service: any EncryptedAccountPort) {
        polling?.cancel()
        polling = Task { [weak self] in
            struct Response: Decodable { let status: String; let login: String?; let error: String? }
            var interval = max(5, min(code.intervalSecs, 60))
            let deadline = Date().addingTimeInterval(TimeInterval(min(1800, code.expiresInSecs)))
            do {
                while Date() < deadline {
                    try await Task.sleep(for: .seconds(interval))
                    let data = try await service.request(.poll(code.deviceCode))
                    try Task.checkCancellation()
                    let reply = try JSONDecoder().decode(Response.self, from: data)
                    switch reply.status {
                    case "authorized": self?.login = reply.login; self?.cancelSignIn(); return
                    case "slow_down": interval = min(60, interval + 5)
                    case "pending": break
                    default: self?.error = reply.error ?? "GitHub 登录失败"; self?.cancelSignIn(); return
                    }
                }
                self?.error = "GitHub 登录已超时"
                self?.cancelSignIn()
            } catch is CancellationError {
                return
            } catch {
                self?.error = error.localizedDescription
                self?.cancelSignIn()
            }
        }
    }

    private func perform(_ action: @MainActor (any EncryptedAccountPort) async throws -> Void) async {
        guard !busy, let service else { return }
        busy = true
        error = nil
        defer { busy = false }
        do { try await action(service) }
        catch is CancellationError { return }
        catch { self.error = error.localizedDescription }
    }
}
