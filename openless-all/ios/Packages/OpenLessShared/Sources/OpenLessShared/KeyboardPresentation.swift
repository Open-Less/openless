import Foundation

public enum KeyboardSizing {
  // Key rows and toolbar dimensions are independent of the system safe area.
  public static let defaultBodyHeight = 208.0
  public static let singleKeyboardBodyHeight = 208.0
  public static let scaleRange = 0.9...1.2
  public static func validScale(_ value: Double) -> Double {
    value.isFinite ? min(scaleRange.upperBound, max(scaleRange.lowerBound, value)) : 1
  }
  public static func bodyHeight(scale: Double, landscape: Bool = false,
    experience: KeyboardExperience = .voiceFocused) -> Double {
    let portrait = experience == .singleKeyboard ? singleKeyboardBodyHeight : defaultBodyHeight
    return (landscape ? 160 : portrait) * validScale(scale)
  }
}

/// Keyboard-only preference. Keep it independent of host preferences so a
/// delayed host settings snapshot cannot overwrite the user's latest style.
public enum KeyboardStyleSelection {
  public static let key = "ol.keyboard.selectedStyleID"
  public static let lastAppStyleKey = "ol.keyboard.lastSyncedAppStyleID"
  public static let explicitRawKey = "ol.keyboard.explicitRawOverride"

  public struct State: Equatable, Sendable {
    public var selectedStyleID: String?
    public var explicitRaw: Bool
    public var lastSyncedAppStyleID: String?

    public init(selectedStyleID: String? = nil, explicitRaw: Bool = false, lastSyncedAppStyleID: String? = nil) {
      self.selectedStyleID = KeyboardStyleSelection.normalized(selectedStyleID)
      self.explicitRaw = self.selectedStyleID == nil ? explicitRaw : false
      self.lastSyncedAppStyleID = lastSyncedAppStyleID
    }
  }

  public static func load(from defaults: UserDefaults = .standard) -> String? {
    normalized(defaults.string(forKey: key))
  }
  public static func save(_ id: String?, to defaults: UserDefaults = .standard) {
    if let id = normalized(id) { defaults.set(id, forKey: key) }
    else { defaults.removeObject(forKey: key) }
  }

  public static func loadState(from defaults: UserDefaults = .standard) -> State {
    let selected = load(from: defaults)
    let explicitRaw = selected == nil && defaults.bool(forKey: explicitRawKey)
    let lastApp = defaults.string(forKey: lastAppStyleKey)
    return State(selectedStyleID: selected, explicitRaw: explicitRaw, lastSyncedAppStyleID: lastApp)
  }

  public static func saveState(_ state: State, to defaults: UserDefaults = .standard) {
    save(state.selectedStyleID, to: defaults)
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

  /// Syncs App active style changes into the keyboard without letting a stale
  /// re-emission of the same App style overwrite an explicit keyboard choice.
  public static func reconcile(state: State, appActiveStyleID: String?) -> State {
    guard let appStyle = appActiveStyleID, !appStyle.isEmpty else { return state }
    guard appStyle != state.lastSyncedAppStyleID else { return state }
    return State(
      selectedStyleID: normalized(appStyle),
      explicitRaw: appStyle == "builtin.raw" ? false : false,
      lastSyncedAppStyleID: appStyle
    )
  }

  /// Resolves the effective style pack ID to send in `KeyboardVoiceIntent`.
  public static func effectiveStyleID(state: State, capabilities: KeyboardVoiceCapabilities?) -> String {
    if let local = state.selectedStyleID,
       capabilities?.styles.contains(where: { $0.id == local }) == true {
      return local
    }
    if state.explicitRaw {
      return "builtin.raw"
    }
    if let appStyle = capabilities?.activeStyleID,
       capabilities?.styles.contains(where: { $0.id == appStyle }) == true {
      return appStyle
    }
    return "builtin.raw"
  }

  private static func normalized(_ id: String?) -> String? {
    guard let id, !id.isEmpty, id != "builtin.raw" else { return nil }
    return id
  }
}

public enum VoiceWaveform {
  /// Convert real RMS to a speech-visible range. Below -55 dB remains silence;
  /// there is no synthetic oscillation when microphone samples are absent.
  public static func amplitude(rms: Float) -> Double {
    guard rms.isFinite, rms > 0 else { return 0 }
    let decibels = 20 * log10(Double(min(1, rms)))
    return pow(min(1, max(0, (decibels + 55) / 40)), 0.75)
  }
}
