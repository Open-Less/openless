import CoreFoundation
import Dispatch
import Foundation

public enum DarwinNotificationChannel: String, CaseIterable, Sendable {
  case voiceCommand = "voice.command"
  case hostStatus = "voice.hostStatus"
  case keyboardStatus = "keyboard.status"
  case insertionReady = "voice.insertionReady"
  case capabilitiesChanged = "voice.capabilitiesChanged"
  case vocabularyChanged = "vocabulary.changed"
  case preferencesChanged = "preferences.changed"
  case hostPing = "host.ping"
  case hostPong = "host.pong"

  public func notificationName(appGroupIdentifier: String) -> String {
    "\(appGroupIdentifier).\(rawValue)"
  }
}

/// Cancellation handle returned by `DarwinNotificationCenter.observe(...)`.
/// Automatically unregisters on `deinit` or explicit `cancel()`.
public final class DarwinNotificationToken: @unchecked Sendable {
  private let lock = NSLock()
  private var cancelBlock: (@Sendable () -> Void)?

  init(cancel: @escaping @Sendable () -> Void) {
    self.cancelBlock = cancel
  }

  public func cancel() {
    lock.lock()
    let block = cancelBlock
    cancelBlock = nil
    lock.unlock()
    block?()
  }

  deinit {
    cancel()
  }
}

/// Cross-process Darwin notification wrapper built on `CFNotificationCenterGetDarwinNotifyCenter()`.
/// Uses a process-wide lock-protected observer table so no raw Swift object pointer ever dangles
/// across C callback boundaries.
public final class DarwinNotificationCenter: @unchecked Sendable {
  public static let shared = DarwinNotificationCenter()

  private struct Registration {
    let queue: DispatchQueue
    let handler: @Sendable () -> Void
  }

  private let lock = NSLock()
  private var registrations: [String: [UUID: Registration]] = [:]

  public init() {}

  public func post(_ channel: DarwinNotificationChannel, appGroupIdentifier: String) {
    post(name: channel.notificationName(appGroupIdentifier: appGroupIdentifier))
  }

  public func post(name: String) {
    let center = CFNotificationCenterGetDarwinNotifyCenter()
    CFNotificationCenterPostNotification(center, CFNotificationName(name as CFString), nil, nil, true)
  }

  public func observe(
    _ channel: DarwinNotificationChannel,
    appGroupIdentifier: String,
    queue: DispatchQueue = .main,
    handler: @escaping @Sendable () -> Void
  ) -> DarwinNotificationToken {
    observe(
      name: channel.notificationName(appGroupIdentifier: appGroupIdentifier),
      queue: queue,
      handler: handler
    )
  }

  public func observe(
    name: String,
    queue: DispatchQueue = .main,
    handler: @escaping @Sendable () -> Void
  ) -> DarwinNotificationToken {
    let tokenID = UUID()
    let shouldRegisterCF: Bool

    lock.lock()
    var bucket = registrations[name] ?? [:]
    shouldRegisterCF = bucket.isEmpty
    bucket[tokenID] = Registration(queue: queue, handler: handler)
    registrations[name] = bucket
    lock.unlock()

    if shouldRegisterCF {
      let center = CFNotificationCenterGetDarwinNotifyCenter()
      let observerPtr = Unmanaged.passUnretained(self).toOpaque()
      CFNotificationCenterAddObserver(
        center,
        observerPtr,
        darwinNotificationCallback,
        name as CFString,
        nil,
        .deliverImmediately
      )
    }

    return DarwinNotificationToken { [weak self] in
      self?.remove(name: name, tokenID: tokenID)
    }
  }

  private func remove(name: String, tokenID: UUID) {
    let shouldUnregisterCF: Bool

    lock.lock()
    if var bucket = registrations[name] {
      bucket[tokenID] = nil
      if bucket.isEmpty {
        registrations[name] = nil
        shouldUnregisterCF = true
      } else {
        registrations[name] = bucket
        shouldUnregisterCF = false
      }
    } else {
      shouldUnregisterCF = false
    }
    lock.unlock()

    if shouldUnregisterCF {
      let center = CFNotificationCenterGetDarwinNotifyCenter()
      let observerPtr = Unmanaged.passUnretained(self).toOpaque()
      CFNotificationCenterRemoveObserver(center, observerPtr, CFNotificationName(name as CFString), nil)
    }
  }

  fileprivate func dispatch(name: String) {
    lock.lock()
    let targets = registrations[name].map { Array($0.values) } ?? []
    lock.unlock()

    for target in targets {
      target.queue.async {
        target.handler()
      }
    }
  }
}

private func darwinNotificationCallback(
  _ center: CFNotificationCenter?,
  _ observer: UnsafeMutableRawPointer?,
  _ name: CFNotificationName?,
  _ object: UnsafeRawPointer?,
  _ userInfo: CFDictionary?
) {
  guard let observer, let name else { return }
  let instance = Unmanaged<DarwinNotificationCenter>.fromOpaque(observer).takeUnretainedValue()
  instance.dispatch(name: name.rawValue as String)
}
