package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.os.Looper
import android.widget.EditText
import android.widget.LinearLayout
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
import com.openless.app.mainui.components.MainUiTheme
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
import java.util.Locale
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], manifest=Config.NONE)
class NativeMarketStateTest {
    private class Pending<T>(val decode: (Any) -> T, val receive: (Result<T>) -> Unit) {
        fun succeed(value: Any) { receive(runCatching { decode(value) }) }
        fun fail() { receive(Result.failure(IllegalStateException("fixture failure"))) }
    }
    private class Deferred : NativeUiGateway {
        private val queue = NativeCommandQueue(Executor { }, Executor { it.run() }) { _, _ -> "" }
        val reads = mutableListOf<Pending<*>>()
        val args = mutableListOf<JSONObject>()
        var deferInstalled = false
        val installed = mutableListOf<Pending<*>>()
        override fun openScope() = queue.openScope()
        override fun initialize(context: Context, scope: NativeCommandQueue.Scope, onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call = error("unused")
        override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject, decode: (Any) -> T, onResult: (Result<T>) -> Unit): NativeCommandQueue.Call {
            if (command == "list_style_packs") {
                if (deferInstalled) installed += Pending(decode, onResult)
                else onResult(runCatching { decode(JSONArray()) })
            } else { this.args += args; reads += Pending(decode, onResult) }
            return queue.submitDecoded(scope, command, "{}", { error("unused") }, {})
        }
    }
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup) (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun entries(vararg names: String) = JSONArray(names.map { name -> JSONObject().put("id",name).put("name",name).put("description","Description").put("authorLogin","author") })
    @Test fun staleSearchFailureCannotPoisonCurrentResultAndRefreshPreservesRows() {
        val previous=Locale.getDefault(); Locale.setDefault(Locale.US)
        try {
            Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
                val gateway=Deferred(); val state=NativeMarketState()
                val view=NativeStyleMarketView(owner.get(),gateway,state,MainUiTheme.light(),{})
                owner.get().setContentView(view)
                gateway.reads[0].succeed(entries("Initial"))
                val search=all(view.searchBar).filterIsInstance<EditText>().single()
                search.setText("new")
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(281))
                gateway.reads[1].succeed(entries("Current"))
                gateway.reads[0].fail() // a hostile adapter delivering a cancelled late failure
                assertFalse(state.failure)
                assertEquals("Current",state.rows.single().name)
                val card=all(view).filterIsInstance<TextView>().single { it.text.toString()=="Current" }.parent
                view.refresh()
                gateway.reads[2].fail()
                assertTrue(state.failure)
                assertSame(card,all(view).filterIsInstance<TextView>().single { it.text.toString()=="Current" }.parent)
                view.close()
                val restored=NativeStyleMarketView(owner.get(),gateway,state,MainUiTheme.light(),{})
                assertEquals(3,gateway.reads.size)
                assertEquals("new",all(restored.searchBar).filterIsInstance<EditText>().single().text.toString())
                restored.close()
            }
        } finally { Locale.setDefault(previous) }
    }
    @Test fun preInstallationStatusReadCannotOverwriteNewerSharedInstallationState() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val gateway=Deferred().apply { deferInstalled=true }
            val state=NativeMarketState()
            val view=NativeStyleMarketView(owner.get(),gateway,state,MainUiTheme.light(),{})
            state.installationEpoch++
            val actual=NativeStyle("local-id","Installed","",true,true,"market-id")
            state.installed=listOf(actual)
            state.installedKnown=true
            gateway.installed.single().succeed(JSONArray())
            assertEquals(listOf(actual),state.installed)
            assertTrue(state.installedKnown)
            view.close()
        }
    }

    @Test fun loadMoreGrowsLimitAndDeduplicatesWithoutRebuildingExistingCards() {
        val previous=Locale.getDefault(); Locale.setDefault(Locale.US)
        try {
            Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
                val gateway=Deferred(); val state=NativeMarketState()
                val view=NativeStyleMarketView(owner.get(),gateway,state,MainUiTheme.light(),{})
                owner.get().setContentView(view)
                gateway.reads[0].succeed(entries(*(0 until 20).map { "Pack $it" }.toTypedArray()))
                val card=all(view).filterIsInstance<TextView>().single { it.text.toString()=="Pack 0" }.parent
                view.onViewportChanged(1000)
                assertEquals(1, gateway.reads.size)
                view.onViewportChanged(0)
                repeat(5) { view.onViewportChanged(0) }
                assertEquals(2, gateway.reads.size)
                assertTrue(all(view).filterIsInstance<TextView>().any { it.text == "Loading…" })
                assertTrue(all(view).filterIsInstance<Button>().none { it.text == "Load more" })
                assertEquals(40,gateway.args.last().getInt("limit"))
                gateway.reads[1].succeed(entries(*(0 until 40).map { "Pack $it" }.toTypedArray()))
                assertEquals(40,state.rows.size)
                assertSame(card,all(view).filterIsInstance<TextView>().single { it.text.toString()=="Pack 0" }.parent)
                view.onViewportChanged(0)
                gateway.reads[2].fail()
                repeat(3) { view.onViewportChanged(0) }
                assertEquals(3, gateway.reads.size) // No automatic retry storm on failure.
                all(view).filterIsInstance<Button>().single { it.text == "Retry" }.performClick()
                assertEquals(60, gateway.args.last().getInt("limit"))
                gateway.reads[3].succeed(entries(*(0 until 43).map { "Pack $it" }.toTypedArray()))
                assertEquals(43, state.rows.size)
                assertFalse(state.hasMore)
                assertTrue(all(view).filterIsInstance<TextView>().any { it.text == "All styles loaded" })
                repeat(3) { view.onViewportChanged(0) }
                assertEquals(4, gateway.reads.size)
                view.close()
                view.onViewportChanged(0)
                assertEquals(4, gateway.reads.size)
            }
        } finally { Locale.setDefault(previous) }
    }
}
