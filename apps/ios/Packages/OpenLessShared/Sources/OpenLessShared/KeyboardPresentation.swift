import Foundation

// MARK: - Keyboard Sizing Bounds

public enum KeyboardSizing: Sendable {
  public static let toolbarHeight: Double = 52.0
  public static let scaleRange: ClosedRange<Double> = 0.90...1.20

  public static func validScale(_ value: Double) -> Double {
    value.isFinite ? min(scaleRange.upperBound, max(scaleRange.lowerBound, value)) : 1.0
  }

  public static func scaled(_ baseHeight: Double, scale: KeyboardHeightScale) -> Double {
    (baseHeight * validScale(scale.factor)).rounded()
  }

  public static func scaled(_ baseHeight: Double, factor: Double) -> Double {
    (baseHeight * validScale(factor)).rounded()
  }
}

// MARK: - Keyboard Style Selection Reconciliation

public struct KeyboardSelectionOverride: Codable, Equatable, Sendable {
  public static let mailboxKey = "keyboard.selectionOverride"

  public var id: UUID
  public var mode: VoiceIntentMode
  public var stylePackID: String?
  public var targetLanguage: String?
  public var updatedAt: Date

  public init(
    id: UUID = UUID(),
    mode: VoiceIntentMode,
    stylePackID: String? = nil,
    targetLanguage: String? = nil,
    updatedAt: Date = Date()
  ) {
    self.id = id
    self.mode = mode
    self.stylePackID = stylePackID
    self.targetLanguage = targetLanguage
    self.updatedAt = updatedAt
  }

  private enum CodingKeys: String, CodingKey {
    case id, mode, stylePackID, targetLanguage, updatedAt
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.id = try container.decodeIfPresent(UUID.self, forKey: .id) ?? UUID()
    self.mode = try container.decode(VoiceIntentMode.self, forKey: .mode)
    self.stylePackID = try container.decodeIfPresent(String.self, forKey: .stylePackID)
    self.targetLanguage = try container.decodeIfPresent(String.self, forKey: .targetLanguage)
    self.updatedAt = try container.decodeIfPresent(Date.self, forKey: .updatedAt) ?? Date()
  }
}

public enum KeyboardStyleSelection: Sendable {
  public static let selectedStyleKey = "ol.keyboard.selectedStyleID"
  public static let lastAppStyleKey = "ol.keyboard.lastSyncedAppStyleID"
  public static let explicitRawKey = "ol.keyboard.explicitRawOverride"
  public static let activeModeKey = "ol.keyboard.activeMode"
  public static let selectedTranslationTargetKey = "ol.keyboard.selectedTranslationTarget"
  public static let lastSyncedDefaultTranslationKey = "ol.keyboard.lastSyncedDefaultTranslation"

  public struct State: Equatable, Sendable {
    public var selectedStyleID: String?
    public var explicitRaw: Bool
    public var lastSyncedAppStyleID: String?

    public init(
      selectedStyleID: String? = nil,
      explicitRaw: Bool = false,
      lastSyncedAppStyleID: String? = nil
    ) {
      self.selectedStyleID = KeyboardStyleSelection.normalized(selectedStyleID)
      self.explicitRaw = self.selectedStyleID == nil ? explicitRaw : false
      self.lastSyncedAppStyleID = lastSyncedAppStyleID
    }
  }

  public static func loadState(from defaults: any PreferenceStore = UserDefaults.standard) -> State {
    let selected = normalized(defaults.string(forKey: selectedStyleKey))
    let explicitRaw = selected == nil && defaults.bool(forKey: explicitRawKey)
    let lastApp = defaults.string(forKey: lastAppStyleKey)
    return State(selectedStyleID: selected, explicitRaw: explicitRaw, lastSyncedAppStyleID: lastApp)
  }

  public static func saveState(_ state: State, to defaults: any PreferenceStore = UserDefaults.standard) {
    if let id = normalized(state.selectedStyleID) {
      defaults.set(id, forKey: selectedStyleKey)
    } else {
      defaults.removeObject(forKey: selectedStyleKey)
    }
    if state.selectedStyleID == nil && state.explicitRaw {
      defaults.set(true, forKey: explicitRawKey)
    } else {
      defaults.removeObject(forKey: explicitRawKey)
    }
    if let lastApp = state.lastSyncedAppStyleID, !lastApp.isEmpty {
      defaults.set(lastApp, forKey: lastAppStyleKey)
    } else {
      defaults.removeObject(forKey: lastAppStyleKey)
    }
  }

