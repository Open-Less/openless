package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import com.openless.app.mainui.components.MainSettingsGroup
import com.openless.app.mainui.components.MainSettingsRow
import com.openless.app.mainui.components.MainUiTheme
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Before
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.ArrayDeque
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "zh-rCN-w320dp-h800dp-mdpi")
class NativeAdvancedSettingsViewTest {
    private lateinit var previousLocale: java.util.Locale
    @Before fun chineseCopy() { previousLocale = java.util.Locale.getDefault(); java.util.Locale.setDefault(java.util.Locale.SIMPLIFIED_CHINESE) }
    @After fun restoreLocale() { java.util.Locale.setDefault(previousLocale) }
    private class Host : NativeUiGateway {
        val requests = mutableListOf<String>()
        private val workers = ArrayDeque<Runnable>()
        var fail = false
        var mode = "traditional"
        var retentionDays = 30
        private val queue = NativeCommandQueue(Executor { workers.addLast(it) }, Executor { it.run() }) { command, _ ->
            requests += command
            if (fail) error("secret-token and raw host diagnostics must never appear")
            val value = when (command) {
                "get_credentials" -> JSONObject().put("pipelineMode", mode).put("activeAsrProvider", "secret-provider-id")
                    .put("activeLlmProvider", "secret-provider-id").put("asrConfigured", true).put("llmConfigured", false).put("omniConfigured", false)
                "get_settings_snapshot" -> JSONObject().put("revision", 7).put("preferences", JSONObject()
                    .put("themeMode", "system").put("historyRetentionDays", retentionDays).put("recordAudioForDebug", false))
                "get_host_port_status" -> JSONObject().put("schemaVersion", 1).put("recorder", "internal-recorder")
                    .put("readyForDistribution", false)
                else -> error("Unexpected command: $command")
            }
            JSONObject().put("value", value).toString()
        }
        override fun openScope() = queue.openScope()
        override fun initialize(context: Context, scope: NativeCommandQueue.Scope, onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call = error("not used")
        override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject, decode: (Any) -> T,
                                onResult: (Result<T>) -> Unit) = queue.submitDecoded(scope, command, args.toString(), { decode(JSONObject(it).get("value")) }, onResult)
        fun drain() { while (workers.isNotEmpty()) workers.removeFirst().run(); shadowOf(Looper.getMainLooper()).idle() }
    }
    private val commands = setOf("update_setting_fields", "get_credentials", "get_settings_snapshot", "get_host_port_status", "list_channels", "get_native_local_models")
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun texts(view: View) = all(view).filterIsInstance<TextView>().map { it.text.toString() }
    private fun row(view: View, title: String) = all(view).filterIsInstance<MainSettingsRow>().single {
        it.contentDescription.toString().split(", ").first() == title
    }
    private fun view(activity: Activity, host: Host, opened: MutableList<Page>, supported: Set<String> = commands) =
        NativeAdvancedSettingsView(activity, host, NativeMainCapabilities(supported, true, true, false), MainUiTheme.light()) { opened += it }

    @Test fun groupedChineseSummariesHaveRealActionsAndNeverExposeHostFields() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get(); val host = Host(); val opened = mutableListOf<Page>()
            val view = view(activity, host, opened)
            activity.setContentView(view); host.drain()
            assertEquals(listOf("数据与隐私", "应用信息"),
                all(view).filterIsInstance<MainSettingsGroup>().map { (it.getChildAt(0) as TextView).text.toString() })
            val copy = texts(view).joinToString(" ")
            listOf("secret-provider-id", "internal-recorder", "readyForDistribution", "traditional", "开发验收", "分发检查").forEach {
                assertFalse("Leaked $it", copy.contains(it))
            }
            listOf("语音与模型", "刷新检查", "悬浮球").forEach { assertFalse(copy.contains(it)) }
            assertFalse(host.requests.contains("get_credentials")); assertTrue(copy.contains("200 次"))
            assertTrue(copy.contains("不保留录音")); assertTrue(copy.contains("已连接"))
            assertFalse(row(view, "应用版本").isClickable)
            assertFalse(row(view, "数据服务").isClickable)
            assertTrue(opened.isEmpty())
            assertNull(shadowOf(activity).nextStartedActivity)
            assertFalse(copy.contains("输入法与系统权限")); assertFalse(copy.contains("麦克风权限"))
            row(view, "历史记录").performClick()
            assertTrue(opened.isEmpty())
            view.refreshPlatformStatus(); host.drain()
            assertEquals(2, host.requests.size)
            assertTrue(host.requests.all { it.startsWith("get_") })
            assertNull(shadowOf(activity).nextStartedActivity)
            view.close()
        }
    }
    @Test fun retentionRowsOpenRealEditorsWithFreshSnapshotNotPrivacyPage() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host(); val edits = mutableListOf<Pair<NativeSettingsSnapshot, Boolean>>()
            val view = NativeAdvancedSettingsView(owner.get(), host, NativeMainCapabilities(commands, true, true, false),
                MainUiTheme.light(), { snapshot, audio -> edits += snapshot to audio }) { fail("Must not navigate to static privacy") }
            row(view, "历史记录").performClick(); assertTrue(edits.isEmpty())
            host.drain()
            row(view, "历史记录").performClick(); row(view, "调试录音").performClick()
            assertEquals(listOf(false, true), edits.map { it.second })
            assertEquals(7L, edits.first().first.revision)
            view.close(); row(view, "历史记录").performClick(); assertEquals(2, edits.size)
        }
    }
    @Test fun failedReadsCanBeRetriedWithoutLeakingErrorsAndUnknownModesAreReadable() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host().apply { fail = true }; val view = view(owner.get(), host, mutableListOf())
            host.drain()
            assertTrue(texts(view).any { it.contains("重新进入此页") })
            assertFalse(texts(view).any { it.contains("secret-token") })
            host.fail = false; host.mode = "unknown-internal-mode"; host.retentionDays = 0
            view.close()
            val reopened = view(owner.get(), host, mutableListOf()); host.drain()
            assertTrue(texts(reopened).contains("200 次"))
            reopened.close()
            assertFalse(texts(view).any { it.contains("unknown-internal-mode") })
            view.close()
        }
    }
    @Test fun absentCapabilitiesDoNotCreateFakeModelOrPrivacyActions() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host(); val view = view(owner.get(), host, mutableListOf(), emptySet())
            host.drain()
            assertTrue(host.requests.isEmpty())
            assertFalse(row(view, "历史记录").isClickable)
            assertFalse(texts(view).contains("本地语音模型"))
            assertTrue(texts(view).contains("当前版本暂不支持"))
            view.close()
        }
    }
    @Test fun closingRetiresOutstandingReadsAndClickCallbacks() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host(); val opened = mutableListOf<Page>(); val view = view(owner.get(), host, opened)
            val before = texts(view)
            view.close(); host.drain()
            row(view, "历史记录").performClick(); view.refreshPlatformStatus()
            assertTrue(opened.isEmpty())
            assertEquals(before, texts(view))
            assertTrue(host.requests.isEmpty())
        }
    }
}
