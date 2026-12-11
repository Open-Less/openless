import XCTest

final class OpenLessUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  private func capture(_ name: String) {
    let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
  }

  @MainActor
  private func navigateBack(
    in app: XCUIApplication,
    until expectedElement: XCUIElement,
    timeout: TimeInterval = 5
  ) {
    let window = app.windows.firstMatch
    let midX = window.frame.midX

    // 1. Prefer explicit localized Back button on navigation bar
    let namedBack = ["BackButton", "Back", "返回"].map { app.navigationBars.buttons[$0] }
      .first { $0.exists && $0.isHittable }
    if let namedBack {
      namedBack.tap()
      if expectedElement.waitForExistence(timeout: 2.5) { return }
    }

    // 2. Otherwise tap any hittable nav bar button strictly on the leading (left) half
    let navButtons = app.navigationBars.buttons.allElementsBoundByIndex
    if let leftButton = navButtons.first(where: { $0.exists && $0.isHittable && $0.frame.midX < midX }) {
      leftButton.tap()
      if expectedElement.waitForExistence(timeout: 2.5) { return }
    }

    // 3. Fallback: interactive iOS left-edge swipe-back gesture
    let start = window.coordinate(withNormalizedOffset: CGVector(dx: 0.02, dy: 0.50))
    let end = window.coordinate(withNormalizedOffset: CGVector(dx: 0.78, dy: 0.50))
    start.press(forDuration: 0.05, thenDragTo: end)
    if expectedElement.waitForExistence(timeout: 3.0) { return }

    // 4. Last-resort fallback: top-left Liquid Glass back button center
    window.coordinate(withNormalizedOffset: CGVector(dx: 0.085, dy: 0.092)).tap()
    _ = expectedElement.waitForExistence(timeout: timeout)
  }

  @MainActor
  func testLaunchFourTabsFABFlyoutSettingsSearchKeyboardPreviewAndVoiceSettings() throws {
    let app = XCUIApplication()
    app.launch()

    // 1. Overview root renders with official Hero showcase, Add Keyboard & same-row Liquid Glass Dock + `+` (no stats card)
    XCTAssertTrue(app.buttons["homeAddKeyboardCard"].waitForExistence(timeout: 8))
    XCTAssertFalse(app.buttons["homeStatsCard"].exists)
    XCTAssertTrue(app.buttons["dockFAB"].exists)
    capture("01-home")

    // 1b. Tap same-row `+` button -> verify full-viewport L5 blur scrim + crisp dock + `×` + [风格市场/翻译/历史] flyout
    let fab = app.buttons["dockFAB"]
    fab.tap()
    XCTAssertTrue(app.otherElements["fabFlyoutMenu"].waitForExistence(timeout: 3))
    XCTAssertTrue(app.buttons["fabMenu.market"].exists)
    XCTAssertTrue(app.buttons["fabMenu.translation"].exists)
    XCTAssertTrue(app.buttons["fabMenu.history"].exists)
    sleep(1)
    capture("01b-home-fab-open")

    // Close flyout by tapping `×`, re-open, then navigate to Translation to verify tinted blue glass legibility & Chinese copy
    fab.tap()
    usleep(350_000)
    fab.tap()
    XCTAssertTrue(app.buttons["fabMenu.translation"].waitForExistence(timeout: 3))
    app.buttons["fabMenu.translation"].tap()
    sleep(1)
    capture("01c-translation")
    // Verify Translation screen displays localized Chinese target ("英语") instead of empty blue capsule
    XCTAssertTrue(app.staticTexts["英语"].waitForExistence(timeout: 3) || app.buttons["英语"].exists)
    // Pop back cleanly to Home root
    navigateBack(in: app, until: app.buttons["homeAddKeyboardCard"])

    // 1d. Open History screen via FAB flyout menu (Recent History was removed from Home)
    fab.tap()
    XCTAssertTrue(app.buttons["fabMenu.history"].waitForExistence(timeout: 3))
    app.buttons["fabMenu.history"].tap()
    sleep(1)
    capture("01d-history")
    navigateBack(in: app, until: app.buttons["tab.vocab"])

    // 2. Switch across all 4 tabs in the left Liquid Glass capsule
    XCTAssertTrue(app.buttons["tab.vocab"].waitForExistence(timeout: 5))
    app.buttons["tab.vocab"].tap()
    sleep(1)
    XCTAssertFalse(
      app.staticTexts["共享核心尚未就绪，请稍后重试。"].exists,
      "Vocabulary tab must never show shared core unavailable"
    )
    capture("02-vocabulary")

    app.buttons["tab.styles"].tap()
    XCTAssertTrue(
      app.staticTexts["轻度润色"].waitForExistence(timeout: 5)
        || app.staticTexts["清晰结构"].waitForExistence(timeout: 2),
      "Styles tab must load official builtin style packs from CoreHost"
    )
    XCTAssertFalse(
      app.staticTexts["共享核心尚未就绪，请稍后重试。"].exists,
      "Styles tab must never show shared core unavailable"
    )
    capture("03-styles")

    // 2b. Push into Style Market and pop back to Styles to verify Styles header stays crisp & unblurred
    let marketButton = app.buttons["stylesMarketButton"]
    XCTAssertTrue(marketButton.waitForExistence(timeout: 5))
    marketButton.tap()
    let marketVisible = app.navigationBars["风格市场"].waitForExistence(timeout: 5)
      || app.staticTexts["风格市场"].waitForExistence(timeout: 2)
      || app.textFields["搜索风格"].waitForExistence(timeout: 2)
    XCTAssertTrue(marketVisible, "Style Market screen must push cleanly")
    sleep(1)
    XCTAssertFalse(
      app.staticTexts["共享核心尚未就绪，请稍后重试。"].exists,
      "Style Market must never show shared core unavailable"
    )
    navigateBack(in: app, until: marketButton)
    sleep(1)
    capture("03b-styles-after-market")

    app.buttons["tab.settings"].tap()
    sleep(1)
    capture("04-settings")

    // 2c. Scroll Settings down to verify native iOS 26 large-title collapse to centered top bar with soft blur
    app.swipeUp()
    sleep(1)
    capture("04b-settings-scrolled")
    app.swipeDown()
    usleep(400_000)

    // 3. Settings inline leftward search expand + collapse
    let searchBtn = app.buttons["settingsSearchButton"]
    XCTAssertTrue(searchBtn.waitForExistence(timeout: 5))
    searchBtn.tap()

    let searchField = app.textFields["settingsSearchField"]
    XCTAssertTrue(searchField.waitForExistence(timeout: 3))
    searchField.typeText("键盘")
    capture("05-settings-search")

    let closeSearch = app.buttons["settingsSearchClose"]
    XCTAssertTrue(closeSearch.waitForExistence(timeout: 3))
    closeSearch.tap()

    // 4. Open Keyboard Settings & verify 1:1 Dictus preview card renders
    let keyboardRow = app.buttons["settings.keyboard"]
    XCTAssertTrue(keyboardRow.waitForExistence(timeout: 5))
    keyboardRow.tap()

    XCTAssertTrue(app.otherElements["dictusKeyboardPreviewCard"].waitForExistence(timeout: 5))
    capture("06-keyboard-settings-preview")

    // 5. Return to Settings and inspect Voice Settings (Dual Local Engines + single-line locale picker)
    navigateBack(in: app, until: searchBtn)
    XCTAssertTrue(searchBtn.waitForExistence(timeout: 5))
    let voiceRow = app.buttons["settings.voice"]
    if !voiceRow.isHittable { app.swipeDown() }
    XCTAssertTrue(voiceRow.waitForExistence(timeout: 5))
    XCTAssertTrue(voiceRow.isHittable)
    voiceRow.tap()
    sleep(1)
    capture("07-voice-settings")

    // 6. Return to Settings and capture Account Settings screen
    let accountCard = app.buttons["settingsAccountCard"]
    navigateBack(in: app, until: searchBtn)
    XCTAssertTrue(searchBtn.waitForExistence(timeout: 5))
    if !accountCard.isHittable {
      app.swipeDown()
    }
    XCTAssertTrue(accountCard.waitForExistence(timeout: 5))
    accountCard.tap()
    sleep(1)
    capture("07b-account-settings")
    navigateBack(in: app, until: app.buttons["settingsSearchButton"])
  }

  @MainActor
  func testAccountSettingsDockVisibilityAfterFastSwipeBack() {
    let app = XCUIApplication()
    app.launch()

    let settingsTab = app.buttons["tab.settings"]
    XCTAssertTrue(settingsTab.waitForExistence(timeout: 8))
    settingsTab.tap()
    let accountCard = app.buttons["settingsAccountCard"]
    XCTAssertTrue(accountCard.waitForExistence(timeout: 5))
    let dock = app.buttons["dockFAB"]
    let window = app.windows.firstMatch
    let start = window.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.50))
    let end = window.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.50))

    for _ in 0..<3 {
      accountCard.tap()
      XCTAssertFalse(dock.exists)
      start.press(forDuration: 0.02, thenDragTo: end, withVelocity: .fast, thenHoldForDuration: 0)
      XCTAssertTrue(dock.isHittable, "The dock should be available when the settings navigation settles")
      XCTAssertTrue(accountCard.isHittable)
    }
    app.terminate()
  }

  @MainActor
  func testRealOpenLessKeyboardExtensionCrispCandidatesAndTyping() throws {
    let app = XCUIApplication()
    app.activate()

    let settingsTab = app.buttons["tab.settings"]
    if !settingsTab.waitForExistence(timeout: 5) {
      app.launch()
      XCTAssertTrue(settingsTab.waitForExistence(timeout: 8))
    }
    settingsTab.tap()

    let searchBtn = app.buttons["settingsSearchButton"]
    XCTAssertTrue(searchBtn.waitForExistence(timeout: 5))
    searchBtn.tap()

    let searchField = app.textFields["settingsSearchField"]
    XCTAssertTrue(searchField.waitForExistence(timeout: 5))
    searchField.tap()
    sleep(1)

    // Switch to OpenLessKeyboard via globe long-press only if system keyboard keys are present
    let window = app.windows.firstMatch
    let globeCoord = window.coordinate(withNormalizedOffset: CGVector(dx: 0.08, dy: 0.945))
    if app.keys["a"].exists || app.keys["q"].exists {
      globeCoord.press(forDuration: 1.0)
      sleep(1)
      let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
      let itemInSB = springboard.staticTexts["OpenLess"].firstMatch
      let itemInApp = app.staticTexts["OpenLess"].firstMatch
      if itemInSB.waitForExistence(timeout: 2) {
        itemInSB.tap()
      } else if itemInApp.exists {
        itemInApp.tap()
      } else {
        window.coordinate(withNormalizedOffset: CGVector(dx: 0.14, dy: 0.78)).tap()
      }
      sleep(2)
    }

    capture("08-real-keyboard-idle")

    // Tap 'n' then 'i' for Rime Pinyin "ni"
    let nKey = window.coordinate(withNormalizedOffset: CGVector(dx: 0.68, dy: 0.805))
    let iKey = window.coordinate(withNormalizedOffset: CGVector(dx: 0.75, dy: 0.69))
    nKey.tap()
    usleep(300_000)
    iKey.tap()
    sleep(1)
    capture("09-real-keyboard-typing")

    // Commit first candidate ("你") directly from the crisp zero-dead-zone candidate strip
    window.coordinate(withNormalizedOffset: CGVector(dx: 0.23, dy: 0.637)).tap()
    sleep(1)
    capture("10-real-keyboard-committed")

    let committedValue = (searchField.value as? String) ?? ""
    XCTAssertTrue(
      committedValue.contains("你") || committedValue.contains("尼"),
      "Expected Rime candidate commit in searchField, got: \(committedValue)"
    )
    XCTAssertTrue(app.state == .runningForeground)
  }
}
