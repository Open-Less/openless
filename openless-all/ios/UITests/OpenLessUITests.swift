import XCTest
import OpenLessShared
import CoreFoundation
import UIKit

@MainActor
final class OpenLessUITests: XCTestCase {
  override func setUpWithError() throws {
    continueAfterFailure = false
    XCUIDevice.shared.orientation = .portrait
  }

  private func launch() -> XCUIApplication {
    let app = XCUIApplication()
    app.launch()
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 10))
    return app
  }

  func testLiquidGlassDockSearchAndVocabulary() {
    let app = XCUIApplication()
    app.launchArguments += ["-AppleLanguages", "(zh-Hans)", "-ol.ios.interfaceLanguage", "zh-Hans"]
    app.launch()

    let dock = app.descendants(matching: .any)["primaryDock"].firstMatch
    let fab = app.buttons["dockFAB"]
    XCTAssertTrue(fab.waitForExistence(timeout: 10))
    XCTAssertTrue(dock.exists)
    XCTAssertTrue(app.staticTexts["按住说话，松手即写"].exists)
    capture(app, name: "overview-liquid-glass")
    fab.tap()
    XCTAssertTrue(app.buttons["dockAction-market"].waitForExistence(timeout: 5), app.debugDescription)
    for id in ["market", "translation", "history"] {
      XCTAssertTrue(app.buttons["dockAction-\(id)"].exists)
    }
    capture(app, name: "global-quick-actions")
    app.buttons["dockAction-history"].tap()
    XCTAssertTrue(app.navigationBars["历史"].waitForExistence(timeout: 5))
    XCTAssertFalse(fab.exists)
    XCTAssertTrue(app.textFields.firstMatch.exists)
    capture(app, name: "history-bottom-search")
    goBack(in: app)

    app.buttons["dockTab-3"].tap()
    XCTAssertTrue(app.navigationBars["设置"].waitForExistence(timeout: 5))
    capture(app, name: "settings-root")
    app.buttons["搜索设置"].tap()
    let search = app.textFields.firstMatch
    XCTAssertTrue(search.waitForExistence(timeout: 3))
    search.tap()
    search.typeText("keyboard")
    XCTAssertTrue(app.buttons["settings-keyboard"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["settings-privacy"].exists)
    app.buttons["settings-keyboard"].tap()
    XCTAssertTrue(app.navigationBars["键盘设置"].waitForExistence(timeout: 5))
    goBack(in: app)
    XCTAssertTrue(app.buttons["关闭搜索"].waitForExistence(timeout: 5))
    app.buttons["关闭搜索"].tap()

    app.buttons["dockTab-1"].tap()
    let add = app.buttons["addVocabulary"]
    XCTAssertTrue(add.waitForExistence(timeout: 5))
    add.tap()
    let phrase = app.textFields["vocabularyPhrase"]
    XCTAssertTrue(phrase.waitForExistence(timeout: 5))
    let word = "UITest" + UUID().uuidString.prefix(8)
    phrase.tap()
    phrase.typeText(word)
    app.buttons["保存"].tap()
    let dismissed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == 0"), object: phrase)
    XCTAssertEqual(XCTWaiter.wait(for: [dismissed], timeout: 8), .completed, app.debugDescription)
    let entry = app.buttons[word]
    XCTAssertTrue(entry.waitForExistence(timeout: 8), app.debugDescription)
    capture(app, name: "vocabulary-after-core-save")
    entry.tap()
    XCTAssertTrue(app.buttons["删除词条"].waitForExistence(timeout: 5), app.debugDescription)
    app.buttons["删除词条"].tap()
    let undo = app.buttons["撤销"]
    XCTAssertTrue(undo.waitForExistence(timeout: 3))
    undo.tap()
    XCTAssertTrue(entry.waitForExistence(timeout: 5))
    entry.tap()
    app.buttons["删除词条"].tap()
  }

  func testKeyboardClipboardSearchAndInsert() {
    let app = XCUIApplication()
    app.launchArguments += ["-AppleLanguages", "(zh-Hans)", "-ol.ios.interfaceLanguage", "zh-Hans"]
    app.launch()
    installKeyboard(in: app, fullAccess: true)
    app.buttons["dockTab-3"].tap()
    let keyboardSettings = app.buttons["settings-keyboard"]
    show(keyboardSettings, in: app)
    keyboardSettings.tap()
    let editor = openEditor(app)
    selectOpenLess(app)
    restoreKeyboardToolbar(in: app)

    let openClipboard = app.buttons["keyboardClipboard"]
    XCTAssertTrue(openClipboard.waitForExistence(timeout: 8), app.debugDescription)
    openClipboard.tap()
    let importText = app.buttons["keyboardClipboardImport"]
    XCTAssertTrue(importText.waitForExistence(timeout: 5))
    let startingValue = editor.value as? String
    let suffix = UUID().uuidString.prefix(6)
    let first = "clipboard fox \(suffix)"
    let second = "clipboard fern \(suffix)"
    for text in [first, second] {
      UIPasteboard.general.string = text
      importText.tap()
      XCTAssertTrue(app.buttons.matching(identifier: "keyboardClipboardEntry")
        .matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch.waitForExistence(timeout: 8))
    }

    app.buttons["keyboardClipboardClose"].tap()
    XCTAssertTrue(openClipboard.waitForExistence(timeout: 5))
    openClipboard.tap()

    app.buttons["keyboardClipboardSearch"].tap()
    // Select the Latin layout for this query, regardless of the host keyboard's default.
    let language = app.buttons["keyboardLanguageToggle"]
    XCTAssertTrue(language.exists)
    if language.value as? String == "中" { language.tap() }
    for letter in "fox" { app.descendants(matching: .any)["keyboardKey-\(letter)"].firstMatch.tap() }
    XCTAssertTrue(app.staticTexts["keyboardClipboardQuery"].exists)
    app.buttons["keyboardClipboardSearchDone"].tap()
    XCTAssertEqual(editor.value as? String, startingValue)
    let entry = app.buttons.matching(identifier: "keyboardClipboardEntry")
      .matching(NSPredicate(format: "label CONTAINS %@", first)).firstMatch
    XCTAssertTrue(entry.waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons.matching(identifier: "keyboardClipboardEntry")
      .matching(NSPredicate(format: "label CONTAINS %@", second)).firstMatch.exists)
    let hittable = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hittable == true"), object: entry)
    XCTAssertEqual(XCTWaiter.wait(for: [hittable], timeout: 3), .completed,
      "Clipboard entry not hittable: frame=\(entry.frame) desc=\(entry.debugDescription)\n\(app.debugDescription)")
    entry.tap()
    expectValue(first, on: editor)
    capture(app, name: "keyboard-clipboard-pasted-to-host")
  }
  private func show(_ element: XCUIElement, in app: XCUIApplication, attempts: Int = 8) {
    for _ in 0..<attempts {
      if element.exists && element.isHittable {
        let frame = element.frame
        let tabBar = app.tabBars["primaryDock"]
        let bottom = tabBar.exists ? tabBar.frame.minY - 8 : app.frame.maxY - 8
        if frame.minY >= 95 && frame.maxY <= bottom { return }
      }
      app.swipeUp()
    }
    XCTAssertTrue(element.exists, "Missing element after scrolling: \(element)\n\(app.debugDescription)")
  }
  private func capture(_ app: XCUIApplication, name: String) {
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 3))
    // App-scoped screenshots in the iOS 27 simulator can be cropped using
    // stale portrait bounds after rotation. Capture the actual display.
    let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
    attachment.name = name
    attachment.lifetime = .keepAlways
    add(attachment)
  }
  private func expectValue(_ value: String, on element: XCUIElement) {
    let update = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", value), object: element)
    // Host text and keyboard actions cross process boundaries. This verifies
    // the eventual edit, not simulator responsiveness under competing builds.
    XCTAssertEqual(XCTWaiter.wait(for: [update], timeout: 30), .completed, element.debugDescription)
  }
  private func typePinyin(_ text: String, in app: XCUIApplication, startingWith prefix: String = "") {
    var original = prefix
    for letter in text {
      let key = app.buttons["keyboardKey-" + String(letter)]
      XCTAssertTrue(key.waitForExistence(timeout: 3))
      key.tap()
      original.append(letter)
      let candidates = app.scrollViews["keyboardCandidates"]
      let updated = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == 1 AND value == %@", original), object: candidates)
      XCTAssertEqual(XCTWaiter.wait(for: [updated], timeout: 3), .completed,
        "The single key tap must update composition before the next input. Expected: " + original)
    }
  }

  private func restoreKeyboardToolbar(in app: XCUIApplication) {
    let close = app.buttons["dismissKeyboardPredictions"]
    if close.exists && close.isHittable {
      XCTAssertGreaterThanOrEqual(close.frame.width, 44)
      XCTAssertGreaterThanOrEqual(close.frame.height, 44)
      close.tap()
    }
  }

  private func goBack(in app: XCUIApplication) {
    let back = app.navigationBars.descendants(matching: .any).matching(NSPredicate(
      format: "identifier == %@ OR label IN %@", "BackButton", ["返回", "Back"])).firstMatch
    if back.exists && back.isHittable {
      back.tap()
    } else {
      let leadingEdge = app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.35))
      let end = app.coordinate(withNormalizedOffset: CGVector(dx: 0.78, dy: 0.35))
      leadingEdge.press(forDuration: 0.05, thenDragTo: end)
    }
  }
  private func selectKeyboardMode(_ mode: String, in app: XCUIApplication) {
    restoreKeyboardToolbar(in: app)
    app.buttons[mode].tap()
  }
  private func openEditor(_ app: XCUIApplication) -> XCUIElement {
    let link = app.buttons["openKeyboardTrial"]
    show(link, in: app)
    link.tap()
    XCTAssertTrue(app.navigationBars["试用键盘"].waitForExistence(timeout: 5))
    let editor = app.textViews["keyboardTestEditor"]
    XCTAssertTrue(editor.waitForExistence(timeout: 5))
    editor.tap()
    return editor
  }
  private func keyboardModeEntry(in app: XCUIApplication) -> XCUIElement {
    app.buttons.matching(NSPredicate(format: "identifier IN %@",
      ["keyboardModePinyin", "keyboardLanguageToggle"])).firstMatch
  }
  private func selectOpenLess(_ app: XCUIApplication) {
    if keyboardModeEntry(in: app).waitForExistence(timeout: 3) { return }
    // iOS can cycle only recently used keyboards on a short tap. Prefer the
    // explicit input-method menu; retain cycling for runtimes that dismiss the
    // menu when a synthetic long press lifts.
    for _ in 0..<6 {
      // Fresh simulators show either the QuickPath or keyboard-switching
      // tutorial. The latter may stay English even in a Chinese test run.
      let tutorial = app.staticTexts.matching(NSPredicate(format:
        "label IN %@", ["滑动手指将字母拼成词以快速键入。", "Quickly Change Keyboards",
                       "快速切换键盘", "Slide your finger across the letters to type."])).firstMatch
      if tutorial.exists {
        app.buttons.matching(NSPredicate(format: "label IN %@", ["继续", "Continue"])).firstMatch.tap()
      }
      let next = app.buttons.matching(NSPredicate(format: "label IN %@", ["Next keyboard", "下一个键盘", "下一键盘", "切换输入法"])).firstMatch
      guard next.waitForExistence(timeout: 5) else {
        capture(app, name: "keyboard-not-visible-after-editor-focus")
        XCTFail(app.debugDescription); return
      }
      next.press(forDuration: 1)
      let openless = app.descendants(matching: .any).matching(NSPredicate(
        format: "label IN %@", ["OpenLess", "OpenLess — OpenLess"])).firstMatch
      if openless.waitForExistence(timeout: 1), openless.isHittable {
        openless.tap()
        if keyboardModeEntry(in: app).waitForExistence(timeout: 8) {
          capture(app, name: "selected-extension-surface")
          return
        }
      }
      next.tap()
      if keyboardModeEntry(in: app).waitForExistence(timeout: 5) {
        capture(app, name: "selected-extension-surface")
        return
      }
    }
    XCTFail(app.debugDescription)
  }

  private func installKeyboard(in app: XCUIApplication, fullAccess: Bool = false) {
    let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
    settings.launch()
    let add = settings.buttons.matching(NSPredicate(format: "label BEGINSWITH %@ OR label BEGINSWITH %@", "添加新键盘", "Add New Keyboard")).firstMatch
    if !add.exists {
      for _ in 0..<6 {
        if settings.navigationBars["设置"].exists || settings.navigationBars["Settings"].exists { break }
        goBack(in: settings)
      }
      for _ in 0..<4 { settings.swipeDown() }
      let route = [
        (row: ["通用", "General"], next: ["键盘", "Keyboard"]),
        (row: ["键盘", "Keyboard"], next: ["键盘", "Keyboards"]),
        (row: ["键盘", "Keyboards"], next: []),
      ]
      for step in route {
        for attempt in 0..<3 {
          let row = settings.cells.containing(NSPredicate(format: "label IN %@", step.row)).firstMatch
          if !row.exists || !row.isHittable { show(row, in: settings) }
          row.tap()
          // The middle screen is titled "Keyboards" on some iOS versions even
          // though its row in General is named "Keyboard". Follow the next row.
          let next = step.next.isEmpty ? add : settings.cells.containing(NSPredicate(
            format: "label IN %@", step.next)).firstMatch
          if next.waitForExistence(timeout: 5) { break }
          if attempt == 2 { XCTFail(settings.debugDescription); return }
          if !row.isHittable { goBack(in: settings) }
        }
      }
    }
    // The freshly installed extension first appears under the containing app's
    // identifier. Wait for the actual extension row before opening its settings.
    let keyboard = settings.cells["app.openless.ios.keyboard"]
    if !keyboard.exists {
      let addPage = settings.navigationBars.matching(NSPredicate(format:
        "identifier IN %@ OR label IN %@", ["添加新键盘", "Add New Keyboard"], ["添加新键盘", "Add New Keyboard"])).firstMatch
      if !addPage.exists {
        XCTAssertTrue(add.waitForExistence(timeout: 8))
        add.tap()
      }
      let installRow = settings.cells["app.openless.ios"]
      for _ in 0..<3 {
        guard !keyboard.exists else { break }
        for _ in 0..<10 {
          if installRow.exists && installRow.isHittable && installRow.frame.midY < settings.frame.maxY - 160 { break }
          settings.swipeUp()
        }
        XCTAssertTrue(installRow.exists && installRow.isHittable, settings.debugDescription)
        installRow.tap()
        if keyboard.waitForExistence(timeout: 12) { break }
        guard addPage.exists else { break }
      }
    }
    // Normalize persisted simulator preferences, not a physical device. A
    // previous manual run must not silently turn this into a Full Access test.
    XCTAssertTrue(keyboard.waitForExistence(timeout: 8), settings.debugDescription)
    let ready = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "hittable == true AND enabled == true"), object: keyboard)
    XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 5), .completed, settings.debugDescription)
    let access = settings.switches.firstMatch
    for _ in 0..<3 {
      keyboard.tap()
      if access.waitForExistence(timeout: 8) { break }
      // A freshly registered extension can leave Preferences on this list
      // after the first tap. Retry only this idempotent navigation, never input.
      guard add.exists, keyboard.exists, keyboard.isHittable else { break }
    }
    XCTAssertTrue(access.exists, settings.debugDescription)
    let desiredAccess = fullAccess ? "1" : "0"
    if access.value as? String != desiredAccess {
      // Prefer the nested switch over the enclosing accessibility row.
      if let toggle = settings.switches.allElementsBoundByIndex.first(where: { $0.frame.width < 100 && $0.isHittable }) {
        toggle.tap()
      } else { access.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)).tap() }
      if fullAccess, settings.alerts.firstMatch.waitForExistence(timeout: 2) {
        let allow = settings.alerts.buttons.matching(NSPredicate(format: "label IN %@", ["允许", "Allow"])).firstMatch
        XCTAssertTrue(allow.exists, settings.debugDescription)
        allow.tap()
      }
      let update = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value == %@", desiredAccess), object: access)
      XCTAssertEqual(XCTWaiter.wait(for: [update], timeout: 8), .completed, settings.debugDescription)
    }
    XCTAssertEqual(access.value as? String, desiredAccess)
    capture(settings, name: fullAccess ? "keyboard-full-access-on" : "keyboard-full-access-off")
    app.terminate()
    app.launch()
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 10))
  }

  func testDeveloperModeReloadStartsWithoutLLMAndCanExit() {
    let app = launch()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let version = app.buttons["appVersion"]
    show(version, in: app)
    version.tap(); version.tap(); version.tap()
    let unlock = app.alerts["开启开发者模式？"]
    XCTAssertTrue(unlock.waitForExistence(timeout: 3))
    unlock.buttons["重载并开启"].tap()
    XCTAssertTrue(app.buttons["prepareSpeech"].waitForExistence(timeout: 10))
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let developer = app.buttons["openDeveloperSettings"]
    show(developer, in: app)
    developer.tap()
    let pipeline = app.segmentedControls["pipelinePicker"]
    XCTAssertTrue(pipeline.waitForExistence(timeout: 10), app.debugDescription)
    XCTAssertEqual(app.switches["enablePolish"].value as? String, "0")
    XCTAssertTrue(app.buttons["addProvider-asr"].exists)
    XCTAssertTrue(app.buttons["addProvider-llm"].exists)
    XCTAssertFalse(app.staticTexts["developerError"].exists, app.debugDescription)
    capture(app, name: "developer-raw-defaults-real-core")
    app.buttons["savePipeline"].tap()
    let saved = XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: app.buttons["savePipeline"])
    XCTAssertEqual(XCTWaiter.wait(for: [saved], timeout: 5), .completed)
    XCTAssertFalse(app.staticTexts["developerError"].exists, app.debugDescription)
    let exit = app.buttons["exitDeveloperMode"]
    show(exit, in: app)
    exit.tap()
    XCTAssertTrue(app.buttons["prepareSpeech"].waitForExistence(timeout: 10))
    app.tabBars["primaryDock"].buttons["设置"].tap()
    XCTAssertFalse(app.buttons["openDeveloperSettings"].exists)
    capture(app, name: "developer-exit-reloaded-standard-mode")
  }

  func testFirstLaunchShowsHonestCapabilityState() {
    let app = launch()
    XCTAssertTrue(app.staticTexts["OpenLess"].waitForExistence(timeout: 10))
    capture(app, name: "home-redesigned")
    let prepare = app.buttons["prepareSpeech"]
    show(prepare, in: app)
    XCTAssertTrue(prepare.isEnabled, "Real Core must initialize before preparation")
    show(app.staticTexts["keyboardVoiceBoundary"], in: app)
    app.tabBars["primaryDock"].buttons["设置"].tap()
    XCTAssertTrue(app.navigationBars["设置"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["收集接口诊断（不启动小窗）"].exists, "Diagnostics belong on their own page")
    capture(app, name: "settings-redesigned")
  }
  func testHomeAndSettingsTextClippingAudit() throws {
    guard #available(iOS 17, *) else { throw XCTSkip("System accessibility audit requires iOS 17; layout remains native on iOS 16") }
    let app = launch()
    let prepare = app.buttons["prepareSpeech"]
    show(prepare, in: app)
    try app.performAccessibilityAudit(for: .textClipped)
    capture(app, name: "home-preparation-readable")
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let picker = app.buttons["appearancePicker"]
    show(picker, in: app)
    try app.performAccessibilityAudit(for: .textClipped)
    capture(app, name: "settings-values-readable")
  }

  func testHomeScrollingDoesNotPrepareOrRecord() {
    let app = launch()
    let prepare = app.buttons["prepareSpeech"]
    XCTAssertTrue(prepare.waitForExistence(timeout: 5))
    app.scrollViews.firstMatch.swipeUp()
    app.scrollViews.firstMatch.swipeDown()
    XCTAssertEqual(app.alerts.count, 0, "Scrolling must not request speech resources")
    XCTAssertTrue(prepare.isEnabled, "A scroll cannot begin preparation")
    XCTAssertFalse(app.staticTexts["正在聆听"].exists)
  }

  func testHistoryManagementRequiresConfirmation() {
    let app = launch()
    app.tabBars["primaryDock"].buttons["历史"].tap()
    let first = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "historyEntry-")).firstMatch
    let empty = app.staticTexts["暂无历史"]
    let ready = NSPredicate { _, _ in empty.exists || first.exists }
    XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: ready, object: app)], timeout: 10), .completed)
    let hadRecords = first.exists
    app.buttons["historyActions"].tap()
    let clear = app.buttons["清空历史"]
    XCTAssertTrue(clear.waitForExistence(timeout: 3))
    XCTAssertEqual(clear.isEnabled, hadRecords)
    if hadRecords {
      clear.tap()
      XCTAssertTrue(app.staticTexts["清空历史？"].waitForExistence(timeout: 3))
      app.buttons["取消"].tap()
      XCTAssertTrue(first.exists, "Cancelling must preserve actual history")
    }
  }
  func testProductLibraryNavigationDoesNotMutateUserData() {
    let app = launch()
    XCTAssertTrue(app.tabBars["primaryDock"].buttons["概览"].exists)
    let records = app.staticTexts["overviewRecords"]
    show(records, in: app)
    XCTAssertTrue(records.exists)
    let period = app.segmentedControls["overviewPeriod"]
    XCTAssertFalse(period.exists)
    XCTAssertFalse(app.staticTexts["overviewPeriodTotal"].exists)
    capture(app, name: "product-library-overview")
    app.tabBars["primaryDock"].buttons["历史"].tap()
    let menu = app.buttons["historyActions"]
    XCTAssertTrue(menu.waitForExistence(timeout: 5))
    menu.tap()
    XCTAssertTrue(app.buttons["刷新"].waitForExistence(timeout: 3))
    app.buttons["刷新"].tap()
    app.tabBars["primaryDock"].buttons["词典"].tap()
    let add = app.buttons["addVocabulary"]
    XCTAssertTrue(add.waitForExistence(timeout: 5))
    add.tap()
    XCTAssertTrue(app.textFields["vocabularyPhrase"].waitForExistence(timeout: 3))
    capture(app, name: "product-library-add-word-no-keyboard-required")
    app.buttons["取消"].tap()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let theme = app.buttons["openInterfacePreferences"]
    show(theme, in: app)
    XCTAssertTrue(theme.exists)
    let help = app.buttons["openHelp"]
    show(help, in: app)
    help.tap()
    XCTAssertTrue(app.navigationBars["帮助中心"].waitForExistence(timeout: 3))
    app.navigationBars.buttons.firstMatch.tap()
    let notes = app.buttons["openReleaseNotes"]
    show(notes, in: app)
    notes.tap()
    XCTAssertTrue(app.navigationBars["版本说明"].waitForExistence(timeout: 3))
    capture(app, name: "product-library-release-notes")
  }

  func testStyleAndAccountPagesExposeActualLocalState() {
    let app = launch()
    app.tabBars["styleDock"].buttons["dockStyles"].tap()
    let sections = app.tabBars["styleDock"].buttons["dockStyle-library"]
    XCTAssertTrue(sections.waitForExistence(timeout: 5))
    app.tabBars["styleDock"].buttons["dockStyle-library"].tap()
    XCTAssertTrue(app.navigationBars["我的风格"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.buttons["styleDetail-builtin.raw"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.staticTexts["stylesError"].exists)
    capture(app, name: "style-library-local-state")
    app.tabBars["styleDock"].buttons["dockStyle-market"].tap()
    XCTAssertTrue(app.navigationBars["风格市场"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.textFields["styleMarketQuery"].exists)
    XCTAssertFalse(app.buttons["styleMarketSearch"].exists)
    app.tabBars["styleDock"].buttons["dockStyle-translation"].tap()
    XCTAssertTrue(app.navigationBars["翻译目标"].waitForExistence(timeout: 5))
    let add = app.buttons["addTranslationTarget"]
    XCTAssertTrue(add.exists)
    add.tap()
    XCTAssertTrue(app.navigationBars["添加目标语言"].waitForExistence(timeout: 5))
    app.buttons["取消"].tap()
    app.tabBars["styleDock"].buttons["dockStyle-library"].tap()
    app.tabBars["primaryDock"].buttons["词典"].tap()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let account = app.buttons["openAccountSettings"]
    show(account, in: app)
    account.tap()
    XCTAssertTrue(app.navigationBars["我的主页"].waitForExistence(timeout: 5))
    let ready = NSPredicate { _, _ in
      app.staticTexts["accountSignedOut"].exists || app.staticTexts["accountUnverified"].exists || app.staticTexts["accountVerifiedLogin"].exists
    }
    XCTAssertEqual(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: ready, object: app)], timeout: 10), .completed)
    XCTAssertFalse(app.staticTexts["accountUserCode"].exists, "Opening settings must not begin OAuth")
    XCTAssertFalse(app.staticTexts["accountError"].exists)
    capture(app, name: "account-local-status-no-login-request")
  }

  func testDictionaryReferenceFiltersAndCancelPreserveData() {
    let app = launch()
    app.tabBars["primaryDock"].buttons["词典"].tap()
    for source in ["learned", "manual", "all"] {
      let filter = app.buttons["vocabularySource-\(source)"]
      XCTAssertTrue(filter.waitForExistence(timeout: 5)); filter.tap()
    }
    capture(app, name: "dictionary-video-reference-page")
    app.buttons["addVocabulary"].tap()
    XCTAssertTrue(app.textFields["vocabularyPhrase"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["saveVocabulary"].isEnabled)
    capture(app, name: "dictionary-compact-modal-empty")
    app.buttons["cancelVocabulary"].tap()
    XCTAssertTrue(app.buttons["addVocabulary"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.textFields["vocabularyPhrase"].exists)
  }

  func testTrialEditorShowsSoftwareKeyboardAfterRefocus() {
    let app = launch()
    let editor = openEditor(app)
    let visible = NSPredicate { _, _ in
      app.keyboards.firstMatch.exists || app.buttons["keyboardModeVoice"].exists
    }
    for _ in 0..<3 {
      let shown = XCTNSPredicateExpectation(predicate: visible, object: app)
      XCTAssertEqual(XCTWaiter.wait(for: [shown], timeout: 6), .completed, app.debugDescription)
      XCTAssertLessThan(editor.frame.height, app.frame.height * 0.65, "The software keyboard must occupy the editor's safe area")
      app.buttons["dismissTrialKeyboard"].tap()
      editor.tap()
    }
    let reopened = XCTNSPredicateExpectation(predicate: visible, object: app)
    XCTAssertEqual(XCTWaiter.wait(for: [reopened], timeout: 6), .completed, app.debugDescription)
    capture(app, name: "software-keyboard-after-restart")
    XCTAssertEqual(app.alerts.count, 0)
  }

  func testTypingDoesNotAskForMicrophone() {
    let app = launch()
    let editor = openEditor(app)
    if app.buttons["keyboardModeEnglish"].exists { selectKeyboardMode("keyboardModeEnglish", in: app) }
    editor.typeText("OpenLess 123")
    XCTAssertTrue((editor.value as? String)?.contains("OpenLess 123") == true)
    XCTAssertEqual(app.alerts.count, 0)
    XCTAssertFalse(app.tabBars["primaryDock"].buttons["设置"].exists, "No tab bar should overlap the editor")
    capture(app, name: "native-editor-no-tab-overlap")
    app.buttons["dismissTrialKeyboard"].tap()
    app.navigationBars.buttons.firstMatch.tap()
    XCTAssertTrue(app.tabBars["primaryDock"].buttons["设置"].waitForExistence(timeout: 5))
    app.tabBars["primaryDock"].buttons["设置"].tap()
    XCTAssertTrue(app.navigationBars["设置"].waitForExistence(timeout: 5))
  }
  func testKeyboardFullAccessAndConsistentModeHeight() {
    let app = launch()
    installKeyboard(in: app, fullAccess: true)
    verifyKeyboardStylesAndComposition(in: app)
  }

  /// For a dedicated QA device whose real keyboard/Full Access setup was already verified.
  func testKeyboardStylesAndCompositionWithInstalledKeyboard() {
    verifyKeyboardStylesAndComposition(in: launch())
  }

  func testTypingCandidateHeaderWithInstalledKeyboard() {
    verifyKeyboardStylesAndComposition(in: launch(), checkStyles: false)
  }

  private func verifyKeyboardStylesAndComposition(in app: XCUIApplication, checkStyles: Bool = true) {
    let editor = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModeVoice", in: app)
    let top = app.buttons["keyboardModeVoice"].frame.minY
    let picker = app.buttons["keyboardStylePicker"]
    XCTAssertTrue(picker.isHittable, app.debugDescription)
    XCTAssertGreaterThan(picker.frame.width, 60)
    if checkStyles {
      picker.tap()
      XCTAssertTrue(app.buttons["原文"].firstMatch.waitForExistence(timeout: 3), app.debugDescription)
      XCTAssertEqual(app.buttons.matching(NSPredicate(format: "label == %@", "原文")).count, 1)
      let light = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "轻度润色")).firstMatch
      XCTAssertTrue(light.waitForExistence(timeout: 3), app.debugDescription)
      capture(app, name: "build3-style-catalog-with-setup-state")
      light.tap()
      expectValue("轻度润色", on: picker)
      picker.tap()
      app.buttons["原文"].firstMatch.tap()
    }
    capture(app, name: "feedback-voice-transparent-mark-style-button")
    for mode in ["keyboardModeEnglish", "keyboardModePinyin", "keyboardModeVoice"] {
      selectKeyboardMode(mode, in: app)
      XCTAssertEqual(app.buttons["keyboardModeVoice"].frame.minY, top, accuracy: 1, "Mode switches must not grow the keyboard")
      XCTAssertLessThanOrEqual(editor.frame.maxY, top)
      if mode != "keyboardModeVoice" {
        XCTAssertLessThanOrEqual(app.buttons["keyboardReturn"].frame.maxY, top + 282.5,
          "The complete bottom key row must fit inside the fixed content viewport")
        if mode == "keyboardModeEnglish" {
          XCTAssertTrue(picker.isHittable, "Typing mode must also expose the style button before composition")
          app.buttons["keyboardKey-o"].tap(); app.buttons["keyboardKey-k"].tap()
          XCTAssertTrue((editor.value as? String)?.lowercased().contains("ok") == true)
          XCTAssertFalse(app.buttons["keyboardBrand"].isHittable)
          XCTAssertFalse(app.buttons["keyboardModeEnglish"].isHittable)
          let candidates = app.scrollViews["keyboardCandidates"]
          XCTAssertTrue(candidates.exists, app.debugDescription)
          XCTAssertEqual(candidates.frame.minY, top, accuracy: 1)
          capture(app, name: "build3-english-header-candidates")
          app.buttons["keyboardSpace"].tap()
          restoreKeyboardToolbar(in: app)
          XCTAssertTrue(app.buttons["keyboardBrand"].waitForExistence(timeout: 3))
        } else {
          for letter in ["n", "i", "h", "a", "o"] { app.buttons[letter].firstMatch.tap() }
          XCTAssertTrue(app.buttons["你好"].waitForExistence(timeout: 3))
          XCTAssertFalse(app.buttons["keyboardBrand"].isHittable)
          XCTAssertFalse(app.buttons["keyboardModePinyin"].isHittable)
          capture(app, name: "build3-pinyin-header-candidates")
          app.buttons["你好"].tap()
          restoreKeyboardToolbar(in: app)
          XCTAssertTrue(app.buttons["keyboardBrand"].waitForExistence(timeout: 3))
          XCTAssertTrue((editor.value as? String)?.contains("你好") == true)
        }
      }
      capture(app, name: "feedback-height-" + mode)
    }
    app.buttons["speakButton"].firstMatch.tap()
    XCTAssertFalse(app.staticTexts["设置 → OpenLess 键盘 → 允许完全访问\n仅语音需要此权限"].exists, app.debugDescription)
    XCTAssertFalse(app.staticTexts["语音需要“允许完全访问”\n基础打字不受影响"].exists, app.debugDescription)
    capture(app, name: "feedback-full-access-record-action")
  }

  func testKeyboardExtensionInputsChineseAndEnglishWithoutFullAccess() {
    let app = launch()
    installKeyboard(in: app)
    let editor = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModeVoice", in: app)
    capture(app, name: "voice-panel-official-brand")
    app.buttons["speakButton"].firstMatch.tap()
    XCTAssertTrue(app.staticTexts["设置 → OpenLess 键盘 → 允许完全访问\n仅语音需要此权限"].waitForExistence(timeout: 3), app.debugDescription)
    XCTAssertEqual(app.alerts.count, 0)
    selectKeyboardMode("keyboardModePinyin", in: app)
    XCTAssertLessThanOrEqual(editor.frame.maxY, app.buttons["keyboardModeVoice"].frame.minY)
    let q = app.buttons["q"].firstMatch
    let a = app.buttons["a"].firstMatch
    XCTAssertGreaterThan(a.frame.minX, q.frame.minX + 10, "The home row must be staggered")
    XCTAssertEqual(a.frame.width, q.frame.width, accuracy: 1, "Letter widths must not grow on shorter rows")
    for letter in ["n", "i", "h", "a", "o"] { app.buttons[letter].firstMatch.tap() }
    XCTAssertTrue(app.buttons["你好"].waitForExistence(timeout: 4), app.debugDescription)
    capture(app, name: "pinyin-candidates-staggered-rows")
    app.buttons["你好"].tap()
    XCTAssertTrue((editor.value as? String)?.contains("你好") == true)
    selectKeyboardMode("keyboardModeEnglish", in: app)
    for letter in ["h", "e", "l", "l", "o"] { app.buttons[letter].firstMatch.tap() }
    XCTAssertTrue((editor.value as? String)?.lowercased().contains("你好hello") == true, app.debugDescription)
    XCTAssertGreaterThan(app.buttons["keyboardSpace"].frame.width, app.buttons["keyboardReturn"].frame.width * 1.4)
    capture(app, name: "english-keyboard-redesigned")
    app.buttons["keyboardSpace"].tap()
    selectKeyboardMode("keyboardModePinyin", in: app)
    for _ in 0..<5 {
      // Reopening honors voice-first preferences; enter typing before dismissing.
      selectKeyboardMode("keyboardModePinyin", in: app)
      app.buttons["收起键盘"].tap()
      editor.tap()
      guard app.buttons["keyboardModeVoice"].waitForExistence(timeout: 8) else {
        capture(app, name: "keyboard-reopen-failure")
        XCTFail(app.debugDescription)
        return
      }
    }
    let systemDictation = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] %@ OR label CONTAINS %@", "dictat", "听写"))
    // iOS can retain a disabled, visually hidden dictation element in AX.
    // Its count is not a visibility test; also retain the full-screen proof.
    for button in systemDictation.allElementsBoundByIndex {
      XCTAssertFalse(button.isHittable, app.debugDescription)
      XCTAssertFalse(button.isEnabled)
    }
    capture(app, name: "keyboard-bottom-after-reopen")
    app.buttons["dismissTrialKeyboard"].tap()
    app.navigationBars.buttons.firstMatch.tap()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    XCTAssertTrue(app.navigationBars["设置"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 3))
  }

  func testOfflineNextWordAndChineseContinuation() {
    let app = launch()
    installKeyboard(in: app)
    let editor = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModeEnglish", in: app)
    for letter in ["t", "h", "a", "n", "k"] { app.buttons["keyboardKey-" + letter].tap() }
    app.buttons["keyboardSpace"].tap()
    let you = app.scrollViews["keyboardCandidates"].buttons["you"]
    XCTAssertTrue(you.waitForExistence(timeout: 3), app.debugDescription)
    capture(app, name: "offline-english-next-word-after-space")
    you.tap()
    XCTAssertTrue((editor.value as? String)?.lowercased().contains("thank you ") == true, app.debugDescription)
    selectKeyboardMode("keyboardModePinyin", in: app)
    for letter in ["n", "i", "h", "a", "o"] { app.buttons[letter].firstMatch.tap() }
    app.scrollViews["keyboardCandidates"].buttons["你好"].tap()
    let continuation = app.scrollViews["keyboardCandidates"].buttons["吗"]
    XCTAssertTrue(continuation.waitForExistence(timeout: 3), app.debugDescription)
    capture(app, name: "offline-chinese-continuation-after-commit")
    continuation.tap()
    XCTAssertTrue((editor.value as? String)?.contains("你好吗") == true, app.debugDescription)
    XCTAssertFalse((editor.value as? String)?.contains("你好你好吗") == true)
    selectKeyboardMode("keyboardModeVoice", in: app)
    XCTAssertTrue(app.buttons["speakButton"].firstMatch.isHittable)
  }
  func testSymbolsReturnAndCompositionSwitch() {
    let app = launch()
    installKeyboard(in: app)
    let editor = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModePinyin", in: app)
    typePinyin("openless", in: app)
    XCTAssertFalse(app.buttons["keyboardRawInputCandidate"].exists,
      "Keep Chinese candidates; original English is confirmed with Return.")
    app.buttons["keyboardReturn"].tap()
    expectValue("openless", on: editor)
    app.buttons["keyboardReturn"].tap()
    expectValue("openless\n", on: editor)
    typePinyin("nihao", in: app)
    XCTAssertTrue(app.buttons["你好"].waitForExistence(timeout: 3))
    app.buttons["你好"].tap()
    expectValue("openless\n你好", on: editor)
    selectKeyboardMode("keyboardModeVoice", in: app)
    let at = app.buttons["keyboardAt"]
    XCTAssertTrue(at.waitForExistence(timeout: 3))
    XCTAssertTrue(at.isHittable)
    XCTAssertGreaterThanOrEqual(at.frame.width, 44)
    at.tap()
    expectValue("openless\n你好@", on: editor)
    capture(app, name: "build11-reference-voice-at")
    selectKeyboardMode("keyboardModePinyin", in: app)
    capture(app, name: "build11-reference-pinyin")
  }

  func testSingleKeyboardExperiencePersistsAndKeepsTypingOnDeniedHold() {
    var app = launch()
    installKeyboard(in: app, fullAccess: true)
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let picker = app.buttons["keyboardExperiencePicker"]
    show(picker, in: app); picker.tap()
    app.buttons["单一键盘"].firstMatch.tap()
    XCTAssertTrue(app.buttons["keyboardOutputLanguagePicker"].exists)
    XCTAssertFalse(app.buttons["spaceHoldPicker"].exists)
    app.terminate(); app = launch()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    show(app.buttons["keyboardExperiencePicker"], in: app)
    XCTAssertTrue(app.buttons["keyboardOutputLanguagePicker"].exists)
    app.tabBars["primaryDock"].buttons["概览"].tap()
    let editor = openEditor(app)
    selectOpenLess(app)
    let toggle = app.buttons["keyboardLanguageToggle"]
    XCTAssertTrue(toggle.waitForExistence(timeout: 10))
    XCTAssertFalse(app.buttons["keyboardModeVoice"].exists)
    XCTAssertFalse(app.buttons["speakButton"].exists)
    if toggle.value as? String != "English" { toggle.tap() }
    for key in "ssqw" { app.buttons["keyboardKey-" + String(key)].tap() }
    let typed = editor.value as? String ?? ""
    XCTAssertEqual(typed.lowercased(), "ssqw")
    let space = app.buttons["keyboardSpace"]
    XCTAssertGreaterThan(space.frame.width, 85)
    XCTAssertLessThanOrEqual(space.frame.height, 60)
    space.tap(); expectValue(typed + " ", on: editor)
    space.press(forDuration: 0.5)
    expectValue(typed + " ", on: editor)
    XCTAssertTrue(toggle.exists)
    XCTAssertFalse(app.buttons["speakButton"].exists)
    capture(app, name: "single-keyboard-english")
    toggle.tap()
    XCTAssertEqual(toggle.value as? String, "中文全拼")
    capture(app, name: "single-keyboard-chinese")
    app.buttons["keyboardNumbers"].tap()
    XCTAssertTrue(app.buttons["keyboardLetters"].waitForExistence(timeout: 3))
    app.buttons["keyboardLetters"].tap()
    app.terminate(); app = launch()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let restored = app.buttons["keyboardExperiencePicker"]
    show(restored, in: app); restored.tap()
    app.buttons["语音优先"].firstMatch.tap()
    XCTAssertTrue(app.buttons["spaceHoldPicker"].exists)
    app.tabBars["primaryDock"].buttons["概览"].tap()
    _ = openEditor(app)
    selectOpenLess(app)
    restoreKeyboardToolbar(in: app)
    XCTAssertTrue(app.buttons["keyboardModeVoice"].waitForExistence(timeout: 5))
  }

  func testSystemStyleBottomRowAndCandidateExpansion() {
    let app = launch()
    installKeyboard(in: app, fullAccess: true)
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let picker = app.buttons["keyboardExperiencePicker"]
    show(picker, in: app); picker.tap()
    app.buttons["单一键盘"].firstMatch.tap()
    app.tabBars["primaryDock"].buttons["概览"].tap()
    let editor = openEditor(app)
    selectOpenLess(app)
    let language = app.buttons["keyboardLanguageToggle"]
    XCTAssertTrue(language.waitForExistence(timeout: 8))
    let numbers = app.buttons["keyboardNumbers"]
    let space = app.buttons["keyboardSpace"]
    let primary = app.buttons["keyboardReturn"]
    XCTAssertLessThan(numbers.frame.midX, language.frame.midX)
    XCTAssertLessThan(language.frame.maxX, space.frame.minX + 4)
    XCTAssertLessThan(space.frame.maxX, primary.frame.minX + 4)
    XCTAssertEqual(language.frame.width, numbers.frame.width, accuracy: 2)
    XCTAssertGreaterThan(space.frame.width, primary.frame.width * 1.8)
    if language.value as? String == "English" { language.tap() }
    capture(app, name: "system-style-bottom-row-chinese")
    typePinyin("nihao", in: app)
    let expand = app.buttons["keyboardExpandCandidates"]
    XCTAssertTrue(expand.waitForExistence(timeout: 5))
    expand.tap()
    XCTAssertTrue(app.scrollViews["keyboardExpandedCandidates"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["keyboardKey-q"].exists)
    capture(app, name: "expanded-chinese-candidates")
    let chosen = app.buttons["expandedCandidate-0"]
    XCTAssertTrue(chosen.waitForExistence(timeout: 5))
    let word = chosen.label
    chosen.tap()
    expectValue(word, on: editor)
    XCTAssertFalse(app.scrollViews["keyboardExpandedCandidates"].exists)
    XCTAssertTrue(app.buttons["keyboardKey-q"].exists)
    language.tap()
    XCTAssertEqual(language.value as? String, "English")
    app.buttons["keyboardKey-h"].tap()
    app.buttons["keyboardKey-e"].tap()
    let englishExpand = app.buttons["keyboardExpandCandidates"]
    XCTAssertTrue(englishExpand.waitForExistence(timeout: 5))
    englishExpand.tap()
    let englishCandidate = app.buttons["expandedCandidate-1"]
    XCTAssertTrue(englishCandidate.waitForExistence(timeout: 5))
    let completion = englishCandidate.label
    englishCandidate.tap()
    expectValue(word + completion + " ", on: editor)
    XCTAssertTrue(language.exists)
    capture(app, name: "system-style-bottom-row-english")
  }

  func testSingleKeyboardCompactLayout() {
    let app = launch()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let picker = app.buttons["keyboardExperiencePicker"]
    show(picker, in: app); picker.tap()
    app.buttons["单一键盘"].firstMatch.tap()
    app.tabBars["primaryDock"].buttons["概览"].tap()
    _ = openEditor(app)
    selectOpenLess(app)
    XCTAssertTrue(app.buttons["keyboardLanguageToggle"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.buttons["keyboardStylePicker"].exists)
    XCTAssertTrue(app.buttons["keyboardOutputLanguage"].exists)
    XCTAssertGreaterThanOrEqual(app.buttons["keyboardInlineVoice"].frame.width, 44)
    XCTAssertFalse(app.staticTexts["keyboardTypingHint"].exists)
    let space = app.buttons["keyboardSpace"]
    let brand = app.buttons["keyboardBrand"]
    XCTAssertLessThan(space.frame.maxY - brand.frame.minY, 265)
    XCTAssertGreaterThan(space.frame.width, 85)
    capture(app, name: "single-keyboard-final-portrait")
    XCUIDevice.shared.orientation = .landscapeLeft
    defer { XCUIDevice.shared.orientation = .portrait }
    XCTAssertTrue(space.waitForExistence(timeout: 5))
    XCTAssertLessThan(space.frame.maxY - brand.frame.minY, 225)
    capture(app, name: "single-keyboard-final-landscape")
  }

  func testConfiguredSpaceKeyTouch() {
    let app = launch()
    let editor = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModeEnglish", in: app)
    let space = app.buttons["keyboardSpace"]
    XCTAssertTrue(space.label.contains("按住说话"), space.debugDescription)
    XCTAssertGreaterThan(space.frame.width, 80)
    XCTAssertGreaterThan(space.frame.height, 30)
    capture(app, name: "space-native-frame")
    XCTAssertTrue(space.isHittable, space.debugDescription)
    app.buttons["keyboardKey-x"].tap()
    let typed = editor.value as? String ?? ""
    space.tap()
    expectValue(typed + " ", on: editor)
    space.press(forDuration: 0.5)
    XCTAssertTrue(app.buttons["speakButton"].waitForExistence(timeout: 5))
    expectValue(typed + " ", on: editor)
    capture(app, name: "space-touch-verified")
  }

  func testSpaceVoiceShortTapAndRapidTyping() {
    let app = launch()
    installKeyboard(in: app, fullAccess: true)
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let picker = app.buttons["spaceHoldPicker"]
    show(picker, in: app)
    picker.tap()
    app.buttons["按住录音"].firstMatch.tap()
    app.tabBars["primaryDock"].buttons["概览"].tap()
    let editor = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModeEnglish", in: app)
    // Consecutive identical/adjacent keys must produce one character per tap.
    for key in "ssddqwwe" { app.buttons["keyboardKey-" + String(key)].tap() }
    let typed = editor.value as? String ?? ""
    XCTAssertEqual(typed.lowercased(), "ssddqwwe")
    app.buttons["keyboardSpace"].tap()
    expectValue(typed + " ", on: editor)
    app.buttons["keyboardSpace"].press(forDuration: 0.5)
    XCTAssertTrue(app.buttons["speakButton"].waitForExistence(timeout: 5))
    expectValue(typed + " ", on: editor)
    XCTAssertFalse(app.otherElements["spaceVoiceOverlay"].exists,
      "A denied hold does not fabricate an active recording or insert a trailing space.")
    capture(app, name: "space-voice-needs-activation")
  }

  func testVoiceKeyboardReferenceLayout() {
    let app = launch()
    _ = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModeVoice", in: app)
    let at = app.buttons["keyboardAt"]
    XCTAssertTrue(at.waitForExistence(timeout: 5))
    let primary = app.buttons["keyboardVoiceReturn"]
    XCTAssertLessThan(abs(primary.frame.midX - app.frame.midX), 8,
      "The primary action stays centered between the two bottom edit controls.")
    capture(app, name: "build11-final-voice-layout")
    selectKeyboardMode("keyboardModePinyin", in: app)
    capture(app, name: "build11-final-pinyin-layout")
  }

  func testKeyboardHeightPreferenceSurvivesRelaunch() {
    var app = launch()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    let slider = app.sliders["keyboardHeightSlider"]
    show(slider, in: app)
    slider.adjust(toNormalizedSliderPosition: 0)
    XCTAssertTrue(app.staticTexts["90%"].waitForExistence(timeout: 3))
    app.terminate()
    app = launch()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    show(app.sliders["keyboardHeightSlider"], in: app)
    XCTAssertTrue(app.staticTexts["90%"].waitForExistence(timeout: 3))
    app.buttons["resetKeyboardHeight"].tap()
    XCTAssertTrue(app.staticTexts["100%"].waitForExistence(timeout: 3))
    capture(app, name: "build11-height-preference")
  }
  func testKeyboardLandscapeAndRepeatedModeChanges() {
    let app = launch()
    installKeyboard(in: app)
    let editor = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModeEnglish", in: app)
    XCUIDevice.shared.orientation = .landscapeLeft
    defer { XCUIDevice.shared.orientation = .portrait }
    let wide = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in app.frame.width > app.frame.height }, object: app)
    XCTAssertEqual(XCTWaiter.wait(for: [wide], timeout: 5), .completed)
    for _ in 0..<6 {
      selectKeyboardMode("keyboardModeVoice", in: app)
      selectKeyboardMode("keyboardModeEnglish", in: app)
    }
    for letter in ["h", "i"] { app.buttons[letter].firstMatch.tap() }
    XCTAssertEqual(editor.value as? String, "hi")
    XCTAssertGreaterThan(editor.frame.height, 25, "Landscape editor must retain a usable line")
    XCTAssertLessThanOrEqual(editor.frame.maxY, app.buttons["keyboardModeVoice"].frame.minY)
    capture(app, name: "landscape-staggered-keyboard")
    selectKeyboardMode("keyboardModeVoice", in: app)
    capture(app, name: "landscape-voice-panel")
  }

  func testCapsLockCursorAndVoiceSwipe() {
    let app = launch()
    installKeyboard(in: app)
    let editor = openEditor(app)
    selectOpenLess(app)
    selectKeyboardMode("keyboardModeEnglish", in: app)
    let shift = app.buttons["切换大小写"]
    shift.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).doubleTap()
    expectValue("大写锁定", on: shift)
    app.buttons["keyboardKey-a"].tap()
    app.buttons["keyboardKey-b"].tap()
    XCTAssertEqual(editor.value as? String, "AB")
    shift.tap()
    expectValue("小写", on: shift)
    app.buttons["keyboardKey-c"].tap()
    let space = app.buttons["keyboardSpace"]
    let start = space.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    // KeyboardKit's standard long-press delay is 0.5s, not the old custom 0.35s.
    start.press(forDuration: 0.65, thenDragTo: start.withOffset(CGVector(dx: -32, dy: 0)))
    app.buttons["keyboardKey-x"].tap()
    let text = editor.value as? String ?? ""
    XCTAssertEqual(text.count, 4, "Cursor mode must not insert an accidental space")
    XCTAssertNotEqual(text, "ABcx", "Holding space must actually move the insertion point")
    XCTAssertTrue(text.contains("x"))
    capture(app, name: "caps-lock-and-space-cursor")
    selectKeyboardMode("keyboardModeVoice", in: app)
    let y = app.buttons["keyboardModeVoice"].frame.maxY + 24
    let from = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.width * 0.85, dy: y))
    let to = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: app.frame.width * 0.15, dy: y))
    from.press(forDuration: 0.05, thenDragTo: to)
    XCTAssertTrue(app.buttons["keyboardKey-q"].waitForExistence(timeout: 3), "Swipe the voice background, not just its toolbar")
    XCTAssertTrue(app.buttons["keyboardModeEnglish"].isSelected)
    XCTAssertEqual(app.alerts.count, 0)
    capture(app, name: "voice-swipe-to-typing")
  }

  func testPermissionCallbackDoesNotCrashOrStartRecording() {
    let app = launch()
    let prepare = app.buttons["prepareSpeech"]
    show(prepare, in: app)
    prepare.tap()
    let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    var deniedNewPrompt = false
    for _ in 0..<3 {
      if system.alerts.firstMatch.waitForExistence(timeout: 1) {
        let deny = system.alerts.buttons.matching(NSPredicate(format: "label IN %@", ["不允许", "不允許", "Don't Allow"])).firstMatch
        if deny.exists { deny.tap(); deniedNewPrompt = true }
      }
      if app.alerts.buttons["暂不下载"].exists { app.alerts.buttons["暂不下载"].tap() }
    }
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 5))
    XCTAssertTrue(app.staticTexts["OpenLess"].exists)
    if deniedNewPrompt {
      XCTAssertTrue(app.buttons["openSpeechSettings"].exists, "Denied authorization must offer a settings route")
    }
    XCTAssertFalse(app.staticTexts["正在录音"].exists)
    capture(app, name: "permission-callback-survived")
  }
  func testConsumerSettingsHideEngineeringDiagnostics() {
    let app = launch()
    app.tabBars["primaryDock"].buttons["设置"].tap()
    show(app.buttons["appVersion"], in: app)
    XCTAssertFalse(app.buttons["openDiagnostics"].exists)
    XCTAssertFalse(app.buttons["收集接口诊断（不启动小窗）"].exists)
    XCTAssertEqual(app.alerts.count, 0)
  }

  func testDockRoundTripsAndStyleCardsStayResponsive() {
    let app = launch()
    for index in 0..<12 {
      app.tabBars["styleDock"].buttons["dockStyles"].tap()
      let library = app.tabBars["styleDock"].buttons["dockStyle-library"]
      XCTAssertTrue(library.waitForExistence(timeout: 3))
      library.tap()
      let detail = app.buttons["styleDetail-builtin.raw"]
      XCTAssertTrue(detail.waitForExistence(timeout: 5))
      XCTAssertFalse(app.buttons["styleManage-builtin.raw"].exists)
      let use = app.buttons["styleUse-builtin.raw"]
      XCTAssertTrue(use.exists)
      XCTAssertTrue(["使用此风格", "当前使用"].contains(use.label))
      if index == 0 { capture(app, name: "consumer-style-cards") }
      detail.tap()
      XCTAssertTrue(app.navigationBars["风格详情"].waitForExistence(timeout: 3))
      XCTAssertTrue(app.buttons["styleActivate-builtin.raw"].exists)
      app.navigationBars.buttons.firstMatch.tap()
      app.tabBars["styleDock"].buttons["dockStyle-translation"].tap()
      XCTAssertTrue(app.buttons["addTranslationTarget"].waitForExistence(timeout: 3))
      app.tabBars["primaryDock"].buttons["词典"].tap()
      XCTAssertTrue(app.buttons["searchVocabulary"].waitForExistence(timeout: 3))
      XCTAssertTrue(app.tabBars["primaryDock"].buttons["概览"].exists)
      XCTAssertTrue(app.tabBars["primaryDock"].buttons["历史"].exists)
      XCTAssertTrue(app.tabBars["primaryDock"].buttons["设置"].exists)
      XCTAssertTrue(app.tabBars["primaryDock"].buttons["词典"].isSelected)
    }
    capture(app, name: "consumer-dock-restored-dictionary")
    app.tabBars["primaryDock"].buttons["设置"].tap()
    XCTAssertTrue(app.buttons["openAccountSettings"].waitForExistence(timeout: 3))
    capture(app, name: "consumer-settings-profile")
  }
  func testNativeDockPressDragAndBottomActions() {
    let app = launch()
    let home = app.tabBars["primaryDock"].buttons["概览"]
    let settings = app.tabBars["primaryDock"].buttons["设置"]
    XCTAssertTrue(home.waitForExistence(timeout: 5))
    home.press(forDuration: 0.6, thenDragTo: settings)
    XCTAssertTrue(app.navigationBars["设置"].waitForExistence(timeout: 4))
    let version = app.buttons["appVersion"]
    show(version, in: app)
    XCTAssertTrue(version.isHittable)
    XCTAssertLessThan(version.frame.maxY, settings.frame.minY, "Version must be fully above the dock")
    version.tap(); version.tap(); version.tap()
    XCTAssertTrue(app.alerts.firstMatch.waitForExistence(timeout: 3))
    XCTAssertTrue(["开启开发者模式？", "退出开发者模式？"].contains(app.alerts.firstMatch.label))
    app.alerts.buttons["取消"].tap()
    capture(app, name: "settings-bottom-fully-reachable")
    app.tabBars["styleDock"].buttons["dockStyles"].tap()
    let mine = app.tabBars["styleDock"].buttons["dockStyle-library"]
    let translation = app.tabBars["styleDock"].buttons["dockStyle-translation"]
    XCTAssertTrue(mine.waitForExistence(timeout: 5))
    capture(app, name: "style-dock-first-expansion")
    mine.press(forDuration: 0.6, thenDragTo: translation)
    XCTAssertTrue(app.navigationBars["翻译目标"].waitForExistence(timeout: 4))
    translation.press(forDuration: 0.6, thenDragTo: mine)
    XCTAssertTrue(app.navigationBars["我的风格"].waitForExistence(timeout: 4))
    app.buttons["styleDetail-builtin.raw"].tap()
    let use = app.buttons["styleActivate-builtin.raw"]
    XCTAssertTrue(use.waitForExistence(timeout: 5))
    XCTAssertLessThan(use.frame.maxY, mine.frame.minY, "Style action must never sit under the dock")
    capture(app, name: "style-action-above-dock")
    app.tabBars["primaryDock"].buttons["词典"].tap()
    app.tabBars["primaryDock"].buttons["历史"].tap()
    capture(app, name: "main-dock-restored-titles")
  }

  func testStyleCanBeSelectedDirectlyOnItsCard() throws {
    let app = launch()
    app.tabBars["styleDock"].buttons["dockStyles"].tap()
    let cards = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "styleUse-"))
    let current = cards.matching(NSPredicate(format: "label == %@", "当前使用")).firstMatch
    XCTAssertTrue(current.waitForExistence(timeout: 6))
    let originalID = current.identifier
    let target = try XCTUnwrap(cards.allElementsBoundByIndex.first { $0.isHittable && $0.isEnabled })
    let targetID = target.identifier
    target.tap()
    let changed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", "当前使用"), object: app.buttons[targetID])
    let result = XCTWaiter.wait(for: [changed], timeout: 8)
    capture(app, name: "style-card-direct-selection")
    let original = app.buttons[originalID]
    if original.exists && original.isEnabled { original.tap() }
    let restored = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", "当前使用"), object: original)
    XCTAssertEqual(XCTWaiter.wait(for: [restored], timeout: 8), .completed)
    XCTAssertEqual(result, .completed)
  }

  func testSearchSurfacesFilterAndDictionaryCollapses() {
    let app = launch()
    app.tabBars["primaryDock"].buttons["dockTab-3"].tap()
    XCTAssertTrue(app.buttons["vocabularySource-learned"].waitForExistence(timeout: 5))
    app.buttons["searchVocabulary"].firstMatch.tap()
    let dictionary = app.textFields["vocabularySearch"]
    XCTAssertTrue(dictionary.waitForExistence(timeout: 5))
    dictionary.typeText("zzzznoentry")
    XCTAssertTrue(app.staticTexts["没有匹配的词条"].waitForExistence(timeout: 5))
    capture(app, name: "dictionary-native-search-single-surface")
    app.buttons["searchVocabulary"].firstMatch.tap()
    XCTAssertFalse(dictionary.exists)
    XCTAssertTrue(app.buttons["vocabularySource-learned"].exists)
    capture(app, name: "dictionary-reference-filters-restored")
    app.tabBars["styleDock"].buttons["dockStyles"].tap()
    let styles = app.textFields["installedStyleQuery"]
    XCTAssertTrue(styles.waitForExistence(timeout: 5))
    styles.tap(); styles.typeText("zzzznostyle")
    XCTAssertTrue(app.staticTexts["没有匹配的风格，试试其他关键词。"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["styleDetail-builtin.raw"].exists)
    styles.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 11) + "\n")
    XCTAssertTrue(app.buttons["styleDetail-builtin.raw"].waitForExistence(timeout: 5))
    capture(app, name: "styles-native-search-single-surface")
    app.tabBars["primaryDock"].buttons.matching(NSPredicate(
      format: "identifier IN %@", ["dockDictionary", "dockTab-3"])).firstMatch.tap()
    app.tabBars["primaryDock"].buttons["历史"].firstMatch.tap()
    let history = app.textFields["historySearch"]
    XCTAssertTrue(history.waitForExistence(timeout: 5))
    history.tap(); history.typeText("zzzznohistory\n")
    XCTAssertTrue(app.staticTexts["没有匹配的记录"].waitForExistence(timeout: 5))
    app.switches["historyDateFilter"].tap()
    XCTAssertEqual(app.datePickers.count, 2)
    capture(app, name: "history-text-and-date-search")
    app.tabBars["primaryDock"].buttons["设置"].firstMatch.tap()
    let settings = app.textFields["settingsSearch"]
    XCTAssertTrue(settings.waitForExistence(timeout: 5))
    settings.tap(); settings.typeText("privacy\n")
    XCTAssertTrue(app.buttons["openHelp"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["openAccountSettings"].exists)
    capture(app, name: "settings-search-results")
  }

  func testDesignFollowupNavigationMenusWordPanelAndPreview() {
    let app = XCUIApplication()
    app.launchArguments += ["-AppleLanguages", "(zh-Hans)", "-ol.ios.interfaceLanguage", "zh-Hans"]
    app.launch()
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 10))
    let dock = app.descendants(matching: .any)["primaryDock"].firstMatch
    XCTAssertTrue(dock.waitForExistence(timeout: 8))

    // 1. Overview (tab 0): accessible, metrics/heatmap removed.
    let tab0 = app.buttons["dockTab-0"]
    let tab1 = app.buttons["dockTab-1"]
    let tab2 = app.buttons["dockTab-2"]
    let tab3 = app.buttons["dockTab-3"]
    XCTAssertTrue(tab0.exists)
    XCTAssertFalse(app.segmentedControls["overviewPeriod"].exists)
    XCTAssertFalse(app.staticTexts["overviewPeriodTotal"].exists)

    // 2. Rapid FAB menu toggle & Kubai menu actions.
    let fab = app.buttons["dockFAB"]
    XCTAssertTrue(fab.waitForExistence(timeout: 5))
    fab.tap()
    XCTAssertTrue(app.buttons["dockAction-market"].waitForExistence(timeout: 3))
    XCTAssertTrue(app.buttons["dockAction-translation"].exists)
    XCTAssertTrue(app.buttons["dockAction-history"].exists)
    fab.tap()
    fab.tap()
    XCTAssertTrue(app.buttons["dockAction-market"].waitForExistence(timeout: 3))
    fab.tap()

    // 3. Click bottom dock "风格" (dockTab-2): check card & detail button gating & back return.
    tab2.tap()
    let lightDetail = app.buttons["styleDetail-builtin.light"]
    XCTAssertTrue(lightDetail.waitForExistence(timeout: 8))
    let lightCardUse = app.buttons["styleUse-builtin.light"]
    XCTAssertTrue(lightCardUse.exists)
    XCTAssertFalse(lightCardUse.isEnabled)
    lightDetail.tap()
    let detailActivate = app.buttons["styleActivate-builtin.light"]
    XCTAssertTrue(detailActivate.waitForExistence(timeout: 5))
    XCTAssertFalse(detailActivate.isEnabled)
    app.navigationBars.buttons.firstMatch.tap()
    XCTAssertTrue(lightDetail.waitForExistence(timeout: 5))

    // 4. Dictionary compact bottom panel above keyboard + 20-char counter + Origin-Morph corner menu.
    tab1.tap()
    let add = app.buttons["addVocabulary"]
    XCTAssertTrue(add.waitForExistence(timeout: 5))
    add.tap()
    let phrase = app.textFields["vocabularyPhrase"]
    XCTAssertTrue(phrase.waitForExistence(timeout: 5))
    XCTAssertTrue(app.staticTexts["0/20"].exists)
    let saveBtn = app.buttons["saveVocabulary"]
    XCTAssertTrue(saveBtn.exists)
    XCTAssertFalse(saveBtn.isEnabled)
    phrase.typeText("OpenLess词典")
    XCTAssertTrue(app.staticTexts["10/20"].waitForExistence(timeout: 3))
    XCTAssertTrue(saveBtn.isEnabled)
    app.buttons["cancelVocabulary"].tap()
    let dismissed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == 0"), object: phrase)
    XCTAssertEqual(XCTWaiter.wait(for: [dismissed], timeout: 5), .completed, app.debugDescription)

    let vocabMenu = app.buttons["词典菜单"]
    XCTAssertTrue(vocabMenu.waitForExistence(timeout: 5), app.debugDescription)
    vocabMenu.tap()
    XCTAssertTrue(app.buttons["选择词条"].waitForExistence(timeout: 3))
    app.buttons["选择词条"].tap()
    if app.buttons["退出选择"].waitForExistence(timeout: 2) {
      app.buttons["退出选择"].tap()
    }

    // 5. Settings -> Keyboard Settings aligned preview, slider, space hold Origin-Morph picker, and back to Overview.
    tab3.tap()
    let kbRow = app.buttons["settings-keyboard"]
    show(kbRow, in: app)
    kbRow.tap()
    let slider = app.sliders["keyboardHeightSlider"]
    XCTAssertTrue(slider.waitForExistence(timeout: 5))
    slider.adjust(toNormalizedSliderPosition: 0)
    XCTAssertTrue(app.staticTexts["90%"].waitForExistence(timeout: 3))
    let reset = app.buttons["resetKeyboardHeight"]
    XCTAssertTrue(reset.waitForExistence(timeout: 3))
    reset.tap()
    XCTAssertTrue(app.staticTexts["100%"].waitForExistence(timeout: 3))

    let spaceHold = app.buttons["spaceHoldPicker"]
    show(spaceHold, in: app)
    spaceHold.tap()
    XCTAssertTrue(app.buttons["按住录音"].waitForExistence(timeout: 3))
    app.buttons["按住录音"].firstMatch.tap()

    app.navigationBars.buttons.firstMatch.tap()
    XCTAssertTrue(tab0.waitForExistence(timeout: 5))
    tab0.tap()
    XCTAssertTrue(app.staticTexts["OpenLess"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.segmentedControls["overviewPeriod"].exists)
  }
}
