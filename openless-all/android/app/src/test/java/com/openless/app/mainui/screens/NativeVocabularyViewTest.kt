package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.DialogInterface
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.util.ArrayDeque
import java.util.Locale
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class NativeVocabularyViewTest {
    private class Host : NativeUiGateway {
        val calls = mutableListOf<Pair<String, JSONObject>>()
        val records = (0..60).map { JSONObject().put("id", "v$it").put("phrase", "Term $it").put("note", "Note $it").put("enabled", true).put("source", "manual") }.toMutableList()
        var loseAck: String? = null
        val work = ArrayDeque<Runnable>()
        val queue = NativeCommandQueue(Executor { work.addLast(it) }, Executor { it.run() }) { command, raw ->
            val args = JSONObject(raw); calls += command to args
            val value = when (command) {
                "get_native_vocabulary_page" -> {
                    val matching = records.filter { it.getString("phrase").contains(args.getString("query"), true) || it.getString("note").contains(args.getString("query"), true) }
                    JSONObject().put("total", matching.size).put("items", JSONArray(matching.drop(args.getInt("offset")).take(args.getInt("limit"))))
                }
                "remove_vocab" -> {
                    val id = args.getString("id"); records.removeAll { it.getString("id") == id }
                    check(id != loseAck) { "Lost acknowledgement" }
                    JSONObject.NULL
                }
                else -> error(command)
            }
            JSONObject().put("value", value).toString()
        }
        override fun openScope() = queue.openScope()
        override fun initialize(context: Context, scope: NativeCommandQueue.Scope, onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call = error("not used")
        override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject, decode: (Any) -> T, onResult: (Result<T>) -> Unit) =
            queue.submitDecoded(scope, command, args.toString(), { decode(JSONObject(it).get("value")) }, onResult)
        fun pump() { repeat(12) { while (work.isNotEmpty()) work.removeFirst().run(); shadowOf(Looper.getMainLooper()).idle() } }
    }
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun view(a: Activity, h: Host, s: NativeVocabularyState, edit: (NativeVocabulary?) -> Unit = {}) = NativeVocabularyView(a, h,
        NativeMainCapabilities(setOf("get_native_vocabulary_page", "remove_vocab"), false, false, false), MainUiTheme.light(), s, edit, {})
    private fun button(v: View, label: String) = all(v).filterIsInstance<Button>().single { it.text == label || it.contentDescription == label }
    @Test fun searchRetainsOldRowsUntilReplacementArrivesAndDoesNotEditStaleRows() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host(); val state = NativeVocabularyState(); var edits = 0
            val view = view(owner.get(), host, state) { edits++ }
            owner.get().setContentView(view); host.pump()
            val old = all(view).filterIsInstance<NativeVocabularyRow>().first()
            all(view).filterIsInstance<android.widget.EditText>().first().setText("Term 60")
            assertSame(old, all(view).filterIsInstance<NativeVocabularyRow>().first())
            old.performClick(); assertEquals(0, edits)
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(300))
            assertSame(old, all(view).filterIsInstance<NativeVocabularyRow>().first())
            host.pump()
            val result = all(view).filterIsInstance<NativeVocabularyRow>()
            assertEquals(1, result.size); assertNotSame(old, result.first())
            result.first().performClick(); assertEquals(1, edits)
            view.close()
        }
    }
    @Test fun directTapEditsAndSelectAllLoadsAllMatchingPagesBeforeEnablingDeletion() {
        val locale = Locale.getDefault(); Locale.setDefault(Locale.US)
        try { Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host(); val state = NativeVocabularyState(); val edited = mutableListOf<String>()
            val view = view(owner.get(), host, state) { edited += it!!.id }; owner.get().setContentView(view); host.pump()
            val first = all(view).filterIsInstance<NativeVocabularyRow>().first()
            first.performClick(); assertEquals(listOf("v0"), edited)
            view.enterSelection(); assertFalse(view.canSelectAll); host.pump()
            assertSame(first, all(view).filterIsInstance<NativeVocabularyRow>().first())
            assertEquals(61, all(view).filterIsInstance<NativeVocabularyRow>().size)
            assertTrue(view.canSelectAll); view.toggleAll(); assertEquals(61, state.selected.size)
            view.toggleAll(); assertTrue(state.selected.isEmpty())
            first.performClick(); assertEquals(setOf("v0"), state.selected)
            assertEquals(listOf("v0"), edited)
            assertTrue(view.exitSelection()); assertTrue(state.selected.isEmpty()); assertFalse(view.selecting)
            view.close()
        } } finally { Locale.setDefault(locale) }
    }
    @Test fun deleteRequiresConfirmationAndCancelDoesNotWriteThenSuccessDeletesExactlyTheConfirmedIds() {
        val locale = Locale.getDefault(); Locale.setDefault(Locale.US)
        try { Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host(); val state = NativeVocabularyState(); val view = view(owner.get(), host, state); host.pump()
            view.enterSelection(); host.pump()
            val rows = all(view).filterIsInstance<NativeVocabularyRow>(); rows[0].performClick(); rows[1].performClick()
            button(view.selectionBar, "Delete selected").performClick()
            assertTrue(host.calls.none { it.first == "remove_vocab" })
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); host.pump()
            assertTrue(host.calls.none { it.first == "remove_vocab" }); assertEquals(2, state.selected.size)
            button(view.selectionBar, "Delete selected").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick()
            assertTrue(view.busy); assertFalse(view.exitSelection())
            host.pump()
            assertEquals(listOf("v0", "v1"), host.calls.filter { it.first == "remove_vocab" }.map { it.second.getString("id") })
            assertFalse(view.busy); assertTrue(state.selected.isEmpty()); assertEquals(59, host.records.size)
            view.close()
        } } finally { Locale.setDefault(locale) }
    }
    @Test fun uncertainBatchStopsBeforeNextIdAndOnlyReadsAfterDismissal() {
        val locale = Locale.getDefault(); Locale.setDefault(Locale.US)
        try { Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host().apply { loseAck = "v1" }; val state = NativeVocabularyState(); val view = view(owner.get(), host, state); host.pump()
            view.enterSelection(); host.pump()
            all(view).filterIsInstance<NativeVocabularyRow>().take(3).forEach { it.performClick() }
            button(view.selectionBar, "Delete selected").performClick()
            val dialog = ShadowDialog.getLatestDialog() as NativeSheetDialog
            dialog.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); host.pump()
            assertEquals(2, host.calls.count { it.first == "remove_vocab" })
            assertFalse(dialog.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled)
            dialog.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); host.pump()
            assertEquals(2, host.calls.count { it.first == "remove_vocab" })
            assertTrue(state.selected.isEmpty()); assertEquals(59, host.records.size)
            view.close()
        } } finally { Locale.setDefault(locale) }
    }
    @Test fun moreContainsOnlySelectAndClearAndClearCollectsTheWholeVocabularyBeforeConfirmation() {
        val locale = Locale.getDefault(); Locale.setDefault(Locale.US)
        try { Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val host = Host(); val state = NativeVocabularyState().apply { query = "Term 0" }
            val view = view(owner.get(), host, state); owner.get().setContentView(view); host.pump()
            assertEquals(1, all(view).filterIsInstance<NativeVocabularyRow>().size)
            fun clearMenu() {
                view.showMore(view); host.pump()
                val menu = ShadowDialog.getLatestDialog() as NativeSheetDialog
                assertEquals(NativeSheetDialog.Presentation.MENU, menu.presentation)
                assertEquals(listOf("Select phrases", "Clear vocabulary"), (0 until menu.listView.adapter.count).map { menu.listView.adapter.getItem(it).toString() })
                menu.listView.performItemClick(menu.listView.getChildAt(1), 1, 1); host.pump()
            }
            clearMenu()
            var confirm = ShadowDialog.getLatestDialog() as NativeSheetDialog
            assertEquals(NativeSheetDialog.Presentation.ACTION_SHEET, confirm.presentation)
            assertTrue(all(confirm.window!!.decorView).filterIsInstance<android.widget.TextView>().any { it.text == "Clear all 61 phrases?" })
            assertTrue(host.calls.none { it.first == "remove_vocab" })
            confirm.getButton(DialogInterface.BUTTON_NEGATIVE).performClick()
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(250)); host.pump()
            assertFalse(view.selecting); assertEquals(61, host.records.size)
            clearMenu(); confirm = ShadowDialog.getLatestDialog() as NativeSheetDialog
            confirm.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); host.pump()
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(400)); host.pump()
            assertEquals(61, host.calls.count { it.first == "remove_vocab" }); assertTrue(host.records.isEmpty())
            assertFalse(view.selecting); view.close()
        } } finally { Locale.setDefault(locale) }
    }
    @Test fun managementBarHasTwoIconCirclesAndACenteredCountAndCopiesWithoutServerWrites() {
        val locale = Locale.getDefault(); Locale.setDefault(Locale.US)
        try { Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val host = Host(); val state = NativeVocabularyState(); val view = view(owner.get(), host, state)
            owner.get().setContentView(view); host.pump(); view.enterSelection(); host.pump()
            all(view).filterIsInstance<NativeVocabularyRow>().first().performClick()
            val bar = view.selectionBar
            bar.measure(View.MeasureSpec.makeMeasureSpec(288, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
            bar.layout(0, 0, 288, bar.measuredHeight)
            assertEquals(3, bar.childCount); assertNull(bar.background); assertEquals(52, bar.height)
            assertEquals(48, bar.getChildAt(0).width); assertEquals(48, bar.getChildAt(2).width)
            val count = bar.getChildAt(1)
            assertEquals(144f, (count.left + count.right) / 2f, 1f)
            button(bar, "Copy selected").performClick()
            val clipboard = owner.get().getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            assertEquals("Term 0", clipboard.primaryClip!!.getItemAt(0).text.toString())
            assertTrue(host.calls.none { it.first == "remove_vocab" }); view.close()
        } } finally { Locale.setDefault(locale) }
    }
    @Test fun closingAnInFlightBatchCancelsQueuedDeletesWithoutReplayingOnReentry() {
        val locale = Locale.getDefault(); Locale.setDefault(Locale.US)
        try { Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host(); val state = NativeVocabularyState(); val view = view(owner.get(), host, state); host.pump()
            view.enterSelection(); host.pump(); view.toggleAll()
            button(view.selectionBar, "Delete selected").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick()
            view.close(); host.pump()
            assertTrue(host.calls.none { it.first == "remove_vocab" })
            val restored = view(owner.get(), host, state); host.pump()
            assertEquals(61, state.selected.size)
            assertTrue(host.calls.none { it.first == "remove_vocab" }); restored.close()
        } } finally { Locale.setDefault(locale) }
    }
}
