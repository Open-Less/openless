import Foundation
import OpenLessDomain

public struct LocalAppRepository: AppRepository {
    private let defaults: UserDefaults
    private let key = "OpenLess.AppSnapshot.v1"

    public init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    public func load() -> AppSnapshot? {
        guard let data = defaults.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(AppSnapshot.self, from: data)
    }

    public func save(_ snapshot: AppSnapshot) throws {
        defaults.set(try JSONEncoder().encode(snapshot), forKey: key)
    }
}