  public static func loadMode(from defaults: any PreferenceStore = UserDefaults.standard) -> VoiceIntentMode {
    if let raw = defaults.string(forKey: activeModeKey),
       let mode = VoiceIntentMode(rawValue: raw)
    {
      return mode
    }
    return .dictation
  }

  public static func saveMode(_ mode: VoiceIntentMode, to defaults: any PreferenceStore = UserDefaults.standard) {
    defaults.set(mode.rawValue, forKey: activeModeKey)
  }

  public static func loadTranslationTarget(from defaults: any PreferenceStore = UserDefaults.standard) -> String? {
    let raw = defaults.string(forKey: selectedTranslationTargetKey)?
      .trimmingCharacters(in: .whitespacesAndNewlines)
    return raw?.isEmpty == false ? raw : nil
  }

  public static func saveTranslationTarget(_ target: String, to defaults: any PreferenceStore = UserDefaults.standard) {
    let trimmed = target.trimmingCharacters(in: .whitespacesAndNewlines)
    if !trimmed.isEmpty {
      defaults.set(trimmed, forKey: selectedTranslationTargetKey)
    }
  }

  public static func loadLastSyncedDefaultTranslation(from defaults: any PreferenceStore = UserDefaults.standard) -> String? {
    let raw = defaults.string(forKey: lastSyncedDefaultTranslationKey)?
      .trimmingCharacters(in: .whitespacesAndNewlines)
    return raw?.isEmpty == false ? raw : nil
  }

  public static func saveLastSyncedDefaultTranslation(_ target: String, to defaults: any PreferenceStore = UserDefaults.standard) {
    let trimmed = target.trimmingCharacters(in: .whitespacesAndNewlines)
    if !trimmed.isEmpty {
      defaults.set(trimmed, forKey: lastSyncedDefaultTranslationKey)
    }
  }

  /// Syncs Main App active style changes without overwriting an explicit keyboard override on repeated broadcasts.
  public static func reconcile(state: State, appActiveStyleID: String?) -> State {
    guard let appStyle = appActiveStyleID, !appStyle.isEmpty else { return state }
    guard appStyle != state.lastSyncedAppStyleID else { return state }
    return State(
      selectedStyleID: normalized(appStyle),
      explicitRaw: appStyle == "builtin.raw",
      lastSyncedAppStyleID: appStyle
    )
  }

  public static func effectiveStyleID(
    state: State,
    capabilities: KeyboardVoiceCapabilities?
  ) -> String {
    if let local = state.selectedStyleID,
       capabilities?.availableStyles.contains(where: { $0.id == local }) == true
    {
      return local
    }
    if state.explicitRaw {
      return "builtin.raw"
    }
    if let appStyle = capabilities?.activeStyleID,
       capabilities?.availableStyles.contains(where: { $0.id == appStyle }) == true
    {
      return appStyle
    }
    return "builtin.raw"
  }

  public static func resolveEffectiveStyle(
    state: State,
    capabilities: KeyboardVoiceCapabilities
  ) -> (id: String, title: String) {
    let id = effectiveStyleID(state: state, capabilities: capabilities)
    if let match = capabilities.availableStyles.first(where: { $0.id == id }) {
      return (id, match.title)
    }
    return (id, id == "builtin.raw" ? "原文" : capabilities.activeStyleTitle)
  }

  private static func normalized(_ id: String?) -> String? {
    guard let id, !id.isEmpty, id != "builtin.raw" else { return nil }
    return id
  }
}

// MARK: - Audio Waveform Normalization

public enum VoiceWaveform: Sendable {
  /// Maps linear RMS `[0, 1]` to a speech-visible `[0, 1]` visual amplitude.
  /// Audio below -55 dB stays completely silent (zero fake idle oscillation).
  public static func amplitude(rms: Float) -> Double {
    guard rms.isFinite, rms > 0 else { return 0 }
    let decibels = 20.0 * log10(Double(min(1.0, rms)))
    return pow(min(1.0, max(0.0, (decibels + 55.0) / 40.0)), 0.75)
  }

