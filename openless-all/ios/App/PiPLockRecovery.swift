import Foundation

nonisolated struct PiPLockRecovery {
  private var isLocked = false
  private var activeGeneration: UUID?
  private var interrupted = false

  mutating func didLock(generation: UUID, active: Bool, recovering: Bool) {
    guard !isLocked else { return }
    isLocked = true
    activeGeneration = active ? generation : nil
    interrupted = recovering
  }

  mutating func didStop(generation: UUID) {
    if isLocked, activeGeneration == generation { interrupted = true }
  }

  mutating func consumeOnUnlock(generation: UUID, active: Bool) -> Bool {
    let needsRecovery = !active && (interrupted || (isLocked && activeGeneration == generation))
    self = Self()
    return needsRecovery
  }

  mutating func reset() { self = Self() }
}
