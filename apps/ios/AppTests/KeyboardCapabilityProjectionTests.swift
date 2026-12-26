import Foundation
import OpenLessShared
import XCTest
@testable import OpenLess

nonisolated final class KeyboardCapabilityProjectionTests: XCTestCase {
  func testLocalOnlyProjectionLimitsStylesToRawAndDisablesPolishAndTranslate() {
    let projection = KeyboardCapabilityProjection(
      activeProviderID: "ios-sensevoice",
      activeProviderTitle: "SenseVoice Small",
      isLocalProvider: true,
      canPolish: false,
      canTranslate: false,
      autoPolishEnabled: true,
      activeStylePackID: "builtin.light",
      styles: [
        .init(id: "builtin.raw", name: "原文", enabled: true),
        .init(id: "builtin.light", name: "轻度润色", enabled: true),
      ],
      translationTargets: ["English", "日本語"]
    )

    let caps = projection.project()
    XCTAssertNotNil(caps)
    XCTAssertEqual(caps?.activeProviderID, "ios-sensevoice")
    XCTAssertEqual(caps?.isLocalProvider, true)
    XCTAssertEqual(caps?.canPolish, false)
    XCTAssertEqual(caps?.canTranslate, false)
    XCTAssertEqual(caps?.autoPolishEnabled, false)
    XCTAssertEqual(caps?.activeStyleID, "builtin.raw")
    XCTAssertEqual(caps?.availableStyles.map(\.id), ["builtin.raw"])
  }

  func testCloudPolishProjectionIncludesEnabledStylesAndResolvesDefaultTranslation() {
    let projection = KeyboardCapabilityProjection(
      activeProviderID: "openai-realtime",
      activeProviderTitle: "OpenAI Realtime",
      isLocalProvider: false,
      canPolish: true,
      canTranslate: true,
      autoPolishEnabled: true,
      activeStylePackID: "custom.formal",
      styles: [
        .init(id: "builtin.raw", name: "原文", enabled: true),
        .init(id: "custom.formal", name: "正式商务", enabled: true),
        .init(id: "custom.disabled", name: "已停用", enabled: false),
      ],
      translationTargets: ["English", "日本語", "English"],
      defaultTranslationLanguage: "日本語"
    )

    let caps = projection.project()
    XCTAssertNotNil(caps)
    XCTAssertEqual(caps?.activeProviderID, "openai-realtime")
    XCTAssertEqual(caps?.isLocalProvider, false)
    XCTAssertEqual(caps?.canPolish, true)
    XCTAssertEqual(caps?.canTranslate, true)
    XCTAssertEqual(caps?.autoPolishEnabled, true)
    XCTAssertEqual(caps?.activeStyleID, "custom.formal")
    XCTAssertEqual(caps?.activeStyleTitle, "正式商务")
    XCTAssertEqual(caps?.availableStyles.map(\.id), ["builtin.raw", "custom.formal"])
    XCTAssertEqual(caps?.translationTargets, ["English", "日本語"])
    XCTAssertEqual(caps?.defaultTranslationLanguage, "日本語")
  }

  func testEmptyTranslationTargetsDisablesTranslationEvenWhenProviderSupportsIt() {
    let projection = KeyboardCapabilityProjection(
      activeProviderID: "openai",
      activeProviderTitle: "OpenAI",
      isLocalProvider: false,
      canPolish: true,
      canTranslate: true,
      autoPolishEnabled: true,
      activeStylePackID: nil,
      styles: [],
      translationTargets: []
    )

    let caps = projection.project()
    XCTAssertNotNil(caps)
    XCTAssertEqual(caps?.canTranslate, false)
    XCTAssertEqual(caps?.availableStyles.map(\.id), ["builtin.raw"])
  }

  func testAllDisabledProjectionPreservesEmptyProviderWithoutResurrectingLocalEngine() {
    let projection = KeyboardCapabilityProjection(
      activeProviderID: "   ",
      activeProviderTitle: "Apple Speech",
      isLocalProvider: true,
      canPolish: false,
      canTranslate: false,
      autoPolishEnabled: false,
      activeStylePackID: "builtin.raw",
      styles: [.init(id: "builtin.raw", name: "原文", enabled: true)],
      translationTargets: ["English"]
    )

    let caps = projection.project()
    XCTAssertNotNil(caps)
    XCTAssertEqual(caps?.activeProviderID, "")
    XCTAssertEqual(caps?.activeProviderTitle, "")
    XCTAssertEqual(caps?.isLocalProvider, false)
    XCTAssertEqual(caps?.hasActiveProvider, false)
    XCTAssertEqual(caps?.isValid, true)
  }
}
