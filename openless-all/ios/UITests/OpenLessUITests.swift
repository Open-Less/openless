import XCTest

final class OpenLessUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
  }

  @MainActor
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
  private func installSimulatorKeyboard() {
    let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
    settings.launch()
    let add = settings.buttons.matching(NSPredicate(
      format: "label BEGINSWITH %@ OR label BEGINSWITH %@", "添加新键盘", "Add New Keyboard"
    )).firstMatch
    func tapRow(_ row: XCUIElement, name: String) {
      let ready = XCTNSPredicateExpectation(
        predicate: NSPredicate(format: "exists == true AND hittable == true"), object: row)
      if XCTWaiter.wait(for: [ready], timeout: 6) == .completed {
        row.tap()
        return
      }
      for _ in 0..<8 {
        if row.exists && row.isHittable {
          row.tap()
          return
        }
        if row.exists && row.frame.midY < settings.frame.midY {
          settings.swipeDown()
        } else {
          settings.swipeUp()
        }
      }
      capture("keyboard-setup-\(name)")
      XCTFail("Missing \(name) in Settings: \(settings.debugDescription)")
    }
    for labels in [["通用", "General"], ["键盘", "Keyboard"]] {
      let row = settings.cells.containing(NSPredicate(format: "label IN %@", labels)).firstMatch
      tapRow(row, name: labels[1])
    }
    tapRow(settings.cells["KEYBOARDS"], name: "Keyboards")
    let installed = settings.cells["app.openless.ios.keyboard"]
    if !installed.waitForExistence(timeout: 3) {
      tapRow(add, name: "AddKeyboard")
      let available = settings.cells.matching(NSPredicate(
        format: "identifier == %@ OR label BEGINSWITH %@", "app.openless.ios", "OpenLess"
      )).firstMatch
      tapRow(available, name: "OpenLess")
    }
    XCTAssertTrue(installed.waitForExistence(timeout: 12), settings.debugDescription)
    capture("07c-system-keyboards")
  }

  @MainActor
  func testRealOpenLessKeyboardExtensionCrispCandidatesAndTyping() throws {
    let app = XCUIApplication()
    #if targetEnvironment(simulator)
    if ProcessInfo.processInfo.environment["OPENLESS_INSTALL_TEST_KEYBOARD"] == "1" {
      installSimulatorKeyboard()
    }
    #endif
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
    let controls = app.descendants(matching: .any)
    let nKey = controls["keyboardKey-n"].firstMatch
    if !nKey.waitForExistence(timeout: 2) {
      let globe = app.buttons.matching(NSPredicate(
        format: "label IN %@", ["下一个键盘", "下一键盘", "切换输入法", "Next Keyboard", "Next keyboard"]
      )).firstMatch
      for _ in 0..<4 {
        let tutorial = app.staticTexts.matching(NSPredicate(
          format: "label IN %@", ["快速切换键盘", "Quickly Change Keyboards",
                                 "滑动手指将字母拼成词以快速键入。", "Slide your finger across the letters to type."]
        )).firstMatch
        if tutorial.exists {
          app.buttons.matching(NSPredicate(format: "label IN %@", ["继续", "Continue"])).firstMatch.tap()
        }
        guard globe.waitForExistence(timeout: 5) else { break }
        globe.press(forDuration: 1)
        let keyboard = controls.matching(NSPredicate(format: "label BEGINSWITH 'OpenLess'")).firstMatch
        if keyboard.waitForExistence(timeout: 2), keyboard.isHittable {
          keyboard.tap()
        } else if globe.isHittable {
          globe.tap()
        }
        if nKey.waitForExistence(timeout: 8) { break }
      }
    }
    guard nKey.waitForExistence(timeout: 4) else {
      capture("keyboard-not-selected")
      return XCTFail(app.debugDescription)
    }
    capture("08-real-keyboard-idle")
    nKey.tap()
    controls["keyboardKey-i"].firstMatch.tap()
    let candidate = controls["keyboardCandidate-0"].firstMatch
    XCTAssertTrue(candidate.waitForExistence(timeout: 3))
    capture("09-real-keyboard-typing")
    candidate.tap()
    capture("10-real-keyboard-committed")

    let committedValue = (searchField.value as? String) ?? ""
    XCTAssertTrue(
      committedValue.contains("你") || committedValue.contains("尼"),
      "Expected Rime candidate commit in searchField, got: \(committedValue)"
    )
    XCTAssertTrue(app.state == .runningForeground)
  }
}
