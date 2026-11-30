import AVKit
import XCTest
@testable import OpenLess

nonisolated final class PiPConstructionTests: XCTestCase {
  @MainActor
  func testInstalledRuntimeCreatesVideoCallPiPWithoutPrivateHooks() throws {
    // Check real AVKit VideoCall ABI/construction without starting PiP. This does not
    // establish that the remote service accepts background coexistence.
    guard AVPictureInPictureController.isPictureInPictureSupported() else {
      throw XCTSkip("Installed runtime does not advertise PiP support; use the target iPhone for AVKit construction verification.")
    }
    let pip = ExperimentalPiPKeepAlive(usePrivateHooks: false)
    defer { pip.stop() }
    pip.arm()
    let attachment = XCTAttachment(string: pip.diagnosticReport)
    attachment.name = "Installed AVKit VideoCall construction (no private hooks)"
    attachment.lifetime = .keepAlways
    add(attachment)
    XCTAssertTrue(pip.shouldMountSource, pip.diagnosticReport)
    XCTAssertTrue(pip.canAutoStartFromInline, pip.diagnosticReport)
    XCTAssertFalse(pip.hiddenControlsApplied)
    XCTAssertFalse(pip.coexistenceApplied)
    XCTAssertTrue(pip.diagnosticReport.contains("route=videoCall"), pip.diagnosticReport)
    XCTAssertFalse(pip.isReady, "Construction alone must not grant background recording.")
    pip.stop()
    XCTAssertFalse(pip.shouldMountSource)
  }

  @MainActor
  func testInstalledRuntimeCreatesVideoCallPiPWithPrivateHooksNonBlocking() throws {
    guard AVPictureInPictureController.isPictureInPictureSupported() else {
      throw XCTSkip("Installed runtime does not advertise PiP support; use the target iPhone for AVKit construction verification.")
    }
    let pip = ExperimentalPiPKeepAlive(usePrivateHooks: true)
    defer { pip.stop() }
    pip.arm()
    let attachment = XCTAttachment(string: pip.diagnosticReport)
    attachment.name = "Installed AVKit VideoCall construction (with optional private hooks)"
    attachment.lifetime = .keepAlways
    add(attachment)
    XCTAssertTrue(pip.shouldMountSource, pip.diagnosticReport)
    XCTAssertTrue(pip.canAutoStartFromInline, pip.diagnosticReport)
    XCTAssertTrue(pip.diagnosticReport.contains("route=videoCall"), pip.diagnosticReport)
    XCTAssertFalse(pip.isReady, "Construction alone must not grant background recording.")
    pip.stop()
    XCTAssertFalse(pip.shouldMountSource)
  }
}
