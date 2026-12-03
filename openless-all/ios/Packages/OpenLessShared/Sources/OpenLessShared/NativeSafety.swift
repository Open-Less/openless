import Foundation
import OpenLessNativeBridge

public enum DocumentIdentity {
    public static func read(from proxy: AnyObject?) -> UUID? {
        OLReadDocumentIdentifier(proxy)
    }
}

public enum CallbackBridge {
    public static func value<T: Sendable>(
        register: @Sendable (@escaping @Sendable (T) -> Void) -> Void
    ) async -> T {
        await withCheckedContinuation { continuation in
            let completion: @Sendable (T) -> Void = { value in
                continuation.resume(returning: value)
            }
            register(completion)
        }
    }
}
