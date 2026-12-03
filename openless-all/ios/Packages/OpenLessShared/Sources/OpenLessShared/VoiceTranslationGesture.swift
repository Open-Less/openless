import Foundation

public struct VoiceTranslationGesture: Sendable {
  public static let upwardThreshold: Double = 24
  private var beganAt: TimeInterval?
  public private(set) var isSelecting = false
  public init() {}

  public mutating func down(at time: TimeInterval, allowed: Bool) {
    beganAt = allowed ? time : nil
    isSelecting = false
  }

  public mutating func move(at time: TimeInterval, horizontal: Double, vertical: Double) -> Bool {
    guard let beganAt, !isSelecting, time.isFinite, horizontal.isFinite, vertical.isFinite,
      time - beganAt >= VoiceGesture.holdDelay,
      vertical <= -Self.upwardThreshold, abs(vertical) > abs(horizontal) else { return false }
    isSelecting = true
    return true
  }

  @discardableResult public mutating func end() -> Bool {
    let selecting = isSelecting
    beganAt = nil; isSelecting = false
    return selecting
  }
}
