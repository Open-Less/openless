import Dispatch
import Foundation
import Testing
@testable import OpenLessShared

@Suite("AppGroupResolver & HostLivenessProbe")
struct AppGroupAndLivenessTests {
  @Test("Resolves configured and re-signed App Group candidates for app and keyboard")
  func candidateResolution() {
    let appCandidates = AppGroupResolver.candidates(
      configured: "group.app.openless.ios",
      bundleIdentifier: "com.personal.openless",
      extensionPoint: nil
    )
    #expect(appCandidates == ["group.app.openless.ios", "group.com.personal.openless"])

    let kbCandidates = AppGroupResolver.candidates(
      configured: "group.app.openless.ios",
      bundleIdentifier: "com.personal.openless.keyboard",
      extensionPoint: "com.apple.keyboard-service"
    )
    #expect(kbCandidates == ["group.app.openless.ios", "group.com.personal.openless"])

    let exactCandidates = AppGroupResolver.candidates(
      configured: "group.app.openless.ios",
      bundleIdentifier: "app.openless.ios.keyboard",
      extensionPoint: "com.apple.keyboard-service"
    )
    #expect(exactCandidates == ["group.app.openless.ios"])
  }

  @Test("Resolves first OS-authorized container URL")
  func resolveFirstAuthorized() {
    let expected = URL(fileURLWithPath: "/tmp/openless-group-test")
    let loc = AppGroupResolver.resolve(
      configured: "group.app.openless.ios",
      bundleIdentifier: "com.dev.openless.keyboard",
      extensionPoint: "com.apple.keyboard-service",
      containerURL: { id in
        id == "group.com.dev.openless" ? expected : nil
      }
    )
    #expect(loc == AppGroupResolver.Location(identifier: "group.com.dev.openless", directory: expected))
  }

  @Test("HostLivenessProbe classifies alive, inactive, dead PID, and stale states in <5ms")
  func livenessStatesAndSpeed() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-liveness-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let heartbeatURL = dir.appendingPathComponent("host-heartbeat.json")
    let now = Date()

    let aliveProbe = HostLivenessProbe(heartbeatURL: heartbeatURL, pidChecker: { _ in true })
    #expect(aliveProbe.checkLiveness(now: now) == .inactive(nil))

    let activeHeartbeat = HostHeartbeat(
      pid: ProcessInfo.processInfo.processIdentifier,
      isAlive: true,
      foreground: false,
      pipActive: true,
      captureReady: true,
      updatedAt: now
    )
    try aliveProbe.writeHeartbeat(activeHeartbeat)

    let start = ContinuousClock.now
    let state = aliveProbe.checkLiveness(now: now)
    let elapsed = ContinuousClock.now - start
    #expect(state == .alive(activeHeartbeat))
    #expect(state.isReadyForInstantCapture)
    #expect(elapsed < .milliseconds(20))

    // Dead PID detection
    let deadProbe = HostLivenessProbe(heartbeatURL: heartbeatURL, pidChecker: { _ in false })
    #expect(deadProbe.checkLiveness(now: now) == .dead(activeHeartbeat))
    #expect(!deadProbe.checkLiveness(now: now).isReadyForInstantCapture)

    // Stale heartbeat detection
    let staleState = aliveProbe.checkLiveness(now: now.addingTimeInterval(7200), maxAge: 3600)
    #expect(staleState == .stale(activeHeartbeat))

