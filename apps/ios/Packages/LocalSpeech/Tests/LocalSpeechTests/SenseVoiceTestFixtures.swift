import Foundation
import Testing
@testable import LocalSpeech

// MARK: - Shared Concurrency & State Primitives

final class LockedBox<Value>: @unchecked Sendable {
  private let lock = NSLock()
  private var storage: Value

  init(_ initial: Value) {
    self.storage = initial
  }

  var value: Value {
    get {
      lock.lock()
      defer { lock.unlock() }
      return storage
    }
    set {
      lock.lock()
      storage = newValue
      lock.unlock()
    }
  }

  func withLock<R>(_ body: (inout Value) -> R) -> R {
    lock.lock()
    defer { lock.unlock() }
    return body(&storage)
  }
}

extension LockedBox where Value == Int {
  @discardableResult
  func next() -> Int {
    withLock {
      $0 += 1
      return $0
    }
  }
}

final class BlockingGate: @unchecked Sendable {
  private let condition = NSCondition()
  private var isOpen = false

  func open() {
    condition.lock()
    isOpen = true
    condition.broadcast()
    condition.unlock()
  }

  func wait() {
    condition.lock()
    while !isOpen {
      condition.wait()
    }
    condition.unlock()
  }
}

final class AsyncSignal: @unchecked Sendable {
  private let lock = NSLock()
  private var signalled = false
  private var waiters: [CheckedContinuation<Void, Never>] = []

  func signal() {
    lock.lock()
    signalled = true
    let pending = waiters
    waiters.removeAll(keepingCapacity: false)
    lock.unlock()
    for waiter in pending {
      waiter.resume()
    }
  }

  func wait() async {
    await withCheckedContinuation { continuation in
      lock.lock()
      if signalled {
        lock.unlock()
        continuation.resume()
        return
      }
      waiters.append(continuation)
      lock.unlock()
    }
  }
}

final class WeakBox<Object: AnyObject>: @unchecked Sendable {
  private let lock = NSLock()
  private weak var storage: Object?

  func set(_ object: Object) {
    lock.lock()
    storage = object
    lock.unlock()
  }

  var isAlive: Bool {
    lock.lock()
    defer { lock.unlock() }
    return storage != nil
  }
}

private final class AutoreleaseProbe: NSObject {}

final class WeakProbeBox: @unchecked Sendable {
  private struct Entry {
    weak var object: AnyObject?
  }

  private let lock = NSLock()
  private var entries: [Entry] = []

  func emitAutoreleased() {
    let probe = AutoreleaseProbe()
    lock.lock()
    entries.append(Entry(object: probe))
    lock.unlock()
    _ = Unmanaged.passRetained(probe).autorelease()
  }

  var count: Int {
    lock.lock()
    defer { lock.unlock() }
    return entries.count
  }

  var allReleased: Bool {
    lock.lock()
    defer { lock.unlock() }
    return entries.allSatisfy { $0.object == nil }
  }
}

final class ConcurrencyTracker: @unchecked Sendable {
  private let lock = NSLock()
  private var current = 0
  private var peak = 0

  func enter() {
    lock.lock()
    current += 1
    if current > peak { peak = current }
    lock.unlock()
  }

  func leave() {
    lock.lock()
    current = max(0, current - 1)
    lock.unlock()
  }

  var liveCount: Int {
    lock.lock()
    defer { lock.unlock() }
    return current
  }

  var maxConcurrent: Int {
    lock.lock()
    defer { lock.unlock() }
    return peak
  }
}

// MARK: - Backend Stubs

final class StubONNXBackend: SenseVoiceONNXHandle, @unchecked Sendable {
  let language: String
  private let tracker: ConcurrencyTracker?
  private let handler: @Sendable (Data, LocalSpeechCancellation) throws -> String

  init(
    language: String,
    tracker: ConcurrencyTracker? = nil,
    handler: @escaping @Sendable (Data, LocalSpeechCancellation) throws -> String
  ) {
    self.language = language
    self.tracker = tracker
    self.handler = handler
    tracker?.enter()
  }

  deinit {
    tracker?.leave()
  }

  func decode(pcmData: Data, cancellation: LocalSpeechCancellation) throws -> String {
    try handler(pcmData, cancellation)
  }
}

#if canImport(CoreML)
final class StubCoreMLBackend: SenseVoiceCoreMLHandle, @unchecked Sendable {
  private let handler: @Sendable (Data, String, LocalSpeechCancellation) throws -> String

  init(handler: @escaping @Sendable (Data, String, LocalSpeechCancellation) throws -> String) {
    self.handler = handler
  }

  func decode(pcmData: Data, language: String, cancellation: LocalSpeechCancellation) throws -> String {
    try handler(pcmData, language, cancellation)
  }
}

var supportsCoreMLTests: Bool {
  if #available(iOS 17.0, macOS 14.0, *) { return true }
  return false
}

func makeDummyCoreMLDirectory() throws -> URL {
  let fm = FileManager.default
  let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
  let preprocessor = root.appendingPathComponent("SenseVoicePreprocessor.mlmodelc", isDirectory: true)
  let weights = root.appendingPathComponent("SenseVoiceSmall_int8.mlmodelc/weights", isDirectory: true)
  try fm.createDirectory(at: preprocessor, withIntermediateDirectories: true)
  try fm.createDirectory(at: weights, withIntermediateDirectories: true)
  try Data().write(to: root.appendingPathComponent("vocab.json"))
  try Data().write(to: weights.appendingPathComponent("weight.bin"))
  return root
}
#endif

// MARK: - Directory, PCM & Wait Helpers

func makeDummyONNXDirectory() throws -> URL {
  let fm = FileManager.default
  let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
  try fm.createDirectory(at: root, withIntermediateDirectories: true)
  let modelURL = root.appendingPathComponent(SenseVoiceRuntime.modelFilename)
  try Data().write(to: modelURL)
  let handle = try FileHandle(forWritingTo: modelURL)
  defer { try? handle.close() }
  try handle.truncate(atOffset: 2_000_000)
  try Data("tok\n".utf8).write(to: root.appendingPathComponent(SenseVoiceRuntime.tokensFilename))
  return root
}

func makePCM16(sampleCount: Int, amplitude: Int16) -> Data {
  var data = Data(count: sampleCount * 2)
  let le = amplitude.littleEndian
  data.withUnsafeMutableBytes { raw in
    guard let base = raw.baseAddress else { return }
    for index in 0..<sampleCount {
      base.storeBytes(of: le, toByteOffset: index * 2, as: Int16.self)
    }
  }
  return data
}

func makeSpeechThenSilence(speechSamples: Int, silenceSamples: Int, amplitude: Int16 = 4_000) -> Data {
  var data = makePCM16(sampleCount: speechSamples, amplitude: amplitude)
  data.append(makePCM16(sampleCount: silenceSamples, amplitude: 0))
  return data
}

func waitUntil(
  timeout: Duration = .seconds(2),
  pollInterval: Duration = .milliseconds(10),
  _ predicate: @escaping @Sendable () async -> Bool
) async -> Bool {
  let clock = ContinuousClock()
  let deadline = clock.now.advanced(by: timeout)
  while clock.now < deadline {
    if await predicate() { return true }
    try? await Task.sleep(for: pollInterval)
  }
  return await predicate()
}
