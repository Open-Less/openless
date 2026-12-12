package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.DialogInterface
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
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
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w400dp-h800dp-mdpi")
class NativeStyleLibraryViewTest {
    private class Host : NativeUiGateway {
        val commands = setOf("get_native_styles_snapshot", "get_native_style_detail", "activate_native_style", "set_native_style_enabled",
            "reset_native_style_pack", "remove_native_style_pack", "import_native_style_pack")
        val calls = mutableListOf<Pair<String, JSONObject>>()
        val styles = mutableListOf(pack("builtin.raw", "Raw", "builtin", true), pack("builtin.formal", "Formal", "builtin", false), pack("imported.mine", "My style", "imported", false))
        var loseAck: String? = null
        var invalidImport = false
        private val work = ArrayDeque<Runnable>()
        private fun pack(id: String, name: String, kind: String, active: Boolean) = JSONObject().put("id", id).put("name", name)
            .put("description", "A concise description").put("enabled", true).put("active", active).put("kind", kind)
            .put("version", "1.0").put("baseMode", "formal").put("author", "Author")
            .put("prompt", "Actual full prompt for $name").put("examples", JSONArray().put(JSONObject().put("title", "Example")
                .put("input", "Actual original").put("output", "Actual polished result")))
        private fun snapshot() = JSONArray(styles.map { JSONObject(it.toString()) })
        private val queue = NativeCommandQueue(Executor { work.addLast(it) }, Executor { it.run() }) { command, raw ->
            val args = JSONObject(raw); calls += command to args
            val value: Any = when (command) {
                "get_native_styles_snapshot" -> snapshot()
                "get_native_style_detail" -> JSONObject(styles.single { it.getString("id") == args.getString("id") }.toString())
                "activate_native_style" -> {
                    styles.forEach { it.put("active", it.getString("id") == args.getString("id")) }
                    styles.single { it.getString("id") == args.getString("id") }.apply { put("enabled", true) }
                }
                "set_native_style_enabled" -> {
                    val style = styles.single { it.getString("id") == args.getString("id") }
                    style.put("enabled", args.getBoolean("enabled"))
                    if (!args.getBoolean("enabled") && style.getBoolean("active")) { style.put("active", false); styles.first().put("active", true) }
                    snapshot()
                }
                "reset_native_style_pack" -> { styles.single { it.getString("id") == args.getString("id") }.put("prompt", "Restored default prompt"); snapshot() }
                "remove_native_style_pack" -> { styles.removeAll { it.getString("id") == args.getString("id") && it.getString("kind") == "imported" }; snapshot() }
                "import_native_style_pack" -> {
                    check(!invalidImport)
                    val imported = pack("imported.zip", "Imported ZIP", "imported", false); styles += imported
                    JSONObject().put("pack", imported).put("styles", snapshot())
                }
                else -> error(command)
            }
            check(command != loseAck) { "Acknowledgement lost after apply" }
            JSONObject().put("value", value).toString()
        }
        override fun openScope() = queue.openScope()
        override fun initialize(context: Context, scope: NativeCommandQueue.Scope, onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call = error("not used")
        override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject, decode: (Any) -> T, onResult: (Result<T>) -> Unit) =
            queue.submitDecoded(scope, command, args.toString(), { decode(JSONObject(it).get("value")) }, onResult)
        fun pump() { repeat(12) { while (work.isNotEmpty()) work.removeFirst().run(); shadowOf(Looper.getMainLooper()).idle() } }
    }
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun row(v: View, label: String) = all(v).filterIsInstance<MainSettingsRow>().single { it.contentDescription == label }
    private fun card(v: View, name: String) = all(v).filterIsInstance<NativeStyleCard>().single { it.contentDescription.toString().startsWith("$name,") }
    private fun view(a: Activity, h: Host, s: NativeStyleLibraryState = NativeStyleLibraryState(), market: () -> Unit = {}, importFile: () -> Unit = {}) =
        NativeStyleLibraryView(a, h, NativeMainCapabilities(h.commands, false, false, false), MainUiTheme.light(), s, market, importFile, {})
    private fun english(test: () -> Unit) { val old = Locale.getDefault(); Locale.setDefault(Locale.US); try { test() } finally { Locale.setDefault(old) } }
    @Test fun activationAndLostAcknowledgementUpdateTheSameCardsOnlyAfterCoreStateIsRead() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host(); val state = NativeStyleLibraryState(); val v = view(owner.get(), h, state); h.pump()
            val raw = card(v, "Raw"); val formal = card(v, "Formal")
            assertEquals("In use", raw.useButton.text.toString()); assertFalse(raw.useButton.isEnabled)
            formal.useButton.performClick()
            assertTrue(v.busy); assertEquals("Use", formal.useButton.text.toString())
            h.pump(); assertSame(formal, card(v, "Formal")); assertSame(raw, card(v, "Raw"))
            assertEquals("In use", formal.useButton.text.toString()); assertEquals("Use", raw.useButton.text.toString())
            h.loseAck = "activate_native_style"
            raw.useButton.performClick(); h.pump()
            assertEquals(2, h.calls.count { it.first == "activate_native_style" })
            assertEquals("In use", raw.useButton.text.toString()); assertFalse(v.busy)
            assertEquals(1, state.styles.count { it.active }); v.close()
        }
    }
    @Test fun detailSegmentsAndCopyUseActualPromptAndExamplesAndDisableEnableRemainReal() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val a = owner.get(); val h = Host(); val state = NativeStyleLibraryState(); val v = view(a, h, state); a.setContentView(v); h.pump()
            card(v, "Formal").performClick(); h.pump(); assertTrue(v.showingDetail)
            row(v, "Use this style").performClick(); h.pump()
            row(v, "Disable this style").performClick(); h.pump()
            assertFalse(state.styles.single { it.id == "builtin.formal" }.enabled)
            assertTrue(state.styles.single { it.id == "builtin.raw" }.active)
            row(v, "Enable this style").performClick(); h.pump()
            assertTrue(state.styles.single { it.id == "builtin.formal" }.enabled)
            assertFalse(state.styles.single { it.id == "builtin.formal" }.active)
            row(v, "Examples").performClick(); h.pump(); assertTrue(v.contentOpen)
            v.copyContent()
            val clipboard = a.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            assertTrue(clipboard.primaryClip!!.getItemAt(0).text.toString().contains("Actual polished result"))
            all(v).filterIsInstance<Button>().single { it.text == "Prompt" }.performClick()
            v.copyContent(); assertEquals("Actual full prompt for Formal", clipboard.primaryClip!!.getItemAt(0).text.toString())
            assertTrue(v.closeDetail()); assertTrue(v.showingDetail)
            assertTrue(v.closeDetail()); assertFalse(v.showingDetail); v.close()
        }
    }
    @Test fun editingOnlyRemovesImportedPacksWithConfirmationAndBuiltinRestoreHasSeparateConsent() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host(); val state = NativeStyleLibraryState(); val v = view(owner.get(), h, state); h.pump()
            v.toggleEditing()
            val removals = all(v).filterIsInstance<Button>().filter { it.contentDescription == "Remove this style" && it.visibility == View.VISIBLE }
            assertEquals(1, removals.size)
            removals.single().performClick()
            var dialog = ShadowDialog.getLatestDialog() as NativeSheetDialog
            assertEquals(NativeSheetDialog.Presentation.ACTION_SHEET, dialog.presentation)
            dialog.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); h.pump()
            assertTrue(h.calls.none { it.first == "remove_native_style_pack" })
            removals.single().performClick(); dialog = ShadowDialog.getLatestDialog() as NativeSheetDialog
            dialog.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            assertTrue(state.styles.none { it.id == "imported.mine" })
            card(v, "Formal").performClick(); h.pump()
            row(v, "Restore default").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            row(v, "Prompt").performClick(); h.pump(); v.copyContent()
            val clipboard = owner.get().getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            assertEquals("Restored default prompt", clipboard.primaryClip!!.getItemAt(0).text.toString()); v.close()
        }
    }
    @Test fun invalidImportNeverClaimsANewStyleAndClosedViewsCannotReplayQueuedMutations() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host(); val state = NativeStyleLibraryState(); var picker = 0
            var v = view(owner.get(), h, state, importFile = { picker++ }); h.pump()
            v.requestImport(); assertEquals(1, picker)
            assertTrue(h.calls.none { it.first == "import_native_style_pack" })
            h.invalidImport = true; v.importBytes(byteArrayOf(1, 2, 3)); h.pump()
            assertEquals(3, state.styles.size)
            assertEquals(1, h.calls.count { it.first == "import_native_style_pack" })
            card(v, "Formal").useButton.performClick(); v.close(); h.pump()
            assertTrue(h.calls.none { it.first == "activate_native_style" })
            v = view(owner.get(), h, state); h.pump(); assertEquals(3, state.styles.size); v.close()
        }
    }
    @Test @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun normalCardGeometryAndActionSlotDoNotChangeBetweenUseAndCurrentAtLargeFonts() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val a = owner.get()
            val card = NativeStyleCard(a, MainUiTheme.light(), {}, {}, {}, {})
            val style = NativeStyle("one", "A style title", "A long description that must remain on one line", true, kind = "imported")
            fun measure() { card.measure(View.MeasureSpec.makeMeasureSpec(352, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED)); card.layout(0, 0, card.measuredWidth, card.measuredHeight) }
            card.bind(style, false, false, true, true); measure()
            val height = card.height; val width = card.useButton.width
            assertEquals("fontScale=${a.resources.configuration.fontScale}, labels=" + all(card).filterIsInstance<TextView>().map { "${it.text}:${it.textSize}/${it.measuredHeight}" }, 74, height)
            assertEquals(80, width)
            card.bind(style.copy(active = true), false, false, true, true); measure()
            assertEquals(height, card.height); assertEquals(width, card.useButton.width)
            card.bind(style, true, false, true, true); measure()
            assertEquals(height, card.height)
            assertFalse(card.useButton.isEnabled)
        }
    }
}
