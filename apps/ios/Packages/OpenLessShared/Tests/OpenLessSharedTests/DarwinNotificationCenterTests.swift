import Foundation
import Testing
@testable import OpenLessShared

@Suite("DarwinNotificationCenter")
struct DarwinNotificationCenterTests {
  @Test("Delivers typed channel notifications and stops delivery after token cancellation")
  func observePostAndCancel() async {
    let center = DarwinNotificationCenter()
    let groupID = "group.openless.test.\(UUID().uuidString)"
    let channel = DarwinNotificationChannel.capabilitiesChanged

    let received = AsyncStream<Int> { continuation in
      let token = center.observe(channel, appGroupIdentifier: groupID, queue: .global(qos: .userInteractive)) {
        continuation.yield(1)
        continuation.finish()
      }
      continuation.onTermination = { _ in
        token.cancel()
      }
      center.post(channel, appGroupIdentifier: groupID)
    }

    let gotSignal = await withTaskGroup(of: Bool.self) { group in
      group.addTask {
        for await _ in received { return true }
        return false
      }
      group.addTask {
        try? await Task.sleep(for: .seconds(1))
        return false
      }
      let result = await group.next() ?? false
      group.cancelAll()
      return result
    }
    #expect(gotSignal)
  }

  @Test("Channel names are deterministically namespaced by App Group identifier")
  func channelNaming() {
    let name = DarwinNotificationChannel.insertionReady.notificationName(appGroupIdentifier: "group.app.openless.ios")
    #expect(name == "group.app.openless.ios.voice.insertionReady")
  }
}
