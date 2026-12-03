import Foundation
import Testing
@testable import OpenLessShared

@Suite("Voice IPC and Capture Routing")
struct VoiceIPCContractTests {
  @Test("Missing and legacy capture modes both load the automatic strategy")
  func defaultPreferences() throws {
    let prefs = KeyboardPreferences()
    #expect(prefs.voiceCaptureStrategy == .automatic)
    #expect(prefs.pipDefaultHidden == true)

    // Backward-compatible decode of legacy JSON lacking the new fields.
    let legacyJSON = Data("{\"version\":1,\"language\":\"chinese\"}".utf8)
    let decoded = try SharedContract.decode(KeyboardPreferences.self, from: legacyJSON)
    #expect(decoded.voiceCaptureStrategy == .automatic)
    #expect(decoded.pipDefaultHidden == true)
    for mode in VoiceCaptureMode.allCases {
      let data = Data("{\"voiceCaptureMode\":\"\(mode.rawValue)\",\"haptics\":false}".utf8)
      let saved = try SharedContract.decode(KeyboardPreferences.self, from: data)
      #expect(saved.voiceCaptureStrategy == .automatic)
      #expect(saved.voiceCaptureMode == mode)
      #expect(!saved.haptics)
      #expect(try SharedContract.decode(KeyboardPreferences.self, from: SharedContract.encode(saved)) == saved)
    }
  }

  @Test("WebView wins, a warm matching ACK uses PiP, and cold start happens at most once")
  func jumpPolicy() {
    let session = UUID()
    func decide(_ webView: Bool, _ ack: UUID?, _ timedOut: Bool, attempted: Bool = false) -> VoiceJumpPolicy.Decision {
      VoiceJumpPolicy.decision(
        webViewAvailable: webView,
        requestedSessionID: session,
        acknowledgedSessionID: ack,
        warmAckTimedOut: timedOut,
        hasAttemptedColdStart: attempted
      )
    }
    #expect(decide(true, nil, true) == .webView)
    #expect(decide(true, session, false) == .webView)
    #expect(decide(false, UUID(), false) == .awaitWarmHost)
    #expect(decide(false, session, true) == .pipHost)
    #expect(decide(false, nil, true) == .openHostApp)
    #expect(decide(false, UUID(), true, attempted: true) == .unavailable)
    #expect(decide(false, session, true, attempted: true) == .pipHost)
  }

  @Test("Staged audio uses bounded IPC metadata and preserves the frozen intent and target")
  func stagedAudioRoundTrip() throws {
    let legacy = VoiceIPCCommand(action: .processTranscript, rawText: "legacy")
    let decodedLegacy = try SharedContract.decode(VoiceIPCCommand.self, from: SharedContract.encode(legacy))
    #expect(decodedLegacy == legacy)
    #expect(decodedLegacy.stagedAudio == nil)

    let staged = VoiceStagedAudio()
    let command = VoiceIPCCommand(
      action: .processTranscript,
      target: InputTarget(keyboardID: UUID(), documentID: UUID(), revision: 8),
      intent: KeyboardVoiceIntent(kind: .translation, targetLanguage: "English"),
      capabilityRevision: UUID(),
      stagedAudio: staged
    )
    let decoded = try SharedContract.decode(VoiceIPCCommand.self, from: SharedContract.encode(command))
    #expect(decoded == command)
    #expect(decoded.rawText == nil)
    #expect(decoded.stagedAudio?.fileName == "\(staged.id.uuidString.lowercased()).pcm")
  }

  @Test("Provider metadata round-trips and older capabilities decode with defaults")
  func providerMetadata() throws {
    let id = UUID()
    let legacy = Data("""
      {"version":1,"revision":"\(id.uuidString)","sourceLanguage":"auto","translationTargets":[],"styles":[],"canHelpWrite":false}
      """.utf8)
    let decodedLegacy = try SharedContract.decode(KeyboardVoiceCapabilities.self, from: legacy)
    #expect(decodedLegacy.isValid)
    #expect(decodedLegacy.activeProviderType == nil)
    #expect(decodedLegacy.activeProviderTitle == nil)
    #expect(!decodedLegacy.supportsCloudDirect && !decodedLegacy.canPolish && !decodedLegacy.canTranslate)

    let updated = KeyboardVoiceCapabilities(
      revision: id, sourceLanguage: "auto", translationTargets: [KeyboardVoiceOption(id: "English", title: "English")],
      styles: [KeyboardVoiceOption(id: "builtin.light", title: "Light")], canTranslate: true, canHelpWrite: false,
      activeProviderType: "openai-compatible", activeProviderTitle: "Cloud dictation", supportsCloudDirect: true, canPolish: true
    )
    let decoded = try SharedContract.decode(KeyboardVoiceCapabilities.self, from: SharedContract.encode(updated))
    #expect(decoded.isValid && decoded == updated)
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
