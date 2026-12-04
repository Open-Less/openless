package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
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
import java.time.Duration
import java.util.ArrayDeque
import java.util.Locale
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w400dp-h800dp-mdpi")
class NativeMarketInteractionTest {
    private class Host : NativeUiGateway {
        val commands = setOf("list_native_marketplace", "list_style_packs", "get_native_marketplace_detail", "get_native_style_detail", "install_native_marketplace_pack", "activate_native_style")
        val calls = mutableListOf<Pair<String, JSONObject>>()
        var installed = false
        var active = false
        var offlineDetail = false
        var loseInstallAck = false
        val remotePrompt = "Actual remote prompt\n" + "Full content\n".repeat(500)
        val localPrompt = "Actual local prompt\n" + "Local content\n".repeat(500)
        private val work = ArrayDeque<Runnable>()
        private fun pack() = JSONObject().put("id", "local-m0").put("originPackId", "m0").put("name", "Market 0")
            .put("description", "Description 0").put("enabled", true).put("active", active)
        private val queue = NativeCommandQueue(Executor { work.addLast(it) }, Executor { it.run() }) { command, raw ->
            val args = JSONObject(raw); calls += command to args
            val value: Any = when (command) {
                "list_native_marketplace" -> JSONArray((0 until args.getInt("limit")).map { i ->
                    JSONObject().put("id", "m$i").put("name", "Market $i").put("description", "Description $i").put("authorLogin", "author")
                        .put("downloadCount", i + 40).put("likeCount", i).put("tags", JSONArray(listOf(if (i % 2 == 0) "work" else "notes")))
                })
                "list_style_packs" -> JSONArray().apply { if (installed) put(pack()) }
                "get_native_marketplace_detail" -> {
                    check(!offlineDetail)
                    JSONObject().put("id", "m0").put("name", "Market 0").put("description", "Description 0")
                        .put("authorLogin", "author").put("downloadCount", 40).put("likeCount", 5).put("prompt", remotePrompt)
                }
                "get_native_style_detail" -> {
                    check(args.getString("id") == "local-m0")
                    pack().put("prompt", localPrompt).put("examples", JSONArray().put(JSONObject().put("title", "Example")
                        .put("input", "Actual input").put("output", "Actual output")))
                }
                "install_native_marketplace_pack" -> { installed = true; check(!loseInstallAck); pack() }
                "activate_native_style" -> { check(args.getString("id") == "local-m0"); active = true; pack() }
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
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup) (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun button(v: View, text: String) = all(v).filterIsInstance<Button>().single { it.text == text }
    private fun english(block: () -> Unit) { val old = Locale.getDefault(); Locale.setDefault(Locale.US); try { block() } finally { Locale.setDefault(old) } }
    private fun view(a: Activity, h: Host, state: NativeMarketState = NativeMarketState()) = NativeStyleMarketView(a, h, state, MainUiTheme.light(), {}, h.commands)
    private fun summary() = NativeMarketPack("m0", "Market 0", "Description 0", "author", "1.0", "light", listOf("work"), 40, 5)
    @Test fun bottomSearchDebouncesAndRealTagsOnlyFilterCachedResultsWithoutChangingBackendContract() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host(); val state = NativeMarketState(); val v = view(owner.get(), h, state); h.pump()
            val original = all(v).filterIsInstance<NativeMarketCard>().first()
            v.searchBar.field.setText("w"); shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(279)); h.pump()
            assertEquals(1, h.calls.count { it.first == "list_native_marketplace" })
            v.searchBar.field.setText("work"); shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(279)); h.pump()
            assertEquals(1, h.calls.count { it.first == "list_native_marketplace" })
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1)); h.pump()
            assertEquals("work", h.calls.last { it.first == "list_native_marketplace" }.second.getString("query"))
            val count = h.calls.size
            button(v, "work").performClick(); h.pump()
            assertEquals(count, h.calls.size); assertEquals(10, all(v).filterIsInstance<NativeMarketCard>().count { it.visibility == View.VISIBLE })
            button(v, "Load more").performClick(); h.pump()
            assertEquals(40, state.rows.size); assertEquals(40, state.rows.map { it.id }.distinct().size)
            assertSame(original, all(v).filterIsInstance<NativeMarketCard>().first())
            assertEquals(20, all(v).filterIsInstance<NativeMarketCard>().count { it.visibility == View.VISIBLE })
            assertEquals(setOf("query", "sort", "limit"), h.calls.last { it.first == "list_native_marketplace" }.second.keys().asSequence().toSet())
            button(v, "Newest").performClick(); h.pump()
            assertEquals("new", h.calls.last { it.first == "list_native_marketplace" }.second.getString("sort")); assertNull(state.category)
            v.close()
        }
    }
    @Test fun cardGetInstallsOnceAndLocalUseKeepsTheSameCardWithoutRemoteDetailTraffic() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host(); val state = NativeMarketState(); val v = view(owner.get(), h, state); h.pump()
            val card = all(v).filterIsInstance<NativeMarketCard>().first()
            assertEquals("Get", card.action.text.toString())
            card.action.performClick(); card.action.performClick(); h.pump()
            assertEquals(1, h.calls.count { it.first == "install_native_marketplace_pack" })
            assertEquals("Installed", card.action.text.toString())
            h.offlineDetail = true
            card.action.performClick(); h.pump()
            assertEquals("Current", card.action.text.toString()); assertFalse(card.action.isEnabled)
            assertEquals("local-m0", h.calls.single { it.first == "activate_native_style" }.second.getString("id"))
            assertTrue(h.calls.none { it.first == "get_native_marketplace_detail" })
            assertSame(card, all(v).filterIsInstance<NativeMarketCard>().first()); v.close()
        }
    }
    @Test fun lostInstallAcknowledgementOnlyReconcilesLocalStateAndNeverReplaysTheInstall() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { loseInstallAck = true }; val v = view(owner.get(), h); h.pump()
            val card = all(v).filterIsInstance<NativeMarketCard>().first()
            card.action.performClick(); h.pump()
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(500)); h.pump()
            assertEquals(1, h.calls.count { it.first == "install_native_marketplace_pack" })
            assertEquals("Installed", card.action.text.toString()); assertFalse(v.busy); v.close()
        }
    }
    @Test fun offlineDetailUsesVerifiedLocalIdAndCopiesActualLocalExamplesAndCompletePrompt() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val a = owner.get(); val h = Host().apply { installed = true; offlineDetail = true }
            val v = NativeStyleDetailView(a, h, NativeMarketState(), "m0", summary(), h.commands, MainUiTheme.light(), {}); a.setContentView(v); h.pump()
            assertTrue(button(v, "Use this style").isEnabled)
            v.showContent(1)
            all(v).single { it.contentDescription == "Copy content" }.performClick()
            val clipboard = a.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            assertTrue(clipboard.primaryClip!!.getItemAt(0).text.toString().contains("Actual output"))
            button(all(v).filterIsInstance<NativeSegmentedControl>().single(), "Prompt").performClick()
            all(v).single { it.contentDescription == "Copy content" }.performClick()
            assertEquals(h.localPrompt, clipboard.primaryClip!!.getItemAt(0).text.toString())
            assertTrue(v.closeContent())
            button(v, "Use this style").performClick(); h.pump()
            assertEquals("local-m0", h.calls.single { it.first == "activate_native_style" }.second.getString("id"))
            assertEquals(1, h.calls.count { it.first == "get_native_marketplace_detail" })
            assertFalse(button(v, "Current style").isEnabled); v.dispose()
        }
    }
    @Test fun remotePreviewNeverTruncatesCopiedPromptOrInventsExamplesBeforeInstallation() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val a = owner.get(); val h = Host(); val v = NativeStyleDetailView(a, h, NativeMarketState(), "m0", summary(), h.commands, MainUiTheme.light(), {}); a.setContentView(v); h.pump()
            v.showContent(0); all(v).single { it.contentDescription == "Copy content" }.performClick()
            val clipboard = a.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            assertEquals(h.remotePrompt, clipboard.primaryClip!!.getItemAt(0).text.toString())
            button(all(v).filterIsInstance<NativeSegmentedControl>().single(), "Examples").performClick()
            assertFalse(all(v).single { it.contentDescription == "Copy content" }.isEnabled)
            assertTrue(h.calls.none { it.first == "get_native_style_detail" })
            button(v, "Download and install").performClick(); h.pump()
            assertTrue(all(v).filterIsInstance<TextView>().any { it.text.toString().contains("Actual output") })
            assertTrue(all(v).single { it.contentDescription == "Copy content" }.isEnabled); v.dispose()
        }
    }
}
