package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import com.openless.app.mainui.components.MainUiTheme
import com.openless.app.mainui.components.NativeSwitch
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.ArrayDeque
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class NativePassOneSettingsTest {
    private class Host : NativeUiGateway {
        val writes = mutableListOf<JSONObject>()
        var revision = 3L
        val prefs = JSONObject().put("themeMode", "system").put("historyRetentionDays", 30).put("recordAudioForDebug", false)
            .put("cursorContextEnabled", true).put("polishSkipMaxChars", 8).put("polishContextWindowMinutes", 17).put("polishStrategyEnabled", false)
        private val workers = ArrayDeque<Runnable>()
        private val queue = NativeCommandQueue(Executor { workers.addLast(it) }, Executor { it.run() }) { command, payload ->
            val args = JSONObject(payload)
            val value = when (command) {
                "get_settings_snapshot" -> snapshot()
                "get_host_port_status" -> JSONObject().put("schemaVersion", 1)
                "update_setting_fields" -> {
                    writes += args
                    check(args.getLong("expectedRevision") == revision)
                    args.getJSONObject("edits").let { edits -> edits.keys().forEach { prefs.put(it.removePrefix("/"), edits.get(it)) } }
                    revision++; snapshot()
                }
                else -> error(command)
            }
            JSONObject().put("value", value).toString()
        }
        private fun snapshot() = JSONObject().put("preferences", JSONObject(prefs.toString())).put("revision", revision)
        override fun openScope() = queue.openScope()
        override fun initialize(context: Context, scope: NativeCommandQueue.Scope, onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call = error("unused")
        override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject, decode: (Any) -> T,
            onResult: (Result<T>) -> Unit) = queue.submitDecoded(scope, command, args.toString(), { decode(JSONObject(it).get("value")) }, onResult)
        fun drain() { while (workers.isNotEmpty()) workers.removeFirst().run() }
    }
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup) (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private val caps = NativeMainCapabilities(setOf("get_settings_snapshot", "update_setting_fields", "get_host_port_status"), true, true, false)

    @Test fun privacySwitchWritesCoreCasAndReflectsSavedStateWithoutReplaying() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host()
            val view = NativeAdvancedSettingsView(owner.get(), host, caps, MainUiTheme.light()) {}
            host.drain()
            val toggle = all(view).filterIsInstance<NativeSwitch>().single()
            assertTrue(toggle.isChecked)
            toggle.performClick(); assertFalse(toggle.isEnabled)
            host.drain()
            assertEquals(1, host.writes.size)
            assertEquals(3L, host.writes.single().getLong("expectedRevision"))
            assertFalse(host.prefs.getBoolean("cursorContextEnabled"))
            assertFalse(all(view).filterIsInstance<NativeSwitch>().single().isChecked)
            view.close()
        }
    }
    @Test fun advancedPolishShowsStoredValuesAndPersistsStrategyThroughCas() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host()
            val view = NativePolishSettingsView(owner.get(), host, caps, MainUiTheme.light())
            host.drain()
            val text = all(view).filterIsInstance<TextView>().map { it.text.toString() }
            assertTrue(text.contains("8")); assertTrue(text.contains("17"))
            all(view).filterIsInstance<NativeSwitch>().single().performClick()
            host.drain()
            assertEquals(3L, host.writes.single().getLong("expectedRevision"))
            assertTrue(host.prefs.getBoolean("polishStrategyEnabled"))
            assertTrue(all(view).filterIsInstance<NativeSwitch>().single().isChecked)
            view.close()
        }
    }
    @Test fun activeIdentitySurvivesAFilteredOrUnreadyChannelList() {
        val rows = JSONArray().put(JSONObject().put("id", "ready-first").put("name", "Ready").put("providerType", "openai").put("enabled", true))
            .put(JSONObject().put("id", "actual-active").put("name", "Unready").put("providerType", "openai").put("enabled", true))
        val page = NativeScreenData.channels(JSONObject().put("total", 2).put("items", rows)
            .put("activeChannelId", "actual-active").put("activeChannelReady", false))
        assertEquals("actual-active", page.activeChannelId)
        assertFalse(page.activeChannelReady)
        assertNotEquals(page.items.first().id, page.activeChannelId)
    }
}
