import Foundation
import Testing
@testable import OpenLessShared

@Suite("Dual-Mode Voice IPC & Jump Policy")
struct VoiceIPCContractTests {
  @Test("Default preferences pick Mode B WebView on-demand with PiP default hidden")
  func defaultPreferences() throws {
    let prefs = KeyboardPreferences()
    #expect(prefs.voiceCaptureMode == .webViewOnDemand)
    #expect(prefs.pipDefaultHidden == true)

    // Backward-compatible decode of legacy JSON lacking the new fields.
    let legacyJSON = Data("{\"version\":1,\"language\":\"chinese\"}".utf8)
    let decoded = try SharedContract.decode(KeyboardPreferences.self, from: legacyJSON)
    #expect(decoded.voiceCaptureMode == .webViewOnDemand)
    #expect(decoded.pipDefaultHidden == true)
  }

  @Test("Mode B never triggers a host-app jump; Mode A jumps only on unacked timeout")
  func jumpPolicy() {
    let session = UUID()
    #expect(
      VoiceJumpPolicy.shouldOpenHostApp(
        mode: .webViewOnDemand,
        requestedSessionID: session,
        acknowledgedSessionID: nil,
        warmAckTimedOut: true
      ) == false
    )
    #expect(
      VoiceJumpPolicy.shouldOpenHostApp(
        mode: .pipOnDemand,
        requestedSessionID: session,
        acknowledgedSessionID: nil,
        warmAckTimedOut: false
      ) == false
    )
    #expect(
      VoiceJumpPolicy.shouldOpenHostApp(
        mode: .pipOnDemand,
        requestedSessionID: session,
        acknowledgedSessionID: session,
        warmAckTimedOut: true
      ) == false
    )
    #expect(
      VoiceJumpPolicy.shouldOpenHostApp(
        mode: .pipOnDemand,
        requestedSessionID: session,
        acknowledgedSessionID: nil,
        warmAckTimedOut: true
      ) == true
    )
  }

  @Test("VoiceStartDeepLink round-trips session, host bundle ID, mode, and intent")
  func deepLinkRoundTrip() throws {
    let session = UUID()
    let intent = KeyboardVoiceIntent(kind: .translation, targetLanguage: "en-US")
    let link = VoiceStartDeepLink(
      sessionID: session,
      hostBundleID: "com.tencent.xin",
      intent: intent,
      mode: .pipOnDemand
    )
    let url = try #require(link.makeURL())
    let parsed = try #require(VoiceStartDeepLink.parse(url))
    #expect(parsed.sessionID == session)
    #expect(parsed.hostBundleID == "com.tencent.xin")
    #expect(parsed.intent == intent)
    #expect(parsed.mode == .pipOnDemand)
  }

  @Test("KnownHostAppSchemes returns safe resume URLs and declines state-losing hosts")
  func knownHostSchemes() {
    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "com.tencent.xin")?.absoluteString == "weixin://")
    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "com.apple.MobileSMS")?.absoluteString == "ichat://")
    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "com.apple.mobilenotes")?.absoluteString == "mobilenotes://")
    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "com.apple.mobilesafari") == nil)
    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "com.anthropic.claude") == nil)
    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "invalid bundle id") == nil)
  }

  @Test("VoiceHostSnapshot freshness and VoiceIPCCommand expiry bounds")
  func freshnessAndExpiry() {
    let now = Date()
    let fresh = VoiceHostSnapshot(phase: .recording, heartbeatAt: now.addingTimeInterval(-2))
    let stale = VoiceHostSnapshot(phase: .recording, heartbeatAt: now.addingTimeInterval(-10))
    #expect(fresh.isFresh(now: now))
    #expect(!stale.isFresh(now: now))

    let liveCmd = VoiceIPCCommand(action: .start, createdAt: now.addingTimeInterval(-1))
    let expiredCmd = VoiceIPCCommand(action: .start, createdAt: now.addingTimeInterval(-20))
    #expect(!liveCmd.isExpired(now: now))
    #expect(expiredCmd.isExpired(now: now))
  }
}
