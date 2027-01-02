package com.openless.app

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.text.InputType
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

/**
 * English 'hi' + double space. Core daily_double_space authorizes
 * collapsed caret 3..3 (text "hi " with caret 3, one prior space already
 * present) but replaces 2..3 (that prior space) with ". ", yielding "hi. "
 * with caret at 4. The Kotlin executor/port must accept only that shape.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
@LooperMode(LooperMode.Mode.PAUSED)
class DoubleSpaceTest {
    private fun <T> done(future: CompletableFuture<T>): T {
        shadowOf(Looper.getMainLooper()).idle()
        return future.get(5, TimeUnit.SECONDS)
    }

    // Build a grant exactly as core ime_live_host write_once would emit for
    // daily_double_space: expected = caret state, replace = 2..3 for "hi ",
    // text = ". ", expected_inserted = " ", selection_after = 4..4.
    private fun doubleSpaceGrant(
        snapshot: ImeLiveSnapshot,
        replaceStart: Long,
        replaceEnd: Long,
        text: String = ". ",
        expectedInserted: String = " ",
        selectionAfter: Long = 4,
        transaction: String = "1",
        kind: String = "punctuation",
    ): JSONObject = JSONObject()
        .put("scope", JSONObject().put("session", "1").put("generation", "1").put("revision", transaction))
        .put("token", JSONObject().put("session", "1").put("transaction", transaction).put("attempt", "1"))
        .put("kind", kind)
        .put("expected", snapshot.state)
        .put("replace", JSONObject().put("start", replaceStart).put("end", replaceEnd))
        .put("text", text)
        .put("consume_end", 0)
        .put("expected_inserted", expectedInserted)
        .put("selection_after", JSONObject().put("start", selectionAfter).put("end", selectionAfter))

    private fun setup(text: String, caret: Int, alive: () -> Boolean = { true }, normal: () -> Boolean = { true }): Triple<Activity, EditText, AndroidImeLivePort> {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val edit = EditText(activity).apply {
            inputType = InputType.TYPE_CLASS_TEXT
            setText(text)
            setSelection(caret)
        }
        activity.setContentView(edit)
        edit.requestFocus()
        val port = AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(EditorInfo())), "10", alive, normal)
        return Triple(activity, edit, port)
    }

    @Test fun englishDoubleSpaceReplacesPriorSpaceWithPeriodSpace() {
        val (activity, edit, port) = setup("hi ", 3)
        try {
            // Production snapshot: caret 3..3 (one space already typed).
            val before = requireNotNull(port.readNow())
            assertEquals(3, before.state.getJSONObject("selection").getInt("start"))
            assertEquals(3, before.state.getJSONObject("selection").getInt("end"))
            // Grant as core emits: replace 2..3, text ". ", inserted " ", caret 4.
            val grant = doubleSpaceGrant(before, 2, 3)
            val receipt = done(port.execute(grant) { true })
            assertEquals("applied", receipt.outcome)
            assertEquals("hi. ", edit.text.toString())
            assertEquals(4, edit.selectionStart)
            assertEquals(4, edit.selectionEnd)
        } finally { activity.finish() }
    }

    @Test fun unicodePrefixAndFollowingTextSurviveReplacement() {
        val prefix = "🙂 mail@example.com\u3000hello𐐀 "
        val caret = prefix.codePointCount(0, prefix.length).toLong()
        val (activity, edit, port) = setup(prefix + "尾", prefix.length)
        try {
            val grant = doubleSpaceGrant(requireNotNull(port.readNow()), caret - 1, caret, selectionAfter = caret + 1)
            assertEquals("applied", done(port.execute(grant) { true }).outcome)
            assertEquals(prefix.dropLast(1) + ". 尾", edit.text.toString())
            assertEquals(prefix.length + 1, edit.selectionStart)
            assertEquals(edit.selectionStart, edit.selectionEnd)
        } finally { activity.finish() }
    }

    @Test fun executorAcceptsOnlyEnglishDoubleSpaceShape() {
        // Pure executor-level shape check via ImeBackendExecutor.valid path:
        // a non-qualifying replace widening must be INVALID_GRANT through the port.
        val (activity, edit, port) = setup("hi ", 3)
        try {
            val before = requireNotNull(port.readNow())
            // Wider, non-double-space range 1..3 with text ". " must not apply.
            val bad = doubleSpaceGrant(before, 1, 3)
            val receipt = done(port.execute(bad) { true })
            assertNotEquals("applied", receipt.outcome)
            assertEquals("hi ", edit.text.toString())
            assertEquals(3, edit.selectionStart)
        } finally { activity.finish() }
    }

    @Test fun nonEnglishOrNonDoubleSpaceIsUnchanged() {
        // Chinese token with trailing space, English shape but text is Chinese period.
        val (activity, edit, port) = setup("ni好 ", 3)
        try {
            val before = requireNotNull(port.readNow())
            val grant = doubleSpaceGrant(before, 2, 3, text = "。", expectedInserted = " ", selectionAfter = 3)
            val receipt = done(port.execute(grant) { true })
            assertNotEquals("applied", receipt.outcome)
            assertEquals("ni好 ", edit.text.toString())
        } finally { activity.finish() }
    }

    @Test fun tokenWithForbiddenPunctuationIsRefused() {
        // "a@b " -> token contains '@', core rejects. Our port mirrors that.
        val (activity, edit, port) = setup("a@b ", 4)
        try {
            val before = requireNotNull(port.readNow())
            val grant = doubleSpaceGrant(before, 3, 4, selectionAfter = 5)
            val receipt = done(port.execute(grant) { true })
            assertNotEquals("applied", receipt.outcome)
            assertEquals("a@b ", edit.text.toString())
        } finally { activity.finish() }
    }

    @Test fun numericTokenIsRefused() {
        // "1.2 " stem last char '2' is not alphabetic -> core InvalidInput.
        val (activity, edit, port) = setup("1.2 ", 4)
        try {
            val before = requireNotNull(port.readNow())
            val grant = doubleSpaceGrant(before, 3, 4, selectionAfter = 5)
            val receipt = done(port.execute(grant) { true })
            assertNotEquals("applied", receipt.outcome)
            assertEquals("1.2 ", edit.text.toString())
        } finally { activity.finish() }
    }

    @Test fun sensitiveFieldBlocksDoubleSpace() {
        var normal = true
        val (activity, edit, port) = setup("hi ", 3, normal = { normal })
        try {
            normal = false // sensitive/password: normalField() false
            val before = port.readNow()
            org.junit.Assert.assertNull(before)
            assertEquals("hi ", edit.text.toString())
        } finally { activity.finish() }
    }

    @Test fun staleSnapshotIsRefused() {
        val (activity, edit, port) = setup("hi ", 3)
        try {
            val before = requireNotNull(port.readNow())
            val grant = doubleSpaceGrant(before, 2, 3)
            // Mutate editor after snapshot -> stale revision/selection.
            edit.setText("hi x")
            edit.setSelection(4)
            val receipt = done(port.execute(grant) { true })
            assertNotEquals("applied", receipt.outcome)
            assertEquals("hi x", edit.text.toString())
        } finally { activity.finish() }
    }

    @Test fun doubleSpaceAuthorizationIsOneShot() {
        val (activity, edit, port) = setup("hi ", 3)
        try {
            val before = requireNotNull(port.readNow())
            val grant = doubleSpaceGrant(before, 2, 3)
            val first = done(port.execute(grant) { true })
            assertEquals("applied", first.outcome)
            assertEquals("hi. ", edit.text.toString())
            // Replaying the same token/grant must not apply again.
            val second = done(port.execute(grant) { true })
            assertNotEquals("applied", second.outcome)
            assertEquals("hi. ", edit.text.toString())
        } finally { activity.finish() }
    }

    @Test fun nonCollapsedSelectionIsRefused() {
        // Forged grant claims collapsed expected 3..3 but the real editor has a
        // non-collapsed selection 2..3. The port must re-read and refuse:
        // expected state no longer matches the fresh snapshot.
        val (activity, edit, port) = setup("hi ", 3)
        try {
            val before = requireNotNull(port.readNow()) // collapsed 3..3
            val grant = doubleSpaceGrant(before, 2, 3)
            edit.setSelection(2, 3) // now stale vs grant expected
            val receipt = done(port.execute(grant) { true })
            assertNotEquals("applied", receipt.outcome)
            assertEquals("hi ", edit.text.toString())
            assertEquals(2, edit.selectionStart)
            assertEquals(3, edit.selectionEnd)
        } finally { activity.finish() }
    }
}
