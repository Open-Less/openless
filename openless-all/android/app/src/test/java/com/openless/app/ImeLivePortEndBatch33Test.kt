package com.openless.app

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.text.InputType
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnectionWrapper
import android.widget.EditText
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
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
 * API 33 real-EditText coverage for the outermost endBatchEdit() == false quirk.
 * The connection under test is the real EditableInputConnection returned by
 * EditText.onCreateInputConnection(); wrappers below only delegate/record
 * (or, for the unverified-commit case, block the inner commit) - they never
 * fabricate the begin/end return values that this scenario is about.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [33], application = Application::class, manifest = Config.NONE)
@LooperMode(LooperMode.Mode.PAUSED)
class ImeLivePortEndBatch33Test {
    private fun <T> done(future: CompletableFuture<T>): T {
        shadowOf(Looper.getMainLooper()).idle()
        return future.get(5, TimeUnit.SECONDS)
    }

    private fun grant(snapshot: ImeLiveSnapshot, text: String, transaction: String = "1"): JSONObject =
        JSONObject()
            .put("scope", JSONObject().put("session", "1").put("generation", "1").put("revision", transaction))
            .put("token", JSONObject().put("session", "1").put("transaction", transaction).put("attempt", "1"))
            .put("kind", "commit").put("expected", snapshot.state)
            .put("replace", JSONObject().put("start", 1).put("end", 3)).put("text", text)
            .put("consume_end", 5).put("expected_inserted", JSONObject.NULL)

    private class RecordingConnection(real: android.view.inputmethod.InputConnection) :
        InputConnectionWrapper(real, false) {
        val beginResults = mutableListOf<Boolean>()
        val endResults = mutableListOf<Boolean>()
        var commits = 0
        override fun beginBatchEdit(): Boolean = super.beginBatchEdit().also { beginResults += it }
        override fun endBatchEdit(): Boolean = super.endBatchEdit().also { endResults += it }
        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
            commits++
            return super.commitText(text, newCursorPosition)
        }
    }

    private fun realEditText(activity: Activity): EditText =
        EditText(activity).apply {
            inputType = InputType.TYPE_CLASS_TEXT
            setText("甲旧乙")
            setSelection(1, 2)
        }

    @Test
    fun api33OutermostEndBatchFalseDoesNotTurnVerifiedCommitUnknown() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit = realEditText(activity.get())
            activity.get().setContentView(edit)
            edit.requestFocus()
            val real = requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            val recording = RecordingConnection(real)
            val port = AndroidImeLivePort(recording, "10", { true }, { true })
            val before = requireNotNull(port.readNow())

            val receipt = done(port.execute(grant(before, "你好")) { true })

            // The quirk was really exercised: real API 33 connection, outermost end == false.
            assertEquals(listOf(true), recording.beginResults)
            assertEquals(listOf(false), recording.endResults)
            assertEquals("applied", receipt.outcome)
            assertEquals("甲你好乙", edit.text.toString())

            // Not stuck outcome_unknown: a follow-up verified commit still applies.
            val after = requireNotNull(receipt.snapshot)
            val second = done(port.execute(grant(after, "世", "2")) { true })
            assertEquals("applied", second.outcome)
            assertEquals("甲你好世乙", edit.text.toString())
        } finally {
            activity.pause().stop().destroy()
        }
    }

    @Test
    fun api33UnverifiedInnerCommitIsNotMaskedAsApplied() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit = realEditText(activity.get())
            activity.get().setContentView(edit)
            edit.requestFocus()
            val real = requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            // Fault injection on top of the real connection: inner commitText refuses.
            val blockingCommit = object : InputConnectionWrapper(real, false) {
                override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean = false
            }
            val port = AndroidImeLivePort(blockingCommit, "10", { true }, { true })
            val before = requireNotNull(port.readNow())

            val receipt = done(port.execute(grant(before, "你好")) { true })

            assertEquals("outcome_unknown", receipt.outcome)
            assertEquals("甲旧乙", edit.text.toString())
        } finally {
            activity.pause().stop().destroy()
        }
    }

    @Test
    fun api33EndBatchFalseNotNormalizedWhenConnectionRetiresAfterCommit() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var alive = true
            val edit = realEditText(activity.get())
            activity.get().setContentView(edit)
            edit.requestFocus()
            val real = requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            val retiring = object : InputConnectionWrapper(real, false) {
                override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                    val ok = super.commitText(text, newCursorPosition)
                    alive = false
                    return ok
                }
            }
            val port = AndroidImeLivePort(retiring, "10", { alive }, { true })
            val before = requireNotNull(port.readNow())

            val receipt = done(port.execute(grant(before, "你好")) { true })

            // Commit bytes landed but readback proof is impossible on a retired
            // connection: must stay outcome_unknown, never upgraded to applied.
            assertEquals("outcome_unknown", receipt.outcome)
            assertEquals("甲你好乙", edit.text.toString())
        } finally {
            activity.pause().stop().destroy()
        }
    }

    @Test
    fun api33DuplicateWriteIsNotRepeatedOrMasked() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit = realEditText(activity.get())
            activity.get().setContentView(edit)
            edit.requestFocus()
            val real = requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            val recording = RecordingConnection(real)
            val port = AndroidImeLivePort(recording, "10", { true }, { true })
            val before = requireNotNull(port.readNow())
            val write = grant(before, "你好")

            val first = done(port.execute(write) { true })
            val second = done(port.execute(write) { true })

            assertEquals("applied", first.outcome)
            assertNotEquals("applied", second.outcome)
            assertEquals(1, recording.commits)
            assertEquals("甲你好乙", edit.text.toString())
            assertTrue(recording.beginResults.isNotEmpty())
            assertFalse(recording.endResults.contains(true) && recording.commits > 1)
        } finally {
            activity.pause().stop().destroy()
        }
    }
}
