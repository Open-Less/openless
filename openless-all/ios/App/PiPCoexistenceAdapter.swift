// Third-party source attribution is bundled in Resources/Licenses.
// Adapted from Yoroin/GlobalRefresh-PiP (PiPCoexistenceExperiment.swift).
import Foundation
#if !OPENLESS_APPSTORE
import ObjectiveC
#endif
#if os(iOS)
import AVKit
#endif

/// Private compatibility seam. Every selector and ObjC type encoding is verified
/// before invocation; missing or changed runtime contracts gracefully fall back
/// to unmodified AVKit behavior.
/// In `OPENLESS_APPSTORE` builds, all private ObjC runtime hooks are compiled out
/// and replaced with pure public-API AVKit no-ops.
#if OPENLESS_APPSTORE
nonisolated enum PiPHiddenControls {
  static let proxyHiddenStyle = 5
  #if os(iOS)
  static func makeNativeController(source: AVPictureInPictureController.ContentSource) -> (controller: AVPictureInPictureController, hiddenControlsApplied: Bool) {
    (AVPictureInPictureController(contentSource: source), false)
  }
  static func makeController(source: AVPictureInPictureController.ContentSource) -> AVPictureInPictureController? { nil }
  #endif
  static func maintainHidden(adapter: NSObject) -> Bool { false }
  static func clear(adapter: NSObject) {}
}

nonisolated final class PiPCoexistenceAdapter: @unchecked Sendable {
  static let transitionDelay: TimeInterval = 1.0
  private(set) var submitted = false
  var diagnosticReport: String { "appstore-public-only" }

  #if os(iOS)
  @discardableResult
  static func setControlsStyleIfSupported(_ style: Int, on controller: AVPictureInPictureController) -> Bool { false }
  static func controlsStyle(of controller: AVPictureInPictureController) -> Int? { nil }

  @MainActor
  func schedulePostStartCoexistence(
    controller: AVPictureInPictureController,
    isStillActive: @escaping @Sendable () -> Bool,
    onApplied: (@Sendable () -> Void)? = nil
  ) {}

  @MainActor
  @discardableResult
  func maintainControlsHidden(controller: AVPictureInPictureController, resubmitAfterTransition: Bool = false) -> Bool { false }
  #endif

  func prepare(adapter candidate: NSObject, obtainProxy: () -> NSObject?) -> Bool { false }
  func scheduleTransition(delay: TimeInterval = transitionDelay, isStillActive: @escaping @Sendable () -> Bool) {}
  func restore() {}
}
#else
nonisolated enum PiPRuntime {
  static func method(_ type: AnyClass, _ name: String, result: String, arguments: [String] = []) -> Method? {
    guard let method = class_getInstanceMethod(type, NSSelectorFromString(name)),
      method_getNumberOfArguments(method) == arguments.count + 2 else { return nil }
    let returnType = method_copyReturnType(method)
    defer { free(returnType) }
    guard String(cString: returnType) == result else { return nil }
    for (index, expected) in arguments.enumerated() {
      guard let encoding = method_copyArgumentType(method, UInt32(index + 2)) else { return nil }
      let actual = String(cString: encoding)
      free(encoding)
      guard actual == expected else { return nil }
    }
    return method
  }

  static func object(_ owner: NSObject, _ name: String) -> NSObject? {
    typealias Getter = @convention(c) (AnyObject, Selector) -> Unmanaged<AnyObject>?
    guard let type = object_getClass(owner), let method = method(type, name, result: "@") else { return nil }
    return unsafeBitCast(method_getImplementation(method), to: Getter.self)(owner, NSSelectorFromString(name))?
      .takeUnretainedValue() as? NSObject
  }

  static func contentType(_ proxy: NSObject) -> Int? {
    typealias Getter = @convention(c) (AnyObject, Selector) -> Int
    guard let state = object(proxy, "playbackState"), let type = object_getClass(state),
      let getter = method(type, "contentType", result: "q") else { return nil }
    return unsafeBitCast(method_getImplementation(getter), to: Getter.self)(state, NSSelectorFromString("contentType"))
  }
}

