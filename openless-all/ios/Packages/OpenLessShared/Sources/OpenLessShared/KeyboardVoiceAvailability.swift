import Foundation

public enum KeyboardVoiceAvailability: Equatable, Sendable {
  case unresponsive, needsActivation, preparing, busy, ready
}

extension VoiceSnapshot {
  public func keyboardAvailability(at date: Date = Date()) -> KeyboardVoiceAvailability {
    guard isFresh(at: date) else { return .unresponsive }
    if phase.isBusy { return .busy }
    if backgroundRecovering == true { return .preparing }
    guard inForeground || backgroundReady else { return .needsActivation }
    guard canStart, capabilities?.isValid == true else { return .preparing }
    return .ready
  }
}