  /// Formats recording duration as monospaced `MM:SS`.
  public static func formatTimer(seconds: TimeInterval) -> String {
    let clamped = max(0, Int(seconds.isFinite ? seconds : 0))
    let minutes = clamped / 60
    let secs = clamped % 60
    return String(format: "%02d:%02d", minutes, secs)
  }
}

// MARK: - Progressive Transcript Accumulator

/// Replaces volatile streaming ASR ranges by audio timestamp instead of concatenating
/// overlapping partial revisions, while protecting finalized segments from late volatiles.
public struct TranscriptAccumulator: Equatable, Sendable {
  public struct Segment: Equatable, Sendable {
    public let start: Double
    public let end: Double
    public let text: String
    public let isFinal: Bool

    public init(start: Double, end: Double, text: String, isFinal: Bool) {
      self.start = start
      self.end = end
      self.text = text
      self.isFinal = isFinal
    }
  }

  public private(set) var segments: [Segment] = []

  public init() {}

  public mutating func apply(_ segment: Segment) {
    guard segment.start.isFinite, segment.end.isFinite, segment.end >= segment.start else { return }
    if !segment.isFinal
      && segments.contains(where: { $0.isFinal && $0.start <= segment.start && $0.end >= segment.end })
    {
      return
    }
    segments.removeAll { existing in
      (existing.start < segment.end && existing.end > segment.start) || existing.start == segment.start
    }
    segments.append(segment)
    segments.sort { $0.start < $1.start }
  }

  public var text: String {
    segments.map(\.text).joined()
  }
}

// MARK: - Voice Button & Space-Hold Gesture State Machines

/// Pure input gesture state machine ensuring one physical touch never triggers both tap and hold.
public struct VoiceGesture: Sendable {
  public enum Action: Equatable, Sendable {
    case start
    case stop
    case cancel
  }

  public static let holdDelay: TimeInterval = 0.28
  private var beganAt: TimeInterval?
  private var held = false
  private var cancelled = false
  private var initialPhase: VoicePhase = .idle

  public init() {}

  public mutating func down(at time: TimeInterval, phase: VoicePhase) {
    beganAt = time
    held = false
    cancelled = false
    initialPhase = phase
  }

  public mutating func tick(at time: TimeInterval) -> Action? {
    guard let beganAt, !held, !cancelled,
          time - beganAt >= Self.holdDelay,
          !initialPhase.isBusy
    else {
      return nil
    }
    held = true
    return .start
  }

  public mutating func up(phase: VoicePhase, inside: Bool = true) -> Action? {
    guard beganAt != nil else { return nil }
    defer {
      beganAt = nil
      held = false
      cancelled = false
    }
    guard !cancelled else { return nil }
    if !inside {
      return (held || phase == .recording || phase == .preparing) ? .cancel : nil
    }
    if held {
      return phase == .preparing ? .cancel : .stop
    }
    switch initialPhase {
    case .idle, .polishFailed, .failed:
      return .start
    case .recording:
      return .stop
    case .preparing:
      return .cancel
    case .processing, .inserting:
      return nil
    }
  }

  public mutating func cancel() -> Action? {
    guard beganAt != nil else { return nil }
    let action: Action? = held ? .cancel : nil
    cancelled = true
    beganAt = nil
    return action
  }
}

public struct SpaceVoiceGesture: Sendable {
  public enum Action: Equatable, Sendable {
    case input
    case cancel
    case translate
    case send
  }

  public private(set) var active = false
  public private(set) var selection: Action = .input

  public init() {}

  public mutating func begin() {
    active = true
    selection = .input
  }

  public mutating func move(hit: Action?, inRestArea: Bool) {
    guard active else { return }
    selection = hit ?? (inRestArea ? .input : .cancel)
  }

  public mutating func release(hit: Action?, inRestArea: Bool) -> Action? {
    guard active else { return nil }
    move(hit: hit, inRestArea: inRestArea)
    let action = selection
    cancel()
    return action
  }

  public mutating func cancel() {
    active = false
    selection = .input
  }
}