/// Scoped `_proxyControlsStyle = 5` policy matching GlobalRefresh-PiP's
/// `PiPHiddenReferenceControls`. Overrides only the target adapter during
/// synchronous construction (cleared immediately after) and optionally after
/// PiP has started via `maintainHidden(adapter:)`.
nonisolated enum PiPHiddenControls {
  static let proxyHiddenStyle = 5
  private final class Construction { var adapter: NSObject? }
  nonisolated(unsafe) private static var associationKey: UInt8 = 0
  nonisolated(unsafe) private static var construction: Construction?
  nonisolated(unsafe) private static var installed: Set<ObjectIdentifier> = []
  private typealias Getter = @convention(c) (AnyObject, Selector) -> Int

  #if os(iOS)
  static func makeNativeController(source: AVPictureInPictureController.ContentSource) -> (controller: AVPictureInPictureController, hiddenControlsApplied: Bool) {
    let major = ProcessInfo.processInfo.operatingSystemVersion.majorVersion
    if (16...27).contains(major), let styled = makeController(source: source) {
      return (styled, true)
    }
    return (AVPictureInPictureController(contentSource: source), false)
  }

  static func makeController(source: AVPictureInPictureController.ContentSource) -> AVPictureInPictureController? {
    guard let adapterClass = NSClassFromString("AVPictureInPicturePlatformAdapter") else { return nil }
    return withPolicy(adapterClass: adapterClass, make: { AVPictureInPictureController(contentSource: source) }, adapter: {
      guard let cls = object_getClass($0), let ivar = class_getInstanceVariable(cls, "_platformAdapter"),
        let encoding = ivar_getTypeEncoding(ivar), encoding.pointee == 64 else { return nil }
      return object_getIvar($0, ivar) as? NSObject
    })
  }
  #endif

  static func withPolicy<T>(adapterClass: AnyClass, make: () -> T, adapter: (T) -> NSObject?) -> T? {
    guard Thread.isMainThread, construction == nil, install(adapterClass) else { return nil }
    let context = Construction()
    construction = context
    defer { construction = nil }
    let value = make()
    guard let captured = context.adapter, captured === adapter(value) else {
      if let captured = context.adapter { clear(adapter: captured) }
      return nil
    }
    clear(adapter: captured)
    return value
  }

  static func maintainHidden(adapter: NSObject) -> Bool {
    guard Thread.isMainThread, let adapterClass = object_getClass(adapter), install(adapterClass) else { return false }
    objc_setAssociatedObject(adapter, &associationKey, NSNumber(value: true), .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return true
  }

  static func clear(adapter: NSObject) {
    objc_setAssociatedObject(adapter, &associationKey, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  private static func install(_ type: AnyClass) -> Bool {
    let key = ObjectIdentifier(type)
    if installed.contains(key) { return true }
    let selector = NSSelectorFromString("_proxyControlsStyle")
    guard let method = PiPRuntime.method(type, "_proxyControlsStyle", result: "q"),
      let encoding = method_getTypeEncoding(method) else { return false }
    let original = unsafeBitCast(method_getImplementation(method), to: Getter.self)
    let block: @convention(block) (AnyObject) -> Int = { object in
      guard let target = object as? NSObject else { return original(object, selector) }
      if objc_getAssociatedObject(target, &associationKey) != nil { return proxyHiddenStyle }
      if Thread.isMainThread, let context = construction {
        if context.adapter == nil {
          context.adapter = target
          objc_setAssociatedObject(target, &associationKey, NSNumber(value: true), .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        }
        if context.adapter === target { return proxyHiddenStyle }
      }
      return original(object, selector)
    }
    let replacement = imp_implementationWithBlock(block)
    if !class_addMethod(type, selector, replacement, encoding) { method_setImplementation(method, replacement) }
    installed.insert(key)
    return true
  }
}

/// GlobalRefresh-PiP native post-start coexistence & controls-hiding adapter.
/// Leaves AVPictureInPictureController completely native until `didStart`, then
/// runs bounded post-start preparation (<=3 retries), bounded checks (<=4 over 9s),
/// and bounded `4 -> 6` updater submissions (<=3 attempts) without ever restarting
/// PiP or creating permanent repair loops.
nonisolated final class PiPCoexistenceAdapter: @unchecked Sendable {
  private final class Configuration: NSObject, @unchecked Sendable {
    weak var proxy: NSObject?
    var obtainingProxy = false
    private let lock = NSLock()
    private var requestedType: Int
    init(initialType: Int = 4) {
      self.requestedType = initialType
    }
    var contentType: Int {
      get { lock.lock(); defer { lock.unlock() }; return requestedType }
      set { lock.lock(); requestedType = newValue; lock.unlock() }
    }
  }

  nonisolated(unsafe) private static var associationKey: UInt8 = 0
  nonisolated(unsafe) private static var providers: [String: IMP] = [:]
  private typealias Getter = @convention(c) (AnyObject, Selector) -> Int
  private typealias Setter = @convention(c) (AnyObject, Selector, Int) -> Void
  private typealias ControlsSetter = @convention(c) (AnyObject, Selector, Int, Bool, AnyObject?) -> Void
  private typealias Mutation = @convention(block) (AnyObject) -> Void
  private typealias Updater = @convention(c) (AnyObject, Selector, Mutation) -> Void
  private typealias Responds = @convention(c) (AnyObject, Selector, Selector) -> Bool

  static let transitionDelay: TimeInterval = 1.0

  private weak var adapter: NSObject?
  private weak var proxy: NSObject?
  private weak var maintainedControlsAdapter: NSObject?
  #if os(iOS)
  private weak var postStartController: AVPictureInPictureController?
  #endif
  private var configuration: Configuration?
  private var originalContentType: Int?
  private var generation: UUID?
  private var scheduled = false
  private(set) var submitted = false
  private var preparationAttempts = 0
  private var checkCount = 0
  private var updaterAttempts = 0
  private var workItems: [DispatchWorkItem] = []

  var diagnosticReport: String {
    "provider=\(configuration != nil) localType=\(proxy.flatMap(PiPRuntime.contentType).map(String.init) ?? "unknown") "
      + "transitionScheduled=\(scheduled) transitionSubmitted=\(submitted) "
      + "prep=\(preparationAttempts)/3 checks=\(checkCount)/4 attempts=\(updaterAttempts)/3"
  }

  #if os(iOS)
  @discardableResult
  static func setControlsStyleIfSupported(_ style: Int, on controller: AVPictureInPictureController) -> Bool {
    let selector = NSSelectorFromString("setControlsStyle:")
    guard let type = object_getClass(controller),
      let setter = PiPRuntime.method(type, "setControlsStyle:", result: "v", arguments: ["q"]) else { return false }
    unsafeBitCast(method_getImplementation(setter), to: Setter.self)(controller, selector, style)
    return true
  }

  static func controlsStyle(of controller: AVPictureInPictureController) -> Int? {
    let selector = NSSelectorFromString("controlsStyle")
    guard let type = object_getClass(controller),
      let getter = PiPRuntime.method(type, "controlsStyle", result: "q") else { return nil }
    return unsafeBitCast(method_getImplementation(getter), to: Getter.self)(controller, selector)
  }

  /// Post-start native coexistence flow (GlobalRefresh-PiP `schedulePostStartUpdateIfRequested`
  /// with `useNativePostStart = true`). Never called before `didStart`.
  @MainActor
  func schedulePostStartCoexistence(
    controller: AVPictureInPictureController,
    isStillActive: @escaping @Sendable () -> Bool,
    onApplied: (@Sendable () -> Void)? = nil
  ) {
    guard controller.isPictureInPictureActive,
      (15...27).contains(ProcessInfo.processInfo.operatingSystemVersion.majorVersion),
      controller.contentSource?.sampleBufferDisplayLayer == nil else { return }
    guard !scheduled else { return }
    cancelWorkItems()
    if adapter != nil { restore() }
    let token = UUID()
    generation = token
    postStartController = controller
    preparationAttempts = 0
    checkCount = 0
    updaterAttempts = 0
    let deadline = ProcessInfo.processInfo.systemUptime + 9.0
    prepareNativePostStart(token: token, deadline: deadline, isStillActive: isStillActive, onApplied: onApplied)
  }

  @MainActor
  private func prepareNativePostStart(
    token: UUID,
    deadline: TimeInterval,
    isStillActive: @escaping @Sendable () -> Bool,
    onApplied: (@Sendable () -> Void)?
  ) {
    guard generation == token, let controller = postStartController, controller.isPictureInPictureActive,
      isStillActive(), preparationAttempts < 3,
      ProcessInfo.processInfo.systemUptime < deadline else { return }
    preparationAttempts += 1
    if installAfterNativeStart(controller: controller, token: token) {
      scheduleBoundedPostStartChecks(token: token, deadline: deadline, isStillActive: isStillActive, onApplied: onApplied)
    } else if preparationAttempts < 3 {
      let delay = preparationAttempts == 1 ? 0.5 : 1.0
      let item = DispatchWorkItem { [weak self] in
        MainActor.assumeIsolated {
          self?.prepareNativePostStart(token: token, deadline: deadline, isStillActive: isStillActive, onApplied: onApplied)
        }
      }
      workItems.append(item)
      DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: item)
    }
  }

  @MainActor
  private func installAfterNativeStart(controller: AVPictureInPictureController, token: UUID) -> Bool {
    guard Thread.isMainThread,
      let candidate = PiPRuntime.object(controller, "platformAdapter"),
      let candidateProxy = PiPRuntime.object(candidate, "pegasusProxy"),
      let expected = NSClassFromString("PGPictureInPictureProxy"),
      candidateProxy.isKind(of: expected),
      let proxyType = object_getClass(candidateProxy),
      PiPRuntime.method(proxyType, "updatePlaybackStateUsingBlock:", result: "v", arguments: ["@?"]) != nil,
      let state = PiPRuntime.object(candidateProxy, "playbackState"),
      let stateType = object_getClass(state),
      PiPRuntime.method(stateType, "setContentType:", result: "v", arguments: ["q"]) != nil,
      PiPRuntime.object(candidateProxy, "delegate") === candidate,
      let previousType = PiPRuntime.contentType(candidateProxy),
      previousType == 3 || previousType == 4 || previousType == 6,
      let adapterType = object_getClass(candidate),
      Self.installProvider(adapterType) else { return false }

    let config = Configuration(initialType: previousType)
    config.proxy = candidateProxy
    objc_setAssociatedObject(candidate, &Self.associationKey, config, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    adapter = candidate
    proxy = candidateProxy
    configuration = config
    originalContentType = previousType
    generation = token
    return true
  }

  private func scheduleBoundedPostStartChecks(
    token: UUID,
    deadline: TimeInterval,
    isStillActive: @escaping @Sendable () -> Bool,
    onApplied: (@Sendable () -> Void)?
  ) {
    guard Thread.isMainThread, generation == token, !scheduled else { return }
    scheduled = true
    for offset in [0.0, 1.5, 4.0, 7.0] {
      let interval = Self.transitionDelay + offset
      guard ProcessInfo.processInfo.systemUptime + interval < deadline else { continue }
      let item = DispatchWorkItem { [weak self] in
        guard let self, self.generation == token, ProcessInfo.processInfo.systemUptime <= deadline else { return }
        self.checkCount += 1
        guard isStillActive() else { return }
        let current = self.proxy.flatMap(PiPRuntime.contentType)
        if current == 6 {
          self.submitted = true
          return
        }
        guard self.updaterAttempts < 3, let type = current, type == 3 || type == 4 else { return }
        self.updaterAttempts += 1
        self.submit(token: token, isStillActive: isStillActive, onApplied: onApplied)
      }
      workItems.append(item)
      DispatchQueue.main.asyncAfter(deadline: .now() + interval, execute: item)
    }
  }

  @MainActor
  @discardableResult
  func maintainControlsHidden(controller: AVPictureInPictureController, resubmitAfterTransition: Bool = false) -> Bool {
    guard Thread.isMainThread,
      ProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 16,
      controller.isPictureInPictureActive else { return false }
    _ = Self.setControlsStyleIfSupported(2, on: controller)
    guard let candidate = PiPRuntime.object(controller, "platformAdapter"),
      let candidateProxy = PiPRuntime.object(candidate, "pegasusProxy"),
      PiPRuntime.object(candidateProxy, "delegate") === candidate,
      let proxyType = object_getClass(candidateProxy),
      let getter = PiPRuntime.method(proxyType, "controlsStyle", result: "q") else { return false }
    let setterSelector = NSSelectorFromString("setControlsStyle:animated:withCompletionHandler:")
    guard let setter = PiPRuntime.method(proxyType, "setControlsStyle:animated:withCompletionHandler:", result: "v", arguments: ["q", "B", "@?"])
      ?? PiPRuntime.method(proxyType, "setControlsStyle:animated:withCompletionHandler:", result: "v", arguments: ["q", "c", "@?"]) else {
      return false
    }
    if let previous = maintainedControlsAdapter, previous !== candidate {
      PiPHiddenControls.clear(adapter: previous)
    }
    guard PiPHiddenControls.maintainHidden(adapter: candidate) else { return false }
    maintainedControlsAdapter = candidate
    let getterIMP = unsafeBitCast(method_getImplementation(getter), to: Getter.self)
    let before = getterIMP(candidateProxy, NSSelectorFromString("controlsStyle"))
    let requested = PiPHiddenControls.proxyHiddenStyle
    if before != requested || resubmitAfterTransition {
      unsafeBitCast(method_getImplementation(setter), to: ControlsSetter.self)(candidateProxy, setterSelector, requested, false, nil)
      return getterIMP(candidateProxy, NSSelectorFromString("controlsStyle")) == requested
    }
    return true
  }
  #endif

  /// Deterministic test/unit seam: install scoped provider before lazy proxy lookup.
  func prepare(adapter candidate: NSObject, obtainProxy: () -> NSObject?) -> Bool {
    guard Thread.isMainThread, adapter == nil,
      objc_getAssociatedObject(candidate, &Self.associationKey) == nil,
      let type = object_getClass(candidate), Self.installProvider(type) else { return false }
    let config = Configuration(initialType: 4)
    objc_setAssociatedObject(candidate, &Self.associationKey, config, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    config.obtainingProxy = true
    let candidateProxy = obtainProxy()
    config.obtainingProxy = false
    guard let candidateProxy, config.proxy == nil || config.proxy === candidateProxy,
      let proxyType = object_getClass(candidateProxy),
      PiPRuntime.method(proxyType, "updatePlaybackStateUsingBlock:", result: "v", arguments: ["@?"]) != nil,
      let state = PiPRuntime.object(candidateProxy, "playbackState"), let stateType = object_getClass(state),
      PiPRuntime.method(stateType, "setContentType:", result: "v", arguments: ["q"]) != nil,
      PiPRuntime.object(candidateProxy, "delegate") === candidate,
      PiPRuntime.contentType(candidateProxy) == 4 else {
      objc_setAssociatedObject(candidate, &Self.associationKey, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
      return false
    }
    config.proxy = candidateProxy
    adapter = candidate
    proxy = candidateProxy
    configuration = config
    originalContentType = 4
    generation = UUID()
    return true
  }

  func scheduleTransition(delay: TimeInterval = transitionDelay, isStillActive: @escaping @Sendable () -> Bool) {
    guard Thread.isMainThread, let token = generation, !scheduled else { return }
    scheduled = true
    let item = DispatchWorkItem { [weak self] in
      guard let self, self.generation == token else { return }
      guard isStillActive() else { self.scheduled = false; return }
      self.submit(token: token, isStillActive: isStillActive, onApplied: nil)
    }
    workItems.append(item)
    DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: item)
  }

  private func submit(token: UUID, isStillActive: @escaping @Sendable () -> Bool, onApplied: (@Sendable () -> Void)?) {
    guard let adapter, let proxy, let config = configuration, generation == token, !submitted,
      let proxyType = object_getClass(proxy),
      let update = PiPRuntime.method(proxyType, "updatePlaybackStateUsingBlock:", result: "v", arguments: ["@?"]),
      let state = PiPRuntime.object(proxy, "playbackState"), let stateType = object_getClass(state),
      let setter = PiPRuntime.method(stateType, "setContentType:", result: "v", arguments: ["q"]) else { return }
    let set = unsafeBitCast(method_getImplementation(setter), to: Setter.self)
    let mutation: Mutation = { [weak self, weak adapter] currentState in
      guard Thread.isMainThread else { return }
      guard let self, self.generation == token else { return }
      guard isStillActive(), let adapter,
        (objc_getAssociatedObject(adapter, &Self.associationKey) as? Configuration) === config,
        object_getClass(currentState) === stateType else { self.scheduled = false; return }
      config.contentType = 6
      set(currentState, NSSelectorFromString("setContentType:"), 6)
      self.submitted = true
      if let onApplied {
        DispatchQueue.main.async { onApplied() }
      }
    }
    unsafeBitCast(method_getImplementation(update), to: Updater.self)(proxy, NSSelectorFromString("updatePlaybackStateUsingBlock:"), mutation)
  }

  private static func installProvider(_ type: AnyClass) -> Bool {
    let selector = NSSelectorFromString("pictureInPictureProxyContentType:")
    if let existing = class_getInstanceMethod(type, selector) {
      return providers.values.contains { $0 == method_getImplementation(existing) }
    }
    guard let responds = PiPRuntime.method(type, "respondsToSelector:", result: "B", arguments: [":"]),
      let encoding = method_getTypeEncoding(responds) else { return false }
    let original = unsafeBitCast(method_getImplementation(responds), to: Responds.self)
    let respondsBlock: @convention(block) (AnyObject, Selector) -> Bool = { object, queried in
      if queried == selector { return objc_getAssociatedObject(object, &associationKey) is Configuration }
      return original(object, NSSelectorFromString("respondsToSelector:"), queried)
    }
    let provider: @convention(block) (AnyObject, AnyObject?) -> Int = { object, queried in
      guard let config = objc_getAssociatedObject(object, &associationKey) as? Configuration else {
        return (queried as? NSObject).flatMap(PiPRuntime.contentType) ?? 4
      }
      if Thread.isMainThread, config.proxy == nil, config.obtainingProxy { config.proxy = queried as? NSObject }
      guard let proxy = config.proxy, queried === proxy else {
        return (queried as? NSObject).flatMap(PiPRuntime.contentType) ?? 4
      }
      return config.contentType
    }
    let providerIMP = imp_implementationWithBlock(provider)
    let respondsIMP = imp_implementationWithBlock(respondsBlock)
    guard class_addMethod(type, selector, providerIMP, "q@:@") else {
      imp_removeBlock(providerIMP); imp_removeBlock(respondsIMP); return false
    }
    class_replaceMethod(type, NSSelectorFromString("respondsToSelector:"), respondsIMP, encoding)
    providers[NSStringFromClass(type)] = providerIMP
    return true
  }

  private func cancelWorkItems() {
    for item in workItems { item.cancel() }
    workItems.removeAll()
  }

  /// Remove instance policy; class wrappers remain dormant and forward native behavior.
  func restore() {
    cancelWorkItems()
    if let maintainedControlsAdapter {
      PiPHiddenControls.clear(adapter: maintainedControlsAdapter)
      self.maintainedControlsAdapter = nil
    }
    generation = nil
    scheduled = false
    submitted = false
    preparationAttempts = 0
    checkCount = 0
    updaterAttempts = 0
    if let adapter { objc_setAssociatedObject(adapter, &Self.associationKey, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }
    if let proxy, let previous = originalContentType, PiPRuntime.contentType(proxy) == 6,
      let state = PiPRuntime.object(proxy, "playbackState"), let type = object_getClass(state),
      let setter = PiPRuntime.method(type, "setContentType:", result: "v", arguments: ["q"]) {
      unsafeBitCast(method_getImplementation(setter), to: Setter.self)(state, NSSelectorFromString("setContentType:"), previous)
    }
    adapter = nil
    proxy = nil
    #if os(iOS)
    postStartController = nil
    #endif
    configuration = nil
    originalContentType = nil
  }

  deinit { restore() }
}
#endif
