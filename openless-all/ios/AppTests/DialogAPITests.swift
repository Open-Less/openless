import XCTest
@testable import OpenLess

nonisolated final class DialogAPITests: XCTestCase {
  @MainActor
  func testConfirmationAndWordEditorStateTransitions() {
    let api = DialogAPI()
    var confirmed = false

    api.confirm(title: "清空历史", message: "不可撤销", confirmTitle: "清空") {
      confirmed = true
    }
    XCTAssertEqual(api.confirmation?.title, "清空历史")
    api.confirmation?.onConfirm()
    XCTAssertTrue(confirmed)

    api.presentWordEditor(
      title: "添加词条",
      initialPhrase: "OpenLess",
      existingPhrases: ["  FooBar  ", "BAZ"]
    ) { _ in true }
    XCTAssertEqual(api.wordSheet?.existingPhrases, Set(["foobar", "baz"]))
  }

  @MainActor
  func testUndoableDeletionCancelsCommitOnUndoAndCommitsOnImmediateFlush() throws {
    let api = DialogAPI()
    var undone = 0
    var committed = 0

    api.scheduleUndoableDeletion(
      message: "已删除记录",
      delay: 30,
      onUndo: { undone += 1 },
      onCommit: { committed += 1 }
    )
    let firstCapsule = try XCTUnwrap(api.undoCapsule)
    api.triggerUndo(matchingID: firstCapsule.id)
    XCTAssertEqual(undone, 1)
    XCTAssertEqual(committed, 0)
    XCTAssertNil(api.undoCapsule)

    api.scheduleUndoableDeletion(
      message: "已删除词条",
      delay: 30,
      onUndo: { undone += 1 },
      onCommit: { committed += 1 }
    )
    api.triggerUndo(matchingID: firstCapsule.id)
    XCTAssertEqual(undone, 1)
    XCTAssertNotNil(api.undoCapsule)
    api.flushPendingDeletionImmediately()
    XCTAssertEqual(committed, 1)
    XCTAssertNil(api.undoCapsule)
  }

  @MainActor
  func testToastDisplayAndDismiss() {
    let api = DialogAPI()
    api.showToast("已保存", tone: .success, duration: 30)
    XCTAssertEqual(api.toast?.message, "已保存")
    XCTAssertEqual(api.toast?.tone, .success)

    api.dismissToast()
    XCTAssertNil(api.toast)
  }
}