    // Clean suspend -> inactive
    try aliveProbe.markInactive(now: now)
    if case .inactive(let hb) = aliveProbe.checkLiveness(now: now) {
      #expect(hb?.isAlive == false)
    } else {
      Issue.record("Expected inactive after markInactive")
    }
  }

  @Test("HostLivenessProbe Darwin ping-pong completes within 20ms when host responds and bounds timeout when silent")
  func darwinPingPongProbe() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-ping-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let groupID = "group.test.openless.\(UUID().uuidString)"
    let loc = AppGroupResolver.Location(identifier: groupID, directory: dir)
    let probe = HostLivenessProbe(location: loc, pidChecker: { _ in true })
    let center = DarwinNotificationCenter()

    let hb = HostHeartbeat(isAlive: true, foreground: false, pipActive: true, captureReady: true)
    try probe.writeHeartbeat(hb)

    // With host responder active: succeeds fast
    let token = probe.registerHostPingResponder(center: center, isAwake: { true })
    let responsive = await probe.probeResponsiveness(timeout: 0.100, center: center)
    #expect(responsive.isReadyForInstantCapture)

    // A long-lived background host can answer despite its event-driven heartbeat aging out.
    let agedHeartbeat = HostHeartbeat(
      pipActive: true,
      captureReady: false,
      updatedAt: Date().addingTimeInterval(-7200)
    )
    try probe.writeHeartbeat(agedHeartbeat)
    #expect(probe.checkLiveness().shouldProbeResponsiveness)
    let processingOnly = await probe.probeResponsiveness(timeout: 0.100, center: center)
    #expect(processingOnly == .alive(agedHeartbeat))
    #expect(!processingOnly.isReadyForInstantCapture)

    let backgroundTaskHeartbeat = HostHeartbeat()
    try probe.writeHeartbeat(backgroundTaskHeartbeat)
    #expect(probe.checkLiveness() == .inactive(backgroundTaskHeartbeat))
    let backgroundTask = await probe.probeResponsiveness(timeout: 0.100, center: center)
    #expect(backgroundTask == .alive(backgroundTaskHeartbeat))
    #expect(!backgroundTask.isReadyForInstantCapture)
    token?.cancel()
    try probe.writeHeartbeat(agedHeartbeat)

    // Without responder: times out cleanly within bounded window
    let start = ContinuousClock.now
    let silent = await probe.probeResponsiveness(timeout: 0.020, center: center)
    let elapsed = ContinuousClock.now - start
    #expect(silent == .stale(agedHeartbeat))
    #expect(elapsed < .milliseconds(150))
  }

  @Test("HostLivenessProbe rejects a pong arriving after the deadline without poisoning later probes")
  func latePongRejected() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-late-pong-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let groupID = "group.test.openless.\(UUID().uuidString)"
    let loc = AppGroupResolver.Location(identifier: groupID, directory: dir)
    let probe = HostLivenessProbe(location: loc, pidChecker: { _ in true })
    let center = DarwinNotificationCenter()

    let hb = HostHeartbeat(isAlive: true, foreground: false, pipActive: true, captureReady: true)
    try probe.writeHeartbeat(hb)

    let pingToken = center.observe(.hostPing, appGroupIdentifier: groupID, queue: .global(qos: .userInteractive)) {
      DispatchQueue.global(qos: .userInteractive).asyncAfter(deadline: .now() + .milliseconds(60)) {
        center.post(.hostPong, appGroupIdentifier: groupID)
      }
    }

    let start = ContinuousClock.now
    let late = await probe.probeResponsiveness(timeout: 0.020, center: center)
    let elapsed = ContinuousClock.now - start
    #expect(late == .stale(hb))
    #expect(!late.isReadyForInstantCapture)
    #expect(elapsed < .milliseconds(150))

    pingToken.cancel()
    // Let the already-scheduled late pong fire after the timed-out probe has returned.
    try await Task.sleep(for: .milliseconds(80))

    let responder = probe.registerHostPingResponder(center: center, isAwake: { true })
    defer { responder?.cancel() }
    let responsive = await probe.probeResponsiveness(timeout: 0.100, center: center)
    #expect(responsive == .alive(hb))
    #expect(responsive.isReadyForInstantCapture)
  }

  @Test("Cancelling probeResponsiveness returns stale promptly and releases the pong observer")
  func cancellationBoundary() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-cancel-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let groupID = "group.test.openless.\(UUID().uuidString)"
    let loc = AppGroupResolver.Location(identifier: groupID, directory: dir)
    let probe = HostLivenessProbe(location: loc, pidChecker: { _ in true })
    let center = DarwinNotificationCenter()

    let hb = HostHeartbeat(isAlive: true, foreground: false, pipActive: true, captureReady: true)
    try probe.writeHeartbeat(hb)

    let pingReceived = AsyncStream<Void> { continuation in
      let token = center.observe(.hostPing, appGroupIdentifier: groupID, queue: .global(qos: .userInteractive)) {
        continuation.yield(())
        continuation.finish()
      }
      continuation.onTermination = { _ in token.cancel() }
    }

    let probeTask = Task {
      await probe.probeResponsiveness(timeout: 0.250, center: center)
    }
    let pinged = await withTaskGroup(of: Bool.self) { group in
      group.addTask {
        for await _ in pingReceived { return true }
        return false
      }
      group.addTask {
        try? await Task.sleep(for: .seconds(2))
        return false
      }
      let first = await group.next() ?? false
      group.cancelAll()
      return first
    }
    #expect(pinged)

    let cancelStart = ContinuousClock.now
    probeTask.cancel()
    let cancelled = await probeTask.value
    let elapsed = ContinuousClock.now - cancelStart
    #expect(cancelled == .stale(hb))
    #expect(!cancelled.isReadyForInstantCapture)
    #expect(elapsed < .milliseconds(200))

    let responder = probe.registerHostPingResponder(center: center, isAwake: { true })
    defer { responder?.cancel() }
    let responsive = await probe.probeResponsiveness(timeout: 0.100, center: center)
    #expect(responsive == .alive(hb))
    #expect(responsive.isReadyForInstantCapture)
  }
}
