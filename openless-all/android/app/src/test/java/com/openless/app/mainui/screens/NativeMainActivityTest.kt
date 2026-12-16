package com.openless.app.mainui.screens

import com.openless.app.mainui.components.NativeSheetDialog
import com.openless.app.mainui.components.NativeSegmentedControl
import android.app.Application
import android.content.Context
import android.content.DialogInterface
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import com.openless.app.MainActivity
import com.openless.app.mainui.compose.host.HostModeResolver
import com.openless.app.mainui.components.FloatingMainDock
import com.openless.app.mainui.components.MainSettingsGroup
import com.openless.app.mainui.components.MainSettingsRow
import com.openless.app.mainui.components.MainProductRow
import com.openless.app.mainui.components.MainUiTheme
import com.openless.app.mainui.components.dp
import com.openless.app.mainui.capture.MainRecordingCard
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeCoreEvents
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.core.NativeUiGatewayOwner
import com.openless.app.mainui.navigation.NativeEntryPoints
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import org.robolectric.shadows.ShadowDialog
import org.robolectric.Shadows.shadowOf
import org.robolectric.util.ReflectionHelpers
import java.util.ArrayDeque
import java.util.Locale
import java.util.concurrent.Executor

class GatewayTestApplication : Application(), NativeUiGatewayOwner {
    var fake = UiFixtureGateway()
    override val nativeUiGateway: NativeUiGateway get() = fake
}

class UiFixtureGateway : NativeUiGateway {
    private val work = ArrayDeque<Runnable>()
    private val main = Handler(Looper.getMainLooper())
    val commands = mutableListOf<String>()
    val mutationArguments = mutableListOf<JSONObject>()
    var duringMutation: (() -> Unit)? = null
    var failCapabilities = false
    var startupTheme = "system"
    var voiceSupported = false
    var failMutation = false
    var failNextHistory = false
    var settingsSupported = false
    var settingsWritable = true
    var batchAPorts = false
    var providerCatalogOverride: JSONArray? = null
    var loginRecovery = false
    var pendingLogin: JSONObject? = null
    var marketFeedSize: Int? = null
    var batchBPorts = false
    var omniModelPorts = false
    var activeOmni = "custom"
    var configuredOmni = JSONArray().put("custom")
    var modelPhase: String? = null
    var modelBytes = 0L
    var modelInstalled = false
    var localActive = false
    var failModelRead = false
    var failModelActivationAck = false
    var channelEnabled = true
    var channelsOverride: JSONArray? = null
    var activeChannelId = "channel1"
    var activeChannelReady = true
    var channelTestOk = true
    var failChannelTest = false
    var translationWritable = true
    var marketInstalled = false
    var failStyleList = false
    var nativeStylePorts = false
    var styleDeleted = false
    var failActivationAck = false
    var legacyModels = JSONArray()
    var duringVocabularyRead: (() -> Unit)? = null
    var failMarketDetail = false
    var styleEnabled = true
    var styleActive = false
    var failSettingMutation = false
    var marketActive = false
    var deletedHistory = mutableSetOf<String>()
    var deletedVocabulary = mutableSetOf<String>()
    var preferences = JSONObject().put("themeMode", "system").put("historyRetentionDays", 30)
        .put("recordAudioForDebug", false).put("androidOverlayTrigger", "background").put("translationTargetLanguage", "English")
        .put("audioEnhancementEnabled", false).put("audioDsp", JSONObject().put("noiseReduction", "rnnoise").put("agcEnabled", true).put("dereverbLevel", 0))
    private var revision = 7L
    var pagedHistorySupported = false
    var emptyHistory = false
    var failActivity = false
    var failCount = false
    var failDetailRead = false
    val historyOverrides = mutableMapOf<Int, JSONObject>()
    var activityResponse = JSONArray()
    val requests = mutableListOf<Pair<String, JSONObject>>()
    private val queue = NativeCommandQueue(Executor { work.addLast(it) }, Executor { main.post(it) }) { command, raw ->
        commands.add(command)
        val args = JSONObject(raw)
        requests.add(command to args)
        val value: Any = when (command) {
            "test_initialize" -> JSONObject().put("contractVersion", "2.0.0").put("backend", JSONObject().put("running", true))
                .put("preferences",JSONObject().put("themeMode",startupTheme))
            "get_native_capabilities" -> if (failCapabilities) error("fixture capabilities unavailable") else capabilities()
            "get_history_count" -> { if (failCount) error("fixture count failure"); if (emptyHistory) 0 else 120 }
            "get_activity_stats" -> { if (failActivity) error("fixture activity failure"); activityResponse }
            "get_history_page" -> {
                if (failDetailRead && args.getInt("limit") == 100) error("fixture detail failure")
                if (failNextHistory) { failNextHistory = false; error("fixture read failure") }
                val rows = historyItems()
                JSONObject().put("total", rows.length()).put("items", JSONArray().apply {
                    for (i in args.getInt("offset") until minOf(rows.length(), args.getInt("offset") + args.getInt("limit"))) put(rows.getJSONObject(i))
                })
            }
            "get_history" -> {
                if (failNextHistory) { failNextHistory = false; error("fixture read failure") }
                historyItems()
            }
            "list_vocab" -> JSONArray().apply { if ("v1" !in deletedVocabulary) put(JSONObject().put("id", "v1").put("phrase", "Existing phrase").put("note", "Actual note").put("enabled", true)) }
            "get_native_translation_config" -> JSONObject().put("targetLanguage", preferences.getString("translationTargetLanguage"))
                .put("effective", preferences.getString("translationTargetLanguage").isNotEmpty())
                .put("revision", revision).put("writable", translationWritable)
                .put("catalog", JSONArray().put(JSONObject().put("code", "en").put("nativeName", "English"))
                    .put(JSONObject().put("code", "ja").put("nativeName", "日本語"))
                    .put(JSONObject().put("code", "ko").put("nativeName", "한국어"))
                    .put(JSONObject().put("code", "fr").put("nativeName", "Français"))
                    .put(JSONObject().put("code", "es").put("nativeName", "Español")))
            "get_native_vocabulary_page" -> {
                val rows = (0..58).map { index ->
                    val source = if (index < 57) "learned" else "manual"
                    JSONObject().put("id", "term-$index").put("phrase", "Phrase $index").put("source", source)
                        .put("enabled", index != 58)
                }.filter { args.getString("source").let { source -> source == "all" || source == it.getString("source") } }
                duringVocabularyRead?.invoke()
                val filtered=rows.filter{args.optString("query").let{query->query.isBlank()||it.getString("phrase").contains(query,true)}}
                JSONObject().put("total", filtered.size).put("items", JSONArray(filtered.drop(args.getInt("offset")).take(args.getInt("limit"))))
            }
            "list_style_packs" -> if (failStyleList) error("fixture style list unavailable") else JSONArray().put(JSONObject().put("id", "style1").put("name", "Actual style").put("description", "Stored description").put("enabled", styleEnabled).put("active",styleActive)).apply {
                if (marketInstalled) put(JSONObject().put("id", "installed-fixture").put("originPackId", "fixture-market").put("name", "Actual market pack")
                    .put("description", "Market description").put("enabled", true).put("active", marketActive))
            }
            "get_native_styles_snapshot" -> nativeStyleSnapshot()
            "get_native_style_detail" -> nativeStyleSnapshot().let { packs ->
                (0 until packs.length()).map { packs.getJSONObject(it) }.single { it.getString("id") == args.getString("id") }
            }
            "set_native_style_enabled" -> { styleEnabled = args.getBoolean("enabled"); if (!styleEnabled) styleActive = false; nativeStyleSnapshot() }
            "remove_native_style_pack" -> { check(args.getString("id") == "style1"); styleDeleted = true; styleActive = false; nativeStyleSnapshot() }
            "reset_native_style_pack" -> nativeStyleSnapshot()
            "get_settings_snapshot" -> JSONObject().put("revision", revision).put("preferences", preferences)
            "update_setting_fields" -> {
                mutationArguments.add(args)
                check(args.getLong("expectedRevision") == revision)
                val edits = args.getJSONObject("edits")
                for (key in edits.keys()) {
                    val path = key.removePrefix("/").split('/')
                    if (path.size == 2) preferences.getJSONObject(path[0]).put(path[1], edits.get(key))
                    else preferences.put(path[0], edits.get(key))
                }
                revision++
                if (failSettingMutation) error("fixture settings acknowledgement lost")
                JSONObject().put("revision", revision).put("preferences", preferences)
            }
            "get_native_omni_status" -> JSONObject().put("activeOmniProvider", activeOmni).put("configuredProviders", configuredOmni)
            "set_native_omni_provider" -> { activeOmni = args.getString("id"); JSONObject().put("activeOmniProvider", activeOmni) }
            "list_provider_models" -> JSONObject().put("models", JSONArray(listOf("remote-audio")))
            "get_native_local_models" -> { if (failModelRead) error("fixture model status unavailable"); JSONObject()
                .put("models", JSONArray().put(JSONObject().put("target", JSONObject().put("runtime", "sherpa_onnx").put("modelId", "sense-voice-small-zh"))
                    .put("displayName", "SenseVoice").put("family", "sense_voice").put("installed", modelInstalled).put("downloadedBytes", modelBytes)))
                .put("activeModel", if (localActive) "sense-voice-small-zh" else JSONObject.NULL)
                .put("fallbackModel", "sense-voice-small-zh").put("fallbackEnabled", preferences.optBoolean("localAsrFallbackEnabled"))
                .put("download", modelPhase?.let { JSONObject().put("modelId", "sense-voice-small-zh").put("phase", it)
                    .put("bytesDownloaded", modelBytes).put("bytesTotal", 4L * 1024 * 1024) } ?: JSONObject.NULL) }
            "start_native_model_download" -> { modelPhase = "downloading"; JSONObject.NULL }
            "cancel_native_model_download" -> { modelPhase = "cancelled"; JSONObject.NULL }
            "cleanup_native_model" -> { modelPhase = null; modelBytes = 0; JSONObject.NULL }
            "activate_native_model" -> { check(modelInstalled); localActive = true; if (failModelActivationAck) error("fixture activation acknowledgement lost"); JSONObject() }
            "disable_native_model" -> { localActive = false; JSONObject.NULL }
            "delete_native_model" -> { check(!localActive); modelInstalled = false; modelBytes = 0; modelPhase = null; JSONObject.NULL }
            "get_native_channel_fields" -> JSONObject().put("endpoint", "https://fixture.example/v1").put("model", "fixture-model")
            "validate_native_channel" -> { if (failChannelTest) error("fixture test failure"); JSONObject().put("ok", channelTestOk).put("latencyMs", 34) }
            "create_channel" -> "new-fixture-channel"
            "set_credential" -> { mutationArguments.add(args); JSONObject() }
            "rename_channel", "set_channel_enabled", "reorder_channels", "delete_channel" -> {
                mutationArguments.add(args)
                if (command == "reorder_channels" && args.getString("kind") == "asr") localActive = false
                if (command == "set_channel_enabled") channelEnabled = args.getBoolean("enabled")
                JSONObject.NULL
            }
            "get_native_account_status" -> JSONObject().put("signedIn", !loginRecovery || pendingLogin == null).put("login","fixture-user")
            "restore_native_sign_in" -> pendingLogin ?: JSONObject.NULL
            "cloud_sync_e2ee_poll_sign_in" -> { pendingLogin = null; JSONObject().put("status","signed_in").put("account",JSONObject().put("login","fixture-user")) }
            "cloud_sync_e2ee_status" -> JSONObject().put("authState", "signed_in").put("syncState", "unlock_required")
                .put("serviceOrigin", "https://apic.openless.top:9443").put("account", JSONObject().put("login", "fixture-user"))
            "list_native_marketplace" -> marketFeedSize?.let { count ->
                JSONArray((0 until minOf(count, args.getInt("limit"))).map { index ->
                    JSONObject().put("id", "market-$index").put("name", "Market $index")
                        .put("description", "Market description").put("authorLogin", "fixture-author")
                })
            } ?: JSONArray().put(JSONObject().put("id", "fixture-market").put("name", "Actual market pack")
                .put("description", "Market description").put("authorLogin", "fixture-author"))
            "get_native_marketplace_detail" -> { if(failMarketDetail) error("fixture marketplace offline"); JSONObject().put("id", args.getString("id"))
                .put("name", "Actual market pack").put("description", "Market description").put("authorLogin", "fixture-author")
                .put("version", "1.0").put("baseMode", "light").put("prompt", "Actual prompt") }
            "activate_native_style" -> if(args.getString("id")=="style1") {
                styleEnabled=true;styleActive=true
                JSONObject().put("id","style1").put("name","Actual style").put("description","Stored description").put("enabled",true).put("active",true)
            } else {
                check(args.getString("id")=="installed-fixture");marketActive=true
                if(failActivationAck)error("fixture activation acknowledgement lost")
                JSONObject().put("id","installed-fixture").put("originPackId","fixture-market").put("name","Actual market pack").put("description","Market description").put("enabled",true).put("active",true)
            }
            "install_native_marketplace_pack" -> {
                marketInstalled = true
                if (command == "activate_native_style") { check(args.getString("id") == "installed-fixture"); marketActive = true }
                JSONObject().put("id", "installed-fixture").put("originPackId", "fixture-market").put("name", "Actual market pack")
                    .put("description", "Market description").put("enabled", true).put("active", marketActive)
            }
            "delete_native_history_entry" -> { mutationArguments.add(args); deletedHistory += args.getString("id"); JSONObject().put("recordingFilesRemoved", true) }
            "get_credentials" -> JSONObject().put("activeAsrProvider", "whisper").put("activeLlmProvider", "openai")
                .put("pipelineMode", "traditional").put("asrConfigured", true).put("llmConfigured", false).put("omniConfigured", false)
            "list_provider_descriptors" -> providerCatalogOverride ?: if (args.getString("kind") == "omni") JSONArray().put(JSONObject().put("providerType", "custom")
                .put("labelKey", "custom").put("authRequirement", "api_key").put("staticModels", JSONArray(listOf("preset-audio"))))
            else JSONArray().put(JSONObject().put("providerType", "fixture-provider")
                .put("labelKey", "fixture.provider").put("authRequirement", "api_key"))
                .put(JSONObject().put("providerType", "openai").put("labelKey", "openai").put("authRequirement", "api_key"))
            "list_local_models" -> legacyModels
            "get_host_port_status" -> JSONObject().put("schemaVersion", 1).put("readyForDistribution", false).put("recorder", "fixture-recorder").put("textInsertion", "fixture-insertion").put("overlayControl", "not-implemented")
            "get_settings" -> JSONObject().put("themeMode", "system").put("historyRetentionDays", 30).put("recordAudioForDebug", false)
            "list_channels" -> (channelsOverride ?: JSONArray().put(JSONObject().put("id", "channel1").put("name", "Added channel").put("providerType", "openai").put("enabled", channelEnabled))).let { items ->
                JSONObject().put("items", items).put("total", items.length()).put("activeChannelId", activeChannelId).put("activeChannelReady", activeChannelReady)
            }
            "add_vocab", "update_vocab", "update_native_vocabulary_entry", "remove_vocab", "set_vocab_enabled" -> {
                mutationArguments.add(args)
                duringMutation?.invoke()
                if (failMutation) error("fixture mutation acknowledgement lost")
                if (command == "remove_vocab") deletedVocabulary += args.getString("id")
                if (command == "add_vocab") JSONObject().put("id", "created").put("phrase", args.getString("phrase")).put("enabled", true)
                else JSONObject.NULL
            }
            else -> error("Unexpected test host command: $command")
        }
        JSONObject().put("ok", true).put("value", value).toString()
    }
    private fun historyItems() = JSONArray().apply {
        if (!emptyHistory) repeat(120) { index -> if ("h$index" !in deletedHistory) put(historyOverrides[index] ?: JSONObject().put("id", "h$index")
            .put("createdAt", "2026-11-28T00:00:00Z").put("rawTranscript", "Original $index")
            .put("finalText", "Record $index").put("hasAudioRecording", false)) }
    }
    private fun nativeStyleSnapshot() = JSONArray().put(JSONObject().put("id", "builtin.raw").put("name", "Raw")
        .put("description", "No polishing").put("enabled", true).put("active", !styleActive).put("kind", "builtin")
        .put("version", "1.0").put("baseMode", "raw").put("prompt", "Raw prompt").put("examples", JSONArray())).apply {
        if (!styleDeleted) put(JSONObject().put("id", "style1").put("name", "Actual style").put("description", "Stored description")
            .put("enabled", styleEnabled).put("active", styleActive).put("kind", "imported").put("version", "1.2").put("baseMode", "formal")
            .put("prompt", "Real installed prompt").put("examples", JSONArray().put(JSONObject().put("input", "Real input").put("output", "Real output"))))
    }
    private fun capabilities() = JSONObject().put("contractVersion", "2.0.0")
        .put("platform", JSONObject().put("supportsInAppDictation", voiceSupported).put("supportsOverlay", false))
        .put("supportedCommands", JSONArray(listOf("get_history_count", "get_activity_stats", "get_history", "list_vocab",
            "list_style_packs", "get_settings", "list_channels", "add_vocab", "update_vocab", "remove_vocab", "set_vocab_enabled") +
            (if (settingsSupported) listOf("get_settings_snapshot", "get_credentials", "list_provider_descriptors", "list_local_models", "get_host_port_status") else emptyList()) +
            (if (settingsSupported && settingsWritable) listOf("update_setting_fields") else emptyList()) +
            (if (pagedHistorySupported) listOf("get_history_page") else emptyList()) +
            (if (batchAPorts) listOf("get_native_channel_fields", "validate_native_channel", "create_channel", "set_credential", "rename_channel",
                "set_channel_enabled", "reorder_channels", "delete_channel", "get_native_account_status", "cloud_sync_e2ee_status", "list_native_marketplace",
                "get_native_marketplace_detail", "install_native_marketplace_pack", "activate_native_style", "delete_native_history_entry", "update_native_vocabulary_entry") else emptyList()) +
            (if (nativeStylePorts) listOf("get_native_styles_snapshot", "get_native_style_detail", "set_native_style_enabled", "reset_native_style_pack", "remove_native_style_pack", "import_native_style_pack", "activate_native_style") else emptyList()) +
            (if (loginRecovery) listOf("restore_native_sign_in", "cloud_sync_e2ee_poll_sign_in") else emptyList()) +
            (if (batchBPorts) listOf("get_native_translation_config", "get_native_vocabulary_page") else emptyList()) +
            (if (omniModelPorts) listOf("get_native_omni_status", "set_native_omni_provider", "list_provider_models", "get_native_local_models",
                "start_native_model_download", "cancel_native_model_download", "cleanup_native_model", "activate_native_model",
                "disable_native_model", "delete_native_model") else emptyList())))
        .put("portStatus", JSONObject().put("readyForDistribution", false))

    override fun openScope(): NativeCommandQueue.Scope = queue.openScope()
    override fun initialize(context: Context, scope: NativeCommandQueue.Scope, onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call =
        queue.submitDecoded(scope, "test_initialize", "{}", { JSONObject(it).getJSONObject("value") }, onResult)
    override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject,
                            decode: (Any) -> T, onResult: (Result<T>) -> Unit): NativeCommandQueue.Call =
        queue.submitDecoded(scope, command, args.toString(), { decode(JSONObject(it).get("value")) }, onResult)
    fun drainWorker() { while (work.isNotEmpty()) work.removeFirst().run() }
    fun hasWork(): Boolean = work.isNotEmpty()
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = GatewayTestApplication::class, manifest = Config.NONE,
    qualifiers = "w400dp-h800dp-mdpi")
@LooperMode(LooperMode.Mode.PAUSED)
class NativeMainActivityTest {
    private lateinit var previousLocale: Locale
    private lateinit var host: UiFixtureGateway
    private var controller: ActivityController<MainActivity>? = null
    private fun mainLooper() = shadowOf(Looper.getMainLooper())
    @Before fun setup() {
        previousLocale = Locale.getDefault(); Locale.setDefault(Locale.US)
        host = UiFixtureGateway()
        (RuntimeEnvironment.getApplication() as GatewayTestApplication).fake = host
    }
    @After fun cleanup() {
        controller?.let { if (!it.get().isDestroyed) it.pause().stop().destroy() }
        controller = null
        mainLooper().idle()
        Locale.setDefault(previousLocale)
    }
    private fun start(destination: String? = null, panel: String? = null): MainActivity {
        val intent = Intent(RuntimeEnvironment.getApplication(), MainActivity::class.java)
            .putExtra(HostModeResolver.EXTRA_FORCE_VIEWS, true)
        destination?.let { intent.putExtra(NativeEntryPoints.EXTRA_DESTINATION, it) }
        panel?.let { intent.putExtra(NativeEntryPoints.EXTRA_PANEL, it) }
        controller = Robolectric.buildActivity(MainActivity::class.java, intent).setup().visible()
        settle()
        return controller!!.get()
    }
    private fun settle() {
        repeat(10) { host.drainWorker(); mainLooper().idle() }
        controller?.get()?.let { layout(it) }
        mainLooper().idle()
    }
    private fun root(activity: MainActivity): ViewGroup =
        (activity.findViewById<ViewGroup>(android.R.id.content)).getChildAt(0) as ViewGroup
    private fun layout(activity: MainActivity) {
        root(activity).measure(View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY))
        root(activity).layout(0, 0, 400, 800)
    }
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun texts(view: View): List<String> = all(view).filterIsInstance<TextView>().map { it.text.toString() }
    private fun dock(activity: MainActivity) = all(root(activity)).filterIsInstance<FloatingMainDock>().single()
    private fun tapDock(activity: MainActivity, label: String) {
        // Secondary pages have no Dock. Return through the real back dispatcher first.
        repeat(4) { if (dock(activity).visibility != View.VISIBLE) { activity.onBackPressedDispatcher.onBackPressed(); settle() } }
        if (label in listOf("History", "Market", "Translate")) {
            val fab = (dock(activity).getChildAt(1) as android.widget.LinearLayout).getChildAt(0)
            assertTrue(fab.performClick()); settle()
            val overlay = ReflectionHelpers.getField<android.widget.FrameLayout>(dock(activity), "menu")
            assertTrue(all(overlay).filterIsInstance<TextView>().single { it.text.toString() == label }.performClick()); settle()
        } else {
            val target = if (label == "Style") "My styles" else label
            val button = all(dock(activity)).filterIsInstance<com.openless.app.mainui.components.NativeDockItem>().single { it.text.toString() == target }
            assertTrue("Native dock button must be enabled", button.isEnabled)
            assertTrue(button.performClick()); settle()
        }
        mainLooper().idleFor(java.time.Duration.ofMillis(240)); settle()
    }
    /** Legacy test vocabulary traverses the new real entry chain rather than restoring removed L1 shortcuts. */
    private fun tapSettingsRow(activity: MainActivity, label: String) {
        if (label == "Appearance") { tapSettingsRow(activity, "Language and appearance"); return }
        if (label == "Keyboard and floating overlay" && all(root(activity)).any { it is NativeSettingsHomeView }) {
            tapSettingsRow(activity, "Check system permissions"); return
        }
        if (label == "Advanced settings") { tapSettingsRow(activity, "Developer mode"); tapSettingsRow(activity, "Status checks"); return }
        if (label == "Translation" && all(root(activity)).any { it is NativeSettingsHomeView }) { tapDock(activity, "Translate"); return }
        if (label == "Local speech models" && all(root(activity)).any { it is NativeSettingsHomeView }) { tapSettingsRow(activity, "Speech settings"); tapSettingsRow(activity, "Manage Sherpa models"); return }
        if (label == "Added channel") {
            if (all(root(activity)).none { it.contentDescription == "Configure Added channel" }) tapSettingsRow(activity, "Custom speech API")
            all(root(activity)).first { it.contentDescription == "Configure Added channel" }.performClick(); settle(); return
        }
        if (label in listOf("Account and cloud sync", "Language and appearance", "Developer mode", "Add OpenLess keyboard") && all(root(activity)).none { it is MainSettingsRow && it.contentDescription.toString().substringBefore(',') == label }) tapDock(activity, "Settings")
        val row = all(root(activity)).first { (it is MainSettingsRow && it.contentDescription.toString().substringBefore(',') == label) || (it is android.widget.LinearLayout && it.tag == label) }
        assertTrue(row.performClick()); settle()
    }
    private fun button(view: View, label: String): Button = all(view).filterIsInstance<Button>().single { it.text.toString() == label }
    private fun latestDialog(): NativeSheetDialog = (ShadowDialog.getLatestDialog() as NativeSheetDialog).also { assertTrue(it.isShowing) }
    private fun addEditor(activity: MainActivity): NativeSheetDialog {
        tapDock(activity, "Words")
        assertTrue(all(root(activity)).single { it.contentDescription == "Add phrase" }.performClick()); settle()
        val dialog = latestDialog()
        all(dialog.window!!.decorView).filterIsInstance<EditText>().first().setText("New native phrase")
        return dialog
    }
    private fun mutationCount() = host.commands.count { it in listOf("add_vocab", "update_vocab", "remove_vocab", "set_vocab_enabled") }

    @Test fun overviewUsesHeroAndThreeLedgerMetricsWithoutReadingHistoryOrStartingRecording() {
        host.pagedHistorySupported = true; host.settingsSupported = true
        host.activityResponse = JSONArray().put(JSONObject().put("date", java.time.LocalDate.now().toString())
            .put("count", 2).put("chars", 321).put("durationMs", 10000))
        val activity = start()
        val dashboard = all(root(activity)).filterIsInstance<NativeOverviewView>().single()
        assertTrue(texts(dashboard).containsAll(listOf("321", "2", "≈7")))
        assertEquals(1, all(dashboard).filterIsInstance<android.widget.HorizontalScrollView>().size)
        assertTrue(all(root(activity)).none { it is MainRecordingCard })
        assertTrue(host.commands.none { it in setOf("get_host_port_status", "get_history", "get_history_page", "get_history_count") })
        assertNull(shadowOf(activity).lastRequestedPermission)
        all(dashboard).single { it.contentDescription?.toString()?.startsWith("Total sessions,") == true }.performClick(); settle()
        assertEquals(View.GONE, dock(activity).visibility)
        assertEquals(50, host.requests.last { it.first == "get_history_page" }.second.getInt("limit"))
    }
    @Test fun overviewShortcutsKeepAndroidKeyboardOverlaySpeechAndRecordingCapabilities() {
        val activity = start()
        fun shortcut(label: String) { all(root(activity)).single { it.contentDescription == label }.performClick(); settle() }
        shortcut("Keyboard settings")
        assertEquals(com.openless.app.OpenLessKeyboardSettingsActivity::class.java.name, shadowOf(activity).nextStartedActivity.component!!.className)
        shortcut("Floating overlay & permissions")
        assertTrue(all(root(activity)).any { it is NativeInputSettingsView })
        assertEquals(View.GONE, dock(activity).visibility)
        tapDock(activity, "Home")
        shortcut("Speech settings")
        assertTrue(all(root(activity)).any { it is NativeSpeechSettingsView })
        tapDock(activity, "Home")
        shortcut("In-app recording")
        assertEquals(1, all(root(activity)).filterIsInstance<MainRecordingCard>().size)
        assertEquals(View.GONE, dock(activity).visibility)
        assertNull(shadowOf(activity).lastRequestedPermission)
    }
    private fun detail(activity: MainActivity) = all(root(activity)).filterIsInstance<NativeHistoryDetailView>().single()
    private fun openRecord(activity: MainActivity, index: Int = 0) {
        val row = all(root(activity)).filterIsInstance<NativeHistoryCard>().single { it.recordId == "h$index" }
        assertTrue(row.performClick()); settle()
    }
    @Test fun fullscreenHistoryCloseAndSystemBackKeepSourceScrollAndTabBackStack() {
        val activity = start()
        tapDock(activity, "History")
        val source = all(root(activity)).filterIsInstance<ScrollView>().single()
        source.scrollTo(0, 300)
        val clearance = source.paddingBottom
        openRecord(activity)
        assertEquals(View.INVISIBLE, source.visibility)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, source.importantForAccessibility)
        assertEquals(clearance, source.paddingBottom)
        assertEquals(View.GONE, dock(activity).visibility)
        assertTrue(all(dock(activity)).filterIsInstance<com.openless.app.mainui.components.NativeDockItem>().none { it.isEnabled })
        val body = detail(activity).parent as View
        assertEquals(body.height - body.paddingTop - body.paddingBottom, detail(activity).height)
        assertNull(ShadowDialog.getLatestDialog())
        val reads = host.commands.toList()
        detail(activity).closeButton.performClick(); settle()
        assertEquals(View.VISIBLE, source.visibility)
        assertEquals(300, source.scrollY)
        assertEquals(reads, host.commands)
        openRecord(activity)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertFalse(activity.isFinishing)
        assertTrue(all(root(activity)).none { it is NativeHistoryDetailView })
        assertEquals(View.GONE, dock(activity).visibility)
        assertEquals(300, source.scrollY)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals("Home", all(dock(activity)).filterIsInstance<com.openless.app.mainui.components.NativeDockItem>().single { it.isSelected }.text.toString())
    }
    @Test fun recreationRestoresDetailIdentityScrollAndLoadedSourcePagesWithoutBundlingText() {
        host.pagedHistorySupported = true
        val raw = "Original 105\n" + "long transcript line\n".repeat(400)
        host.historyOverrides[105] = JSONObject().put("id", "h105").put("createdAt", "2026-11-28T00:00:00Z")
            .put("rawTranscript", raw).put("finalText", "Record 105").put("hasAudioRecording", JSONObject.NULL)
        val activity = start("history")
        repeat(2) { button(root(activity), "Load more").performClick(); settle() }
        val source = all(root(activity)).filterIsInstance<ScrollView>().single()
        source.scrollTo(0, Int.MAX_VALUE)
        val sourceY = source.scrollY
        assertTrue(sourceY > 4000)
        openRecord(activity, 105)
        detail(activity).scroll.scrollTo(0, 300)
        val state = android.os.Bundle()
        controller!!.saveInstanceState(state)
        assertEquals("h105", state.getString("main.historyDetailId"))
        assertEquals(120, state.getInt("main.historyShown"))
        assertFalse(state.toString().contains(raw))
        controller!!.recreate(); settle()
        val recreated = controller!!.get()
        assertEquals(View.GONE, dock(recreated).visibility)
        assertTrue(texts(detail(recreated)).contains(raw))
        assertTrue(texts(detail(recreated)).contains("Recording availability is unknown for this record."))
        assertEquals(300, detail(recreated).scroll.scrollY)
        val restoredSource = all(root(recreated)).filterIsInstance<ScrollView>().single { it !== detail(recreated).scroll }
        assertEquals(sourceY, restoredSource.scrollY)
        assertTrue(texts(restoredSource).contains("Record 119"))
        activity.onCoreEvent("history", "{}") // destroyed Activity cannot affect the recreated page
        recreated.onCoreEvent("history", "{}")
        mainLooper().idleFor(java.time.Duration.ofMillis(300))
        assertEquals(View.GONE, dock(recreated).visibility)
        assertTrue(texts(detail(recreated)).contains(raw))
        recreated.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.GONE, dock(recreated).visibility)
        assertEquals(sourceY, all(root(recreated)).filterIsInstance<ScrollView>().single().scrollY)
    }
    @Test fun detailRestoreFailureCanRetryAndMissingRecordStillHasCloseNavigation() {
        host.pagedHistorySupported = true
        val activity = start("history")
        openRecord(activity)
        host.failDetailRead = true
        controller!!.recreate(); settle()
        var recreated = controller!!.get()
        assertTrue(texts(detail(recreated)).contains("Could not load this record. Please retry."))
        assertEquals(View.GONE, dock(recreated).visibility)
        host.failDetailRead = false
        button(detail(recreated), "Retry").performClick(); settle()
        assertTrue(texts(detail(recreated)).contains("Original 0"))
        host.emptyHistory = true
        controller!!.recreate(); settle()
        recreated = controller!!.get()
        assertTrue(texts(detail(recreated)).any { it.contains("no longer available") })
        assertTrue(all(detail(recreated)).filterIsInstance<Button>().none { it.text == "Copy result" })
        detail(recreated).closeButton.performClick(); settle()
        assertEquals(View.GONE, dock(recreated).visibility)
        assertFalse(recreated.isFinishing)
    }
    @Test fun closingDuringRestorationFencesPendingReadsAndNeverResurrectsDetail() {
        host.pagedHistorySupported = true
        host.historyOverrides[0] = JSONObject().put("id", "h0").put("createdAt", "timestamp")
            .put("rawTranscript", "long original line\n".repeat(300)).put("finalText", "Record 0")
        val activity = start("history")
        all(root(activity)).filterIsInstance<ScrollView>().single().scrollTo(0, 300)
        openRecord(activity)
        detail(activity).scroll.scrollTo(0, 250)
        val state = android.os.Bundle()
        controller!!.saveInstanceState(state)
        controller!!.pause().stop().destroy()
        val restored = Intent(RuntimeEnvironment.getApplication(), MainActivity::class.java)
            .putExtra(HostModeResolver.EXTRA_FORCE_VIEWS, true)
        controller = Robolectric.buildActivity(MainActivity::class.java, restored).create(state).start().resume().visible()
        host.drainWorker(); mainLooper().idle() // initialize -> capability request
        host.drainWorker(); mainLooper().idle() // capabilities -> source and detail reads queued
        val recreated = controller!!.get()
        assertTrue(texts(detail(recreated)).contains("Loading record…"))
        val pendingState = android.os.Bundle()
        controller!!.saveInstanceState(pendingState)
        assertEquals(250, pendingState.getInt("main.historyDetailScroll"))
        assertEquals(300, pendingState.getBundle("main.scrolls")!!.getInt("HISTORY:MY_STYLES"))
        detail(recreated).closeButton.performClick()
        settle()
        assertTrue(all(root(recreated)).none { it is NativeHistoryDetailView })
        assertEquals(View.GONE, dock(recreated).visibility)
        assertTrue(texts(root(recreated)).contains("Record 0"))
    }
    @Test fun detailPageCopiesFullTextsAndSharesBothThroughSystemChooserWithoutClosing() {
        val raw = "Original 0\n" + "原文😀".repeat(500)
        val result = "Record 0\n" + "结果😀".repeat(500)
        host.historyOverrides[0] = JSONObject().put("id", "h0").put("createdAt", "2026-11-28T00:00:00Z")
            .put("rawTranscript", raw).put("finalText", result).put("hasAudioRecording", true)
        val activity = start()
        tapDock(activity, "History"); openRecord(activity)
        val page = detail(activity)
        val clipboard = activity.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
        button(page, "Copy result").performClick()
        assertEquals(result, clipboard.primaryClip!!.getItemAt(0).text.toString())
        button(page, "Copy original").performClick()
        assertEquals(raw, clipboard.primaryClip!!.getItemAt(0).text.toString())
        button(page, "Share text").performClick()
        val chooser = shadowOf(activity).nextStartedActivity
        assertEquals(Intent.ACTION_CHOOSER, chooser.action)
        val share = chooser.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        assertEquals(Intent.ACTION_SEND, share.action)
        assertEquals("text/plain", share.type)
        assertEquals("Result\n$result\n\nOriginal\n$raw", share.getStringExtra(Intent.EXTRA_TEXT))
        assertEquals("OpenLess ${NativeHistoryFormatting().date("2026-11-28T00:00:00Z")}", share.getStringExtra(Intent.EXTRA_SUBJECT))
        assertSame(page, detail(activity))
        assertEquals(View.GONE, dock(activity).visibility)
        assertTrue(all(page).filterIsInstance<Button>().all { it.minimumHeight >= activity.dp(48) })
        controller!!.pause().stop().start().resume().visible(); settle()
        assertTrue(texts(detail(activity)).contains(raw))
        assertEquals(View.GONE, dock(activity).visibility)
    }
    @Test fun overviewEmptyDataShowsZeroButReadFailuresStayUnknownWithRetry() {
        host.emptyHistory = true
        val activity = start()
        var dashboard = all(root(activity)).filterIsInstance<NativeOverviewView>().single()
        assertEquals(2, texts(dashboard).count { it == "0" })
        assertTrue(texts(dashboard).contains("≈0"))
        host.failActivity = true
        host.failCount = true
        host.failNextHistory = true
        tapDock(activity, "History")
        host.failNextHistory = true
        tapDock(activity, "Home")
        dashboard = all(root(activity)).filterIsInstance<NativeOverviewView>().single()
        assertEquals(3, texts(dashboard).count { it == "—" })
        assertEquals(1, texts(dashboard).count { it == "Could not load. Please retry." })
        assertFalse(texts(dashboard).contains("No retained records"))
        host.failActivity = false
        host.failCount = false
        button(dashboard.activityStatus, "Retry").performClick(); settle()
        dashboard = all(root(activity)).filterIsInstance<NativeOverviewView>().single()
        assertTrue(texts(dashboard).contains("0"))
        assertTrue(texts(dashboard).contains("≈0"))
    }
    @Test fun settingsGroupsKeepDiagnosticsSeparateAndLoadingDoesNotAuthorizeOrMutate() {
        host.settingsSupported = true
        val activity = start("settings")
        val groups = all(root(activity)).filterIsInstance<MainSettingsGroup>()
        assertEquals(listOf("Account", "Input and speech", "General", "Help and about"),
            groups.map { (it.getChildAt(0) as TextView).text.toString() })
        assertFalse(texts(root(activity)).contains("fixture-provider"))
        assertFalse(host.commands.contains("get_credentials"))
        tapSettingsRow(activity, "Advanced settings")
        assertFalse(texts(root(activity)).contains("fixture-provider"))
        assertFalse(texts(root(activity)).any { it.contains("fixture-recorder") || it.contains("not-implemented") || it.contains("fixture.provider") })
        assertTrue(texts(root(activity)).contains("Data service"))
        assertTrue(texts(root(activity)).contains("Connected"))
        assertFalse(texts(root(activity)).contains("Speech configuration"))
        assertFalse(host.commands.contains("list_provider_descriptors")) // This fixture has no Omni descriptor capability.
        assertEquals(View.GONE, dock(activity).visibility)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.VISIBLE, dock(activity).visibility)
        tapSettingsRow(activity, "Keyboard and floating overlay")
        assertFalse(texts(root(activity)).contains("IME status"))
        assertTrue(texts(root(activity)).contains("System permissions and background"))
        assertFalse(texts(root(activity)).contains("Overlay runtime status"))
        assertTrue(host.mutationArguments.isEmpty())
        assertNull(shadowOf(activity).nextStartedActivity)
    }
    @Test fun settingsWithoutSaveCapabilityHaveNoPretendEditorsButKeepSystemActions() {
        host.settingsSupported = true; host.settingsWritable = false
        val activity = start("settings")
        fun assertReadOnly(title: String) {
            val row = all(root(activity)).filterIsInstance<MainSettingsRow>().single {
                it.contentDescription.toString().startsWith("$title,")
            }
            assertFalse(row.isClickable)
            assertTrue(row.contentDescription.toString().contains("Read-only in this version"))
            assertFalse(row.performClick())
        }
        tapSettingsRow(activity, "Appearance")
        val selector = all(root(activity)).filterIsInstance<NativeSegmentedControl>().first()
        assertTrue(all(selector).filterIsInstance<Button>().none { it.isEnabled })
        assertFalse(ShadowDialog.getLatestDialog()?.isShowing == true)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        tapSettingsRow(activity, "Privacy and data")
        assertTrue(texts(root(activity)).contains("Daily typing is not uploaded"))
        assertTrue(all(root(activity)).none { it is EditText })
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        tapSettingsRow(activity, "Keyboard and floating overlay")
        assertReadOnly("Display mode"); assertReadOnly("Recording gesture"); assertReadOnly("Overlay size")
        assertTrue(all(root(activity)).filterIsInstance<MainSettingsRow>().single {
            it.contentDescription.toString().startsWith("Microphone permission,")
        }.isClickable)
        assertTrue(host.mutationArguments.isEmpty())
        assertFalse(ShadowDialog.getLatestDialog()?.isShowing == true)
        assertNull(shadowOf(activity).nextStartedActivity)
    }

    @Test fun groupedAppearanceEditorStillSavesWithTheReadRevision() {
        host.settingsSupported = true
        val activity = start("settings")
        tapSettingsRow(activity, "Appearance")
        val appearance = all(root(activity)).filterIsInstance<NativeAppearanceSettingsView>().single()
        button(appearance, "Light").performClick(); settle()
        assertFalse(ShadowDialog.getLatestDialog()?.isShowing == true)
        assertEquals(1, host.mutationArguments.size)
        assertEquals(7L, host.mutationArguments.single().getLong("expectedRevision"))
        assertEquals("light", host.mutationArguments.single().getJSONObject("edits").getString("/themeMode"))
    }
    @Test fun settingsChannelEditorReadsOnlyPublicValuesTestsSavedChannelAndPersistsExplicitEdits() {
        host.settingsSupported = true; host.batchAPorts = true
        val activity = start("settings")
        tapSettingsRow(activity, "Speech settings")
        tapSettingsRow(activity, "Added channel")
        val sheet = latestDialog()
        assertEquals(NativeSheetDialog.Presentation.SETTINGS_FORM, sheet.presentation)
        val form = all(sheet.window!!.decorView).filterIsInstance<NativeChannelEditorView>().single()
        val editors = all(form).filterIsInstance<EditText>()
        fun field(label: String) = editors.single { it.contentDescription == label }
        assertEquals("https://fixture.example/v1", field("Base URL").text.toString())
        assertEquals("fixture-model", field("Model name").text.toString())
        assertTrue(field("API Key").text.isEmpty())
        assertFalse(field("API Key").isSaveEnabled)
        assertTrue(all(form).filterIsInstance<Button>().none { it.text == "Test saved configuration" || it.text == "Save configuration" })
        field("Model name").setText("custom-model")
        sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertFalse(sheet.isShowing)
        assertTrue(host.requests.none { it.first == "validate_native_channel" || it.first == "rename_channel" })
        assertTrue(host.mutationArguments.any { it.optString("value") == "custom-model" && it.optString("provider") == "channel1" })
        assertFalse(host.mutationArguments.any { it.optString("account").endsWith("api_key") })
        assertTrue(all(root(activity)).none { it is NativeChannelEditorView })
        assertEquals(View.GONE, dock(activity).visibility)
    }
    @Test fun vocabularyEditorRejectsCaseInsensitiveDuplicatesAndCountsUnicodeCharacters() {
        val activity = start("vocabulary")
        all(root(activity)).single { it.contentDescription == "Add phrase" }.performClick(); settle()
        val editor = latestDialog()
        val phrase = all(editor.window!!.decorView).filterIsInstance<EditText>().first()
        val submit = editor.getButton(DialogInterface.BUTTON_POSITIVE)
        assertFalse(submit.isEnabled)
        phrase.setText(" EXISTING PHRASE ")
        assertFalse(submit.isEnabled)
        assertNotNull(phrase.error)
        phrase.setText("😀".repeat(20))
        assertTrue(submit.isEnabled)
        phrase.setText("😀".repeat(21))
        assertFalse(submit.isEnabled)
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun providerRejectsEmptyModelAndInvalidEndpointWithoutSendingAnyWrites() {
        host.settingsSupported = true; host.batchAPorts = true
        val activity = start("settings")
        tapSettingsRow(activity, "Speech settings")
        tapSettingsRow(activity, "Added channel")
        val sheet = latestDialog()
        val form = all(sheet.window!!.decorView).filterIsInstance<NativeChannelEditorView>().single()
        val fields = all(form).filterIsInstance<EditText>()
        val model = fields.single { it.contentDescription == "Model name" }
        val endpoint = fields.single { it.contentDescription == "Base URL" }
        model.setText("")
        assertFalse(sheet.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled)
        form.save(); settle()
        assertTrue(host.mutationArguments.isEmpty())
        model.setText("valid-model"); endpoint.setText("invalid")
        assertFalse(sheet.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled)
        form.save(); settle()
        assertTrue(host.mutationArguments.isEmpty())
        val key = fields.single { it.contentDescription == "API Key" }
        key.setText("test-key")
        button(form, "Show").performClick()
        assertNull(key.transformationMethod)
        button(form, "Hide").performClick()
        assertNotNull(key.transformationMethod)
        assertFalse(key.isSaveEnabled)
    }
    @Test fun inputDiagnosticsRetainsOverlayAndPermissionsWithoutDuplicateKeyboardSettings() {
        val activity = start("settings")
        tapSettingsRow(activity, "Keyboard and floating overlay")
        val labels = texts(root(activity))
        listOf("Keyboard and typing", "Keyboard layout and feedback", "IME status", "Switch to OpenLess keyboard").forEach {
            assertFalse(labels.contains(it))
        }
        assertTrue(labels.contains("Floating overlay"))
        tapSettingsRow(activity, "Microphone permission")
        assertEquals(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, shadowOf(activity).nextStartedActivity.action)
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun activityResumeAndColdStartRestorePendingLoginWithoutAnAccountScreen() {
        for (cold in listOf(false, true)) {
            host.batchAPorts = true; host.loginRecovery = true
            host.pendingLogin = JSONObject().put("authorizationSessionId","durable-session").put("userCode","ABCD-EFGH")
                .put("verificationUri","https://github.com/login/device").put("intervalSeconds",1)
                .put("expiresAtEpochMillis",System.currentTimeMillis()+900_000)
            start("settings")
            controller!!.pause().stop()
            val before=host.commands.count { it=="cloud_sync_e2ee_poll_sign_in" }
            mainLooper().idleFor(java.time.Duration.ofSeconds(2)); settle()
            assertEquals(before,host.commands.count { it=="cloud_sync_e2ee_poll_sign_in" })
            if (cold) { controller!!.destroy(); controller=null; start("settings") }
            else { controller!!.start().resume(); settle() }
            mainLooper().idleFor(java.time.Duration.ofMillis(1100)); settle()
            assertNull(host.pendingLogin)
            assertEquals(before+1,host.commands.count { it=="cloud_sync_e2ee_poll_sign_in" })
            assertTrue(texts(root(controller!!.get())).any { it.contains("fixture-user") })
            controller!!.pause().stop().destroy(); controller=null
        }
    }
    @Test fun overlayModeIsRevisionBoundAndAccountReadsRealStatusWithoutMutating() {
        host.settingsSupported = true; host.batchAPorts = true
        val activity = start("settings")
        tapSettingsRow(activity, "Keyboard and floating overlay")
        tapSettingsRow(activity, "Display mode")
        val dialog = latestDialog()
        dialog.listView.performItemClick(dialog.listView.getChildAt(2), 2, 2)
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        val patch = host.mutationArguments.single()
        assertEquals(7L, patch.getLong("expectedRevision"))
        assertEquals("never", patch.getJSONObject("edits").getString("/androidOverlayTrigger"))
        assertNull(shadowOf(activity).nextStartedActivity)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        val statusReads = host.commands.count { it == "cloud_sync_e2ee_status" }
        tapSettingsRow(activity, "Account and cloud sync")
        assertTrue(texts(root(activity)).contains("fixture-user"))
        assertTrue(texts(root(activity)).contains("Locked (password required)"))
        // L1 card and the attached L2 view both read status; lifecycle polling is read-only too.
        assertTrue(host.commands.count { it == "cloud_sync_e2ee_status" } > statusReads)
        assertTrue(all(root(activity)).any { it.contentDescription == "Refresh account status" })
        assertEquals(1, host.mutationArguments.size)
    }
    @Test fun marketLoadsIndependentDetailAndUpdatesInstalledThenActivatedIdentity() {
        host.batchAPorts = true
        val activity = start()
        tapDock(activity, "Style"); tapDock(activity, "Market")
        val search = all(root(activity)).filterIsInstance<EditText>().single()
        search.setText("audio")
        mainLooper().idleFor(java.time.Duration.ofMillis(300)); settle()
        val card = all(root(activity)).filterIsInstance<TextView>().single { it.text.toString() == "Actual market pack" }.parent.parent as View
        assertTrue(card.performClick()); settle()
        val page = all(root(activity)).filterIsInstance<NativeStyleDetailView>().single()
        assertTrue(texts(page).contains("Actual prompt"))
        assertFalse(host.commands.contains("install_native_marketplace_pack"))
        assertEquals(View.GONE, dock(activity).visibility)
        button(page, "Download and install").performClick(); settle()
        assertEquals("fixture-market", host.requests.single { it.first == "install_native_marketplace_pack" }.second.getString("id"))
        button(page, "Use this style").performClick(); settle()
        assertEquals("installed-fixture", host.requests.single { it.first == "activate_native_style" }.second.getString("id"))
        assertFalse(button(page, "Current style").isEnabled)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals("audio", all(root(activity)).filterIsInstance<EditText>().single().text.toString())
        assertTrue(texts(root(activity)).contains("Current"))
        assertSame(search, all(root(activity)).filterIsInstance<EditText>().single())
        assertSame(card, all(root(activity)).filterIsInstance<TextView>().single { it.text.toString() == "Actual market pack" }.parent.parent)
        assertEquals(2, host.commands.count { it == "list_native_marketplace" })
        tapDock(activity, "Words"); tapDock(activity, "Style"); tapDock(activity, "Market")
        assertEquals("audio", all(root(activity)).filterIsInstance<EditText>().single().text.toString())
        assertEquals(2, host.commands.count { it == "list_native_marketplace" })
    }
    @Test fun deletingHistoryRequiresCustomConfirmationThenRefreshesSourceAndClosesDetail() {
        host.batchAPorts = true
        val activity = start("history")
        openRecord(activity)
        button(detail(activity), "Delete history entry").performClick(); settle()
        val confirm = latestDialog()
        assertFalse(host.commands.contains("delete_native_history_entry"))
        confirm.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); settle()
        assertTrue(all(root(activity)).any { it is NativeHistoryDetailView })
        button(detail(activity), "Delete history entry").performClick(); settle()
        latestDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertEquals("h0", host.requests.single { it.first == "delete_native_history_entry" }.second.getString("id"))
        assertFalse(all(root(activity)).any { it is NativeHistoryDetailView })
        assertFalse(texts(root(activity)).contains("Record 0"))
        assertEquals(View.GONE, dock(activity).visibility)
    }
    @Test fun existingVocabularyHasOnlyPhraseEditorAndPreservesLegacyMetadataOnRename() {
        host.batchAPorts = true
        val activity = start("vocabulary")
        all(root(activity)).filterIsInstance<NativeVocabularyRow>().single().performClick(); settle()
        val editor = latestDialog()
        val inputs = all(editor.window!!.decorView).filterIsInstance<EditText>()
        assertEquals(1, inputs.size)
        inputs[0].setText("Changed phrase")
        editor.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        val edit = host.requests.single { it.first == "update_vocab" }.second
        assertEquals("v1", edit.getString("id"))
        assertEquals("Changed phrase", edit.getString("phrase"))
        assertFalse(edit.has("note"))
        assertTrue(host.requests.none { it.first == "update_native_vocabulary_entry" })
        val search = all(root(activity)).filterIsInstance<EditText>().single()
        search.setText("missing"); mainLooper().idleFor(java.time.Duration.ofMillis(250)); settle()
        assertTrue(all(root(activity)).none { it is NativeVocabularyRow })
        search.setText("actual note"); mainLooper().idleFor(java.time.Duration.ofMillis(250)); settle()
        assertEquals(1, all(root(activity)).filterIsInstance<NativeVocabularyRow>().size)
    }
    @Test fun shizukuRecoveryHasExplicitConfirmationAndCancelDoesNotLaunchOrWrite() {
        host.settingsSupported = true
        val activity = start("settings")
        tapSettingsRow(activity, "Keyboard and floating overlay")
        tapSettingsRow(activity, "Shizuku status and recovery")
        assertTrue(all(root(activity)).any { it is NativeShizukuSettingsView })
        assertTrue(texts(root(activity)).contains("Check status"))
        assertTrue(texts(root(activity)).contains("Recover accessibility service"))
        tapSettingsRow(activity, "Recover accessibility service")
        val confirm = latestDialog()
        assertTrue(texts(confirm.window!!.decorView).contains("Recover accessibility service?"))
        confirm.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); settle()
        assertTrue(host.mutationArguments.isEmpty())
        assertNull(shadowOf(activity).nextStartedActivity)
    }
    @Test fun rootScrimTracksDockAndNeverOwnsTouchOrAccessibility() {
        val activity = start()
        val scrim = all(root(activity)).filterIsInstance<com.openless.app.mainui.components.NativeBottomChrome>().single()
        assertEquals(activity.dp(108), scrim.height)
        assertFalse(scrim.isClickable)
        assertFalse(scrim.isFocusable)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, scrim.importantForAccessibility)
        tapDock(activity, "History"); openRecord(activity)
        assertEquals(View.GONE, scrim.visibility)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.GONE, scrim.visibility)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.VISIBLE, scrim.visibility)
    }
    @Test fun liveTranslationReadsSavedTargetAndChangesThroughRevisionBoundWrite() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start()
        tapDock(activity, "Style"); tapDock(activity, "Translate")
        assertTrue(texts(root(activity)).contains("English"))
        assertTrue(texts(root(activity)).contains("Translation model"))
        assertTrue(texts(root(activity)).contains("Added channel"))
        assertTrue(host.mutationArguments.isEmpty())
        tapSettingsRow(activity, "Default output language")
        val view = all(root(activity)).filterIsInstance<NativeTranslationView>().single()
        val picker = ReflectionHelpers.getField<android.widget.PopupWindow>(view, "popup")
        all(picker.contentView).single { it.contentDescription == "Choose 日本語" }.performClick(); settle()
        val args = host.mutationArguments.single()
        assertEquals(7L, args.getLong("expectedRevision"))
        assertEquals("日本語", args.getJSONObject("edits").getString("/translationTargetLanguage"))
        assertTrue(texts(root(activity)).contains("日本語"))
    }
    @Test fun translationPencilEntersEditDirectlyAndShortlistOrderAndDefaultSurviveRecreation() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start()
        tapDock(activity, "Translate")
        fun view() = all(root(controller!!.get())).filterIsInstance<NativeTranslationView>().single()
        val page = view()
        assertTrue(texts(page).containsAll(listOf("Output language", "Default output language", "Target languages", "Model", "+ Add language")))
        assertFalse(texts(page).any { it.contains("Enable translation") || it.contains("Current translation") })
        val edit = all(root(activity)).single { it.contentDescription == "Edit target languages" }
        assertTrue(edit is android.widget.ImageButton)
        edit.performClick(); settle()
        assertTrue(view().editing)
        assertFalse(view().hasModal)
        assertTrue(all(view()).any { it.contentDescription == "Remove English" })
        view().move("Français", "English"); settle()
        val before = all(view()).filterIsInstance<android.widget.LinearLayout>().mapNotNull { it.tag as? String }
        assertTrue(before.indexOf("Français") < before.indexOf("English"))
        all(view()).single { it.contentDescription == "Remove English" }.performClick(); settle()
        assertEquals("Français", host.preferences.getString("translationTargetLanguage"))
        assertEquals(7L, host.mutationArguments.single().getLong("expectedRevision"))
        controller!!.recreate(); settle()
        assertTrue(texts(view()).contains("Français"))
        assertFalse(all(view()).any { it.tag == "English" })
        tapSettingsRow(controller!!.get(), "Default output language")
        val menu = ReflectionHelpers.getField<android.widget.PopupWindow>(view(), "popup")
        all(menu.contentView).single { it.contentDescription == "Choose 日本語" }.performClick(); settle()
        assertEquals("日本語", host.preferences.getString("translationTargetLanguage"))
        assertEquals(8L, host.mutationArguments.last().getLong("expectedRevision"))
    }
    @Test fun translationAddSheetKeepsPageMountedPersistsChecksAndSearchAndEmptyStateWork() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start()
        tapDock(activity, "Translate")
        tapSettingsRow(activity, "+ Add language")
        var page = all(root(activity)).filterIsInstance<NativeTranslationView>().single()
        assertTrue(page.adding)
        assertTrue(page.hasModal)
        val sheet = ShadowDialog.getLatestDialog() as NativeTranslationLanguageSheet
        assertTrue(sheet.isShowing)
        val tile = all(sheet.window!!.decorView).single { it.contentDescription == "Español" }
        assertFalse(tile.isSelected)
        tile.performClick(); settle()
        assertTrue(page.adding) // Multi-select sheet stays open and updates in place.
        assertTrue(tile.isSelected)
        assertTrue(texts(page).contains("Español"))
        assertTrue(texts(page).contains("English")) // No page replacement/title jump.
        assertTrue(all(sheet.window!!.decorView).single { it.contentDescription == "English" }.isSelected)
        sheet.dismiss(); mainLooper().idleFor(java.time.Duration.ofMillis(220)); settle()
        assertFalse(page.adding)
        assertTrue(host.mutationArguments.isEmpty())
        val input = all(root(activity)).filterIsInstance<EditText>().single()
        input.setText("ja"); settle()
        assertTrue(texts(page).contains("日本語")); assertFalse(texts(page).contains("Español"))
        input.setText(""); settle()
        all(root(activity)).single { it.contentDescription == "Edit target languages" }.performClick(); settle()
        listOf("Español", "Français", "한국어", "日本語", "English").forEach { name ->
            all(page).single { it.contentDescription == "Remove $name" }.performClick(); settle()
        }
        assertEquals("", host.preferences.getString("translationTargetLanguage"))
        assertTrue(texts(page).contains("No target languages yet"))
        assertTrue(texts(page).contains("+ Add language"))
        controller!!.recreate(); settle()
        page = all(root(controller!!.get())).filterIsInstance<NativeTranslationView>().single()
        assertTrue(texts(page).contains("No target languages yet"))
    }
    @Test fun translationAddRowAndSheetTilesHaveMatchingRoundedMasksAndNoRaisedPressShadow() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start()
        tapDock(activity, "Translate")
        val page = all(root(activity)).filterIsInstance<NativeTranslationView>().single()
        val add = all(page).single { it.tag == "+ Add language" }
        assertTrue(add.clipToOutline); assertNull(add.stateListAnimator)
        assertEquals(0f, add.elevation); assertEquals(0f, add.translationZ)
        val ripple = add.background as android.graphics.drawable.RippleDrawable
        val mask = ripple.findDrawableByLayerId(android.R.id.mask) as android.graphics.drawable.GradientDrawable
        assertArrayEquals(floatArrayOf(0f, 0f, 0f, 0f, 24f, 24f, 24f, 24f), mask.cornerRadii, 0.01f)
        add.isPressed = true; add.isPressed = false
        add.performClick(); add.performClick(); settle()
        val sheet = ShadowDialog.getLatestDialog() as NativeTranslationLanguageSheet
        val panel = sheet.window!!.decorView.findViewWithTag<View>("translation-language-sheet")
        assertTrue(panel.clipToOutline)
        assertEquals(0f, panel.elevation)
        val tile = all(panel).single { it.contentDescription == "Español" }
        assertTrue(tile.clipToOutline); assertNull(tile.stateListAnimator)
        assertEquals(0f, tile.elevation); assertEquals(0f, tile.translationZ)
        val tileMask = (tile.background as android.graphics.drawable.RippleDrawable).findDrawableByLayerId(android.R.id.mask) as android.graphics.drawable.GradientDrawable
        assertEquals(activity.dp(16f), tileMask.cornerRadius, 0.01f)
        assertEquals(activity.dp(54), tile.minimumHeight)
        val line = tile.parent as android.widget.LinearLayout
        assertEquals(2, line.childCount)
        assertEquals(activity.dp(10), (line.getChildAt(1).layoutParams as android.widget.LinearLayout.LayoutParams).marginStart)
        assertTrue(host.mutationArguments.isEmpty())
        sheet.cancel(); mainLooper().idleFor(java.time.Duration.ofMillis(220)); settle()
        assertFalse(page.adding); assertFalse(page.hasModal)
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun translationSheetToggleDefaultUsesCasAndBackOutsideAndRecreationDoNotLeakTheSheet() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start()
        tapDock(activity, "Translate")
        val page = all(root(activity)).filterIsInstance<NativeTranslationView>().single()
        val search = all(root(activity)).filterIsInstance<com.openless.app.mainui.components.NativeMarketSearchBar>().single()
        search.field.requestFocus()
        tapSettingsRow(activity, "+ Add language")
        assertFalse(search.field.hasFocus())
        val sheet = ShadowDialog.getLatestDialog() as NativeTranslationLanguageSheet
        val english = all(sheet.window!!.decorView).single { it.contentDescription == "English" }
        english.performClick(); settle()
        assertEquals("日本語", host.preferences.getString("translationTargetLanguage"))
        assertFalse(english.isSelected)
        assertEquals(7L, host.mutationArguments.single().getLong("expectedRevision"))
        sheet.cancel(); mainLooper().idleFor(java.time.Duration.ofMillis(220)); settle()
        assertFalse(page.hasModal)
        assertFalse(page.adding)
        tapSettingsRow(activity, "+ Add language")
        val second = ShadowDialog.getLatestDialog() as NativeTranslationLanguageSheet
        assertFalse(all(second.window!!.decorView).single { it.contentDescription == "English" }.isSelected)
        controller!!.recreate(); settle()
        assertFalse(second.isShowing)
        assertFalse(all(root(controller!!.get())).filterIsInstance<NativeTranslationView>().single().hasModal)
        assertEquals(1, host.mutationArguments.size)
    }
    @Test fun translationSearchUsesTheMarketPillAndTracksTheSameImeAndSystemInsets() {
        host.batchAPorts = true; host.settingsSupported = true; host.batchBPorts = true
        val activity = start()
        tapDock(activity, "Market")
        val market = all(root(activity)).filterIsInstance<com.openless.app.mainui.components.NativeMarketSearchBar>().single()
        val material = (market.getChildAt(0) as View).background.javaClass
        val marketHeight = market.height
        val marketPadding = listOf(market.field.paddingLeft, market.field.paddingTop, market.field.paddingRight, market.field.paddingBottom)
        tapDock(activity, "Translate")
        val bar = all(root(activity)).filterIsInstance<com.openless.app.mainui.components.NativeMarketSearchBar>().single()
        val screen = ReflectionHelpers.getField<NativeMainScreen>(activity, "screen")
        assertEquals(marketHeight, bar.height)
        assertEquals("bar=${bar.height} pad=${bar.paddingTop}/${bar.paddingBottom} field=${bar.field.height} lp=${bar.field.layoutParams.height} metrics=${bar.field.paint.fontMetricsInt} pill=${bar.getChildAt(0).height} close=${bar.getChildAt(1).height}", activity.dp(48), bar.height)
        assertEquals(material, bar.getChildAt(0).background.javaClass)
        assertEquals(marketPadding, listOf(bar.field.paddingLeft, bar.field.paddingTop, bar.field.paddingRight, bar.field.paddingBottom))
        assertEquals("Search target languages…", bar.field.hint.toString())
        assertNull(bar.field.background)
        assertTrue(bar.getChildAt(0).clipToOutline)
        assertTrue(all(screen.bottomBar).contains(bar))
        assertFalse(all(screen.scroll).any { it is EditText })
        val close = all(bar).single { it.contentDescription == "Close search" }
        val clear = all(bar).single { it.contentDescription == "Clear search" }
        assertEquals(activity.dp(10), (close.layoutParams as android.widget.LinearLayout.LayoutParams).marginStart)
        assertEquals(activity.dp(48), close.width)
        assertEquals(View.GONE, clear.visibility)
        bar.field.setText("ja"); settle()
        assertEquals(View.VISIBLE, clear.visibility)
        assertTrue(texts(screen.scroll).contains("日本語")); assertFalse(texts(screen.scroll).contains("Français"))
        clear.performClick(); settle()
        assertEquals("", bar.field.text.toString())
        bar.field.requestFocus(); bar.field.setText("fr"); settle()
        close.performClick(); settle()
        assertEquals("", bar.field.text.toString()); assertFalse(bar.field.hasFocus())
        val viewRoot = ReflectionHelpers.callInstanceMethod<Any>(root(activity), "getViewRootImpl")
        fun insets(ime: Boolean) {
            val frame = android.view.WindowInsets.Builder()
                .setSystemWindowInsets(android.graphics.Insets.of(0, 24, 0, if (ime) 300 else 24))
                .setStableInsets(android.graphics.Insets.of(0, 24, 0, 24)).build()
            ReflectionHelpers.setField(viewRoot, "mLastWindowInsets", frame)
            ViewCompat.dispatchApplyWindowInsets(root(activity), WindowInsetsCompat.toWindowInsetsCompat(frame, root(activity)))
            layout(activity)
        }
        insets(false)
        assertEquals(34, (screen.bottomBar.layoutParams as android.widget.FrameLayout.LayoutParams).bottomMargin)
        assertEquals(24 + 10 + maxOf(screen.bottomBar.height, 48) + 16, screen.scroll.paddingBottom)
        insets(true)
        assertEquals(0, (screen.bottomBar.layoutParams as android.widget.FrameLayout.LayoutParams).bottomMargin)
        assertEquals(300, ReflectionHelpers.getField<View>(activity, "body").paddingBottom)
        assertEquals(maxOf(screen.bottomBar.height, 48) + 16, screen.scroll.paddingBottom)
        insets(false)
        assertEquals(34, (screen.bottomBar.layoutParams as android.widget.FrameLayout.LayoutParams).bottomMargin)
        assertSame(bar.field, all(screen.bottomBar).filterIsInstance<EditText>().single())
    }
    @Test fun translationLostSaveAcknowledgementReconcilesWithoutReplayingAndUsesFreshRevision() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start()
        tapDock(activity, "Translate")
        fun choose(name: String) {
            tapSettingsRow(activity, "Default output language")
            val page = all(root(activity)).filterIsInstance<NativeTranslationView>().single()
            val popup = ReflectionHelpers.getField<android.widget.PopupWindow>(page, "popup")
            all(popup.contentView).single { it.contentDescription == "Choose $name" }.performClick(); settle()
        }
        host.failSettingMutation = true
        choose("日本語")
        assertEquals(1, host.mutationArguments.size)
        assertEquals("日本語", host.preferences.getString("translationTargetLanguage"))
        assertTrue(texts(root(activity)).any { it.contains("Save not confirmed") })
        host.failSettingMutation = false
        choose("English")
        assertEquals(2, host.mutationArguments.size)
        assertEquals(8L, host.mutationArguments.last().getLong("expectedRevision"))
        assertEquals("English", host.preferences.getString("translationTargetLanguage"))
    }
    @Test fun translationSwipeCancelAndLongPressNeverDeleteUntilTheTrashIconIsTapped() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start()
        tapDock(activity, "Translate")
        val page = all(root(activity)).filterIsInstance<NativeTranslationView>().single()
        val row = all(page).single { it is android.widget.LinearLayout && it.tag == "日本語" }
        val delete = all(page).single { it.contentDescription == "Delete 日本語" }
        fun event(action: Int, x: Float) { row.dispatchTouchEvent(android.view.MotionEvent.obtain(0, 0, action, x, 20f, 0)) }
        event(android.view.MotionEvent.ACTION_DOWN, 160f)
        event(android.view.MotionEvent.ACTION_MOVE, 80f)
        event(android.view.MotionEvent.ACTION_CANCEL, 80f)
        assertEquals(View.VISIBLE, delete.visibility) // Retained until the foreground has covered it.
        shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(320))
        assertEquals(View.INVISIBLE, delete.visibility)
        assertTrue(host.mutationArguments.isEmpty())
        row.performLongClick()
        assertEquals(View.VISIBLE, delete.visibility)
        assertFalse(page.hasModal)
        assertTrue(all(page).any { it.tag == "日本語" })
        delete.performClick(); settle()
        assertFalse(all(page).any { it.tag == "日本語" })
        assertTrue(host.mutationArguments.isEmpty()) // Removing a non-default is shortlist-only.
    }
    @Test fun translationSwipeInterruptsClosingAnimationFromCurrentOffset() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start(); tapDock(activity, "Translate")
        val page = all(root(activity)).filterIsInstance<NativeTranslationView>().single()
        val row = all(page).single { it is android.widget.LinearLayout && it.tag == "日本語" }
        val delete = all(page).single { it.contentDescription == "Delete 日本語" }
        fun event(action: Int, x: Float) {
            android.view.MotionEvent.obtain(0, 100, action, x, 20f, 0).let { row.dispatchTouchEvent(it); it.recycle() }
        }
        event(android.view.MotionEvent.ACTION_DOWN, 160f); event(android.view.MotionEvent.ACTION_MOVE, 80f)
        event(android.view.MotionEvent.ACTION_UP, 80f)
        shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(320))
        row.performClick() // Start closing, then take over halfway through.
        shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(100))
        val current = row.translationX
        event(android.view.MotionEvent.ACTION_DOWN, 160f)
        shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(100))
        assertEquals(current, row.translationX, .1f)
        event(android.view.MotionEvent.ACTION_MOVE, 140f)
        assertEquals((current - 20f).coerceAtLeast(-activity.dp(64f)), row.translationX, .1f)
        event(android.view.MotionEvent.ACTION_UP, 140f)
        shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(320))
        assertTrue(host.mutationArguments.isEmpty())
        assertEquals(if (row.translationX < 0f) View.VISIBLE else View.INVISIBLE, delete.visibility)
    }
    @Test fun readOnlyTranslationTargetHasNoWriteAction() {
        host.settingsSupported = true; host.batchBPorts = true; host.translationWritable = false
        val activity = start()
        tapDock(activity, "Style"); tapDock(activity, "Translate")
        val row = all(root(activity)).single { it is android.widget.LinearLayout && it.tag == "Default output language" }
        assertFalse(row.isClickable)
        assertTrue(texts(root(activity)).any { it.contains("read-only target") })
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun vocabularyDebouncesInputCancelsObsoleteQueuedQueriesAndCancelsOnNavigation() {
        host.batchBPorts=true
        val activity=start("vocabulary")
        val field=all(root(activity)).filterIsInstance<EditText>().single()
        val initial=host.requests.count{it.first=="get_native_vocabulary_page"}
        field.setText("P");mainLooper().idleFor(java.time.Duration.ofMillis(100))
        field.setText("Ph");mainLooper().idleFor(java.time.Duration.ofMillis(100))
        field.setText("Phrase 1");mainLooper().idleFor(java.time.Duration.ofMillis(249))
        assertEquals(initial,host.requests.count{it.first=="get_native_vocabulary_page"})
        mainLooper().idleFor(java.time.Duration.ofMillis(1)) // First query is queued, not dispatched.
        field.setText("Phrase 2")
        mainLooper().idleFor(java.time.Duration.ofMillis(250));settle()
        assertEquals(initial+1,host.requests.count{it.first=="get_native_vocabulary_page"})
        assertEquals("Phrase 2",host.requests.last{it.first=="get_native_vocabulary_page"}.second.getString("query"))
        assertTrue(host.requests.none{it.first=="get_native_vocabulary_page"&&it.second.getString("query")=="Phrase 1"})
        assertTrue(all(root(activity)).filterIsInstance<NativeVocabularyRow>().all{it.contentDescription.toString().startsWith("Phrase 2")})
        field.setText("never dispatched");tapDock(activity,"Settings")
        field.setText("late detached input")
        mainLooper().idleFor(java.time.Duration.ofMillis(300));settle()
        assertTrue(host.requests.none{it.first=="get_native_vocabulary_page"&&it.second.getString("query") in listOf("never dispatched","late detached input")})
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun detachedSearchCallbacksCannotCancelTheQueryOwnedByANewRenderOfTheSameScreen() {
        host.batchBPorts=true
        val activity=start("vocabulary")
        val previous=all(root(activity)).filterIsInstance<EditText>().single()
        val screen=ReflectionHelpers.getField<NativeMainScreen>(activity,"screen")
        ReflectionHelpers.callInstanceMethod<Unit>(screen,"render");settle()
        val current=all(root(activity)).filterIsInstance<EditText>().single()
        assertNotSame(previous,current)
        current.setText("Phrase 58")
        previous.setText("stale composing text")
        mainLooper().idleFor(java.time.Duration.ofMillis(250));settle()
        assertEquals("Phrase 58",host.requests.last{it.first=="get_native_vocabulary_page"}.second.getString("query"))
        assertTrue(host.requests.none{it.first=="get_native_vocabulary_page"&&it.second.getString("query")=="stale composing text"})
        assertEquals(1,all(root(activity)).filterIsInstance<NativeVocabularyRow>().size)
    }
    @Test fun dispatchedVocabularyResultIsSuppressedWhenTypingReplacesItsScope() {
        host.batchBPorts=true
        val activity=start("vocabulary")
        val field=all(root(activity)).filterIsInstance<EditText>().single()
        field.setText("Phrase 1");mainLooper().idleFor(java.time.Duration.ofMillis(250))
        host.duringVocabularyRead={host.duringVocabularyRead=null;field.setText("Phrase 58")}
        settle()
        val retained = all(root(activity)).filterIsInstance<NativeVocabularyRow>()
        assertTrue(retained.isNotEmpty())
        assertTrue(retained.none { it.isEnabled })
        mainLooper().idleFor(java.time.Duration.ofMillis(250));settle()
        assertEquals(listOf("Phrase 58, Manual, Disabled"),all(root(activity)).filterIsInstance<NativeVocabularyRow>().map{it.contentDescription.toString()})
    }
    @Test fun overlayStateEventRefreshesTheLivePageButNeverTheDisposedPage() {
        host.settingsSupported=true
        val activity=start("settings");tapSettingsRow(activity,"Keyboard and floating overlay")
        val screen=ReflectionHelpers.getField<NativeMainScreen>(activity,"screen")
        val status=ReflectionHelpers.getField<MainSettingsRow>(screen,"overlayStatus")
        status.bindValue("stale overlay sentinel")
        val requests=host.requests.size
        NativeCoreEvents.onCoreEvent("android:overlay-state","{}");mainLooper().idle()
        assertFalse(status.contentDescription.toString().contains("stale overlay sentinel"))
        assertEquals(requests,host.requests.size)
        controller!!.pause().stop();status.bindValue("disposed overlay sentinel")
        NativeCoreEvents.onCoreEvent("android:overlay-state","{}");mainLooper().idle()
        assertTrue(status.contentDescription.toString().contains("disposed overlay sentinel"))
    }
    @Test fun legacyModelCatalogIsReachableFromAdvancedAndUsesTheSameCorrectSizesAsChannels() {
        host.settingsSupported=true
        fun model(id:String,size:Long)=JSONObject().put("target",JSONObject().put("runtime","sherpa_onnx").put("modelId",id))
            .put("displayName",id).put("family","sense_voice").put("installed",false).put("downloadedBytes",0).put("sizeBytes",size)
        host.legacyModels=JSONArray().put(model("Small legacy",1024)).put(model("Large legacy",1048576))
        val activity=start("settings");tapSettingsRow(activity,"Speech settings")
        tapSettingsRow(activity,"Manage Sherpa models")
        assertTrue(all(root(activity)).any{it is NativeLocalModelsView})
        assertTrue(texts(root(activity)).contains("Small legacy"))
        assertTrue(texts(root(activity)).any{it.contains("1.0 KiB")})
        assertTrue(texts(root(activity)).any{it.contains("1.0 MiB")})
        assertTrue(texts(root(activity)).any{it.contains("read-only catalog")})
        assertFalse(host.commands.contains("get_native_local_models"))
        activity.onBackPressedDispatcher.onBackPressed();settle()
        assertTrue(texts(root(activity)).contains("Manage Sherpa models"))
        assertEquals(View.GONE, dock(activity).visibility)
        tapSettingsRow(activity,"Manage Sherpa models")
        assertTrue(texts(root(activity)).any{it.contains("1.0 KiB")})
        assertTrue(texts(root(activity)).any{it.contains("1.0 MiB")})
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun installationStatusRetryAndMutationReconciliationClearOnlyObsoleteStatusNotices() {
        host.batchAPorts=true;host.marketInstalled=true
        val activity=start()
        host.failStyleList=true
        val view=NativeStyleDetailView(activity,host,NativeMarketState(),"fixture-market",null,
            setOf("get_native_marketplace_detail","list_style_packs","activate_native_style"),MainUiTheme.light(),{})
        settle()
        assertTrue(texts(view).contains("Could not confirm installation status. Reload to check."))
        host.failStyleList=false
        button(view,"Reload installation status").performClick();settle()
        assertFalse(texts(view).any{it.contains("Could not confirm installation")})
        assertTrue(button(view,"Use this style").isEnabled)
        host.failActivationAck=true
        button(view,"Use this style").performClick();settle()
        assertTrue(host.marketActive)
        assertFalse(button(view,"Current style").isEnabled)
        assertFalse(texts(view).any{it.contains("Checking installation status")||it.contains("Could not confirm installation")})
        assertTrue(texts(view).contains("Actual prompt"))
        view.dispose()
    }

    @Test fun vocabularyFiltersQueryNativeSourceAcrossPagesWithoutWriting() {
        host.batchBPorts = true
        val activity = start("vocabulary")
        assertEquals(50, all(root(activity)).filterIsInstance<NativeVocabularyRow>().size)
        button(root(activity), "Load more phrases").performClick(); settle()
        assertEquals(59, all(root(activity)).filterIsInstance<NativeVocabularyRow>().size)
        val filter = all(root(activity)).filterIsInstance<com.openless.app.mainui.components.NativeSegmentedControl>().single()
        button(filter, "Manual").performClick(); settle()
        assertTrue(button(filter, "Manual").isSelected)
        assertEquals("manual", host.requests.last { it.first == "get_native_vocabulary_page" }.second.getString("source"))
        assertEquals(listOf("Phrase 57, Manual", "Phrase 58, Manual, Disabled"),
            all(root(activity)).filterIsInstance<NativeVocabularyRow>().map { it.contentDescription.toString() })
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun historySearchScansLaterPagesAndKeepsFiltersAcrossDetailAndRecreation() {
        host.pagedHistorySupported = true
        host.historyOverrides[105] = JSONObject().put("id", "h105").put("createdAt", "2026-11-28T00:00:00Z")
            .put("rawTranscript", "Original 105").put("asrTranscript", "Unique needle").put("finalText", "Record 105")
            .put("hasAudioRecording", true)
        val activity = start("history")
        all(root(activity)).filterIsInstance<android.widget.EditText>().single().setText("unique needle"); settle()
        assertEquals(listOf("h105"), all(root(activity)).filterIsInstance<NativeHistoryCard>().map { it.recordId })
        assertEquals(listOf(0, 50, 100), host.requests.filter { it.first == "get_history_page" }.map { it.second.getInt("offset") })
        openRecord(activity, 105)
        detail(activity).closeButton.performClick(); settle()
        assertEquals("unique needle", all(root(activity)).filterIsInstance<android.widget.EditText>().single().text.toString())
        controller!!.recreate(); settle()
        val recreated = controller!!.get()
        assertEquals("unique needle", all(root(recreated)).filterIsInstance<android.widget.EditText>().single().text.toString())
        assertEquals(listOf("h105"), all(root(recreated)).filterIsInstance<NativeHistoryCard>().map { it.recordId })
    }
    @Test fun historyCardUsesFormattedMetadataThreeLineBodyAndMappedFailure() {
        host.historyOverrides[0] = JSONObject().put("id", "h0").put("createdAt", "2026-11-28T00:00:00Z")
            .put("rawTranscript", "Original 0").put("finalText", "Record 0")
            .put("durationMs", 65000).put("errorCode", "polishFailed")
        val activity = start("history")
        val card = all(root(activity)).filterIsInstance<NativeHistoryCard>().first()
        val labels = all(card).filterIsInstance<TextView>()
        assertEquals(activity.dp(16), card.paddingStart)
        assertFalse(labels[0].text.contains("T00:00:00Z"))
        assertEquals("1 min 5 s", labels[1].text)
        assertEquals(3, labels.single { it.text.toString() == "Record 0" }.maxLines)
        assertTrue(texts(card).any { it.contains("Polishing incomplete; original retained") })
        openRecord(activity)
        assertTrue(texts(detail(activity)).contains("Original 0"))
    }
    @Test fun omniPipelineAndModelSelectionUseRealCommandsWithoutEchoingCredentials() {
        host.settingsSupported = true; host.batchAPorts = true; host.omniModelPorts = true
        val activity = start("settings")
        tapSettingsRow(activity, "Developer mode")
        button(root(activity), "Multimodal model").performClick(); settle()
        assertEquals("multimodal", host.mutationArguments.single().getJSONObject("edits").getString("/pipelineMode"))
        assertTrue(host.mutationArguments.single().getJSONObject("edits").getBoolean("/multimodalPipelineEnabled"))
        all(root(activity)).single { it.contentDescription == "Configure Custom compatible API" }.performClick(); settle()
        val dialog = latestDialog()
        val form = all(dialog.window!!.decorView).filterIsInstance<NativeChannelEditorView>().single()
        val fields = all(form).filterIsInstance<EditText>()
        assertTrue(fields.single { it.contentDescription == "API Key" }.text.isEmpty())
        assertTrue(host.requests.none { it.first == "list_provider_models" })
        fields.single { it.contentDescription == "Model name" }.setText("remote-audio")
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertFalse(dialog.isShowing)
        assertTrue(host.mutationArguments.any { it.optString("account") == "omni.model" && it.optString("value") == "remote-audio" })
        assertFalse(host.mutationArguments.any { it.optString("account") == "omni.api_key" })
    }
    @Test fun sherpaPagePollsRealProgressAndManagesInstalledModelWithConfirmation() {
        host.settingsSupported = true; host.omniModelPorts = true
        val activity = start("settings")
        tapSettingsRow(activity, "Speech settings")
        tapSettingsRow(activity, "Manage Sherpa models")
        val page = all(root(activity)).filterIsInstance<NativeLocalModelsView>().single()
        button(page, "Download").performClick(); settle()
        host.modelBytes = 1024L * 1024
        mainLooper().idleFor(java.time.Duration.ofMillis(1250)); settle()
        assertEquals(25, all(page).filterIsInstance<com.openless.app.mainui.components.NativeLevelMeter>().single().progress)
        button(page, "Cancel download").performClick(); settle()
        assertTrue(texts(page).contains("Download cancelled"))
        assertTrue(button(page, "Resume download").isEnabled)
        host.modelInstalled = true; host.modelPhase = "finished"
        button(page, "Refresh status").performClick(); settle()
        button(page, "Use this model").performClick(); settle()
        assertTrue(texts(page).contains("Current model"))
        button(page, "Disable local model").performClick(); settle()
        button(page, "Delete model").performClick(); settle()
        assertFalse(host.commands.contains("delete_native_model"))
        latestDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertTrue(host.commands.contains("delete_native_model"))
        assertTrue(button(page, "Download").isEnabled)
    }
    @Test fun fiveDestinationsLoadRealGatewayResultsAndUseNativeDockSelection() {
        val activity = start()
        assertTrue(texts(root(activity)).contains("Total sessions"))
        assertTrue(texts(root(activity)).contains("0"))
        tapDock(activity, "History")
        assertTrue(texts(root(activity)).contains("Record 0"))
        assertTrue(texts(root(activity)).contains("Showing 120 of 120 items"))
        tapDock(activity, "Words"); assertTrue(texts(root(activity)).contains("Existing phrase"))
        tapDock(activity, "Settings")
        tapSettingsRow(activity, "Developer mode"); assertTrue(texts(root(activity)).contains("Added channel"))
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        tapDock(activity, "Style"); assertTrue(texts(root(activity)).contains("Actual style"))
        assertEquals(listOf("Home", "Words", "My styles", "Settings", "More actions"),
            all(dock(activity)).filterIsInstance<com.openless.app.mainui.components.NativeDockItem>().map { it.text.toString() })
        assertEquals("My styles", all(dock(activity)).filterIsInstance<com.openless.app.mainui.components.NativeDockItem>().single { it.isSelected }.text.toString())
    }
    @Test fun incompleteHostCapabilitiesNeverTriggerRecordingOverlayOrPermissionEffects() {
        val activity = start()
        assertTrue(all(root(activity)).none { it is MainRecordingCard })
        tapDock(activity, "Settings")
        tapSettingsRow(activity, "Keyboard and floating overlay")
        assertTrue(texts(root(activity)).any { it.contains("Allow display over other apps") || it.contains("Overlay is not enabled") })
        assertTrue(host.commands.none { it.contains("start_dictation") || it.contains("overlay") || it.contains("permission") })
    }
    @Test fun capabilityFailureStaysOnStartupErrorInsteadOfTreatingRunningBackendAsReady() {
        host.failCapabilities = true
        val activity = start()
        assertTrue(texts(root(activity)).any { it.contains("Native data service is not ready") })
        assertEquals(View.GONE, dock(activity).visibility)
        assertTrue(host.commands.none { it == "get_history" || it == "get_history_count" })
    }
    @Test fun bindAndGroupReplacementMakeOldDockButtonsInert() {
        val activity = start()
        val oldHome = all(dock(activity)).filterIsInstance<com.openless.app.mainui.components.NativeDockItem>().single { it.text.toString() == "Home" }
        tapDock(activity, "Style")
        assertTrue(oldHome.isEnabled)
        assertSame(oldHome, all(dock(activity)).filterIsInstance<com.openless.app.mainui.components.NativeDockItem>().first())
        assertTrue(texts(root(activity)).contains("Actual style"))
        tapDock(activity, "Market")
        assertTrue(texts(root(activity)).any { it.contains("still being migrated") })
        assertEquals(View.GONE, dock(activity).visibility)
    }
    @Test fun vocabularySaveIsRealSingleMutationAndBusyModalCannotEscapeThroughBackOrDock() {
        val activity = start()
        val editor = addEditor(activity)
        assertEquals(View.GONE, dock(activity).visibility)
        editor.getButton(DialogInterface.BUTTON_POSITIVE).performClick()
        editor.getButton(DialogInterface.BUTTON_POSITIVE).performClick()
        assertFalse(editor.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled)
        assertFalse(editor.getButton(DialogInterface.BUTTON_NEGATIVE).isEnabled)
        activity.onBackPressedDispatcher.onBackPressed()
        assertTrue(editor.isShowing)
        settle()
        assertFalse(editor.isShowing)
        assertEquals(1, mutationCount())
        assertEquals("New native phrase", host.mutationArguments.single().getString("phrase"))
        assertFalse(host.mutationArguments.single().has("note"))
        assertEquals(View.VISIBLE, dock(activity).visibility)
    }
    @Test fun failedVocabularySaveDismissedByBackOrOutsideRefreshesAndAllowsNextExplicitSave() {
        val activity=start()
        for(back in listOf(true,false)) {
            val editor=addEditor(activity)
            host.failMutation=true
            editor.getButton(DialogInterface.BUTTON_POSITIVE).performClick();settle()
            val reads=host.commands.count{it=="list_vocab"}
            assertFalse(editor.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled)
            if(back)editor.onBackPressed() else {
                val event=android.view.MotionEvent.obtain(0,0,android.view.MotionEvent.ACTION_OUTSIDE,-20f,-20f,0)
                editor.onTouchEvent(event);event.recycle()
            }
            settle();assertFalse(editor.isShowing)
            assertTrue(host.commands.count{it=="list_vocab"}>reads)
            host.failMutation=false
            val next=addEditor(activity)
            val before=mutationCount()
            next.getButton(DialogInterface.BUTTON_POSITIVE).performClick();settle()
            assertEquals(before+1,mutationCount());assertFalse(next.isShowing)
        }
    }
    @Test fun failedSettingsSaveDismissedByBackReloadsRevisionBeforeAnotherSave() {
        host.settingsSupported=true
        val activity=start("settings");tapSettingsRow(activity,"Appearance")
        host.failSettingMutation=true
        button(root(activity), "Light").performClick();settle()
        assertEquals(1, host.mutationArguments.size)
        button(root(activity), "Dark").performClick();settle()
        assertEquals(1, host.mutationArguments.size) // An uncertain save cannot reuse the stale revision.
        activity.onBackPressedDispatcher.onBackPressed();settle()
        host.failSettingMutation=false
        tapSettingsRow(activity,"Appearance")
        button(root(activity), "Dark").performClick();settle()
        assertEquals(2,host.mutationArguments.size)
        assertEquals(8L,host.mutationArguments.last().getLong("expectedRevision"))
        assertFalse(ShadowDialog.getLatestDialog()?.isShowing == true)
    }

    @Test fun installedMarketStyleCanActivateOfflineAndDisabledLocalStyleCanBeReenabled() {
        host.settingsSupported=true;host.batchAPorts=true;host.marketInstalled=true;host.failMarketDetail=true;host.styleEnabled=false
        val activity=start("style")
        all(root(activity)).filterIsInstance<NativeStyleCard>().single { it.contentDescription.toString().startsWith("Actual style,") }.useButton.performClick(); settle()
        assertTrue(host.styleEnabled);assertTrue(host.styleActive)
        assertEquals("style1",host.requests.last{it.first=="activate_native_style"}.second.getString("id"))
        val state=NativeMarketState()
        val view=NativeStyleDetailView(activity,host,state,"fixture-market",null,
            setOf("get_native_marketplace_detail","list_style_packs","activate_native_style"),MainUiTheme.light(),{})
        host.drainWorker();settle()
        assertTrue(texts(view).contains("Could not load market details"))
        val use=button(view,"Use this style")
        assertTrue(use.isEnabled)
        val activations=host.commands.count{it=="activate_native_style"}
        use.performClick();use.performClick();host.drainWorker();settle()
        use.performClick();settle() // A retained, detached button cannot replay activation.
        assertEquals(activations+1,host.commands.count{it=="activate_native_style"})
        assertTrue(host.marketActive)
        assertEquals("installed-fixture",host.requests.last{it.first=="activate_native_style"}.second.getString("id"))
        assertFalse(host.commands.contains("install_native_marketplace_pack"))
        view.dispose()
    }

    @Test fun lostMutationAcknowledgementDoesNotAllowDuplicateRetry() {
        val activity = start()
        val editor = addEditor(activity)
        host.failMutation = true
        editor.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertTrue(editor.isShowing)
        assertFalse(editor.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled)
        editor.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertEquals(1, mutationCount())
        assertTrue(texts(editor.window!!.decorView).any { it.contains("will not resend") })
        editor.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); settle()
        assertFalse(editor.isShowing)
    }
    @Test fun dispatchedMutationDuringStopDoesNotReplayOrLeaveScreenPermanentlyBusy() {
        val activity = start()
        val editor = addEditor(activity)
        host.duringMutation = { controller!!.pause().stop() }
        editor.getButton(DialogInterface.BUTTON_POSITIVE).performClick()
        settle()
        assertEquals(1, mutationCount())
        host.duringMutation = null
        controller!!.start().resume().visible(); settle()
        assertEquals(1, mutationCount())
        assertTrue(texts(root(controller!!.get())).any { it.contains("will not be retried automatically") })
        assertTrue(all(root(controller!!.get())).single { it.contentDescription == "Add phrase" }.isEnabled)
    }
    @Test fun recreationRetainsRouteAndScrollWithoutSavingEditorText() {
        val activity = start("history")
        val scroll = all(root(activity)).filterIsInstance<ScrollView>().single()
        scroll.scrollTo(0, 300)
        assertEquals(300, scroll.scrollY)
        controller!!.recreate(); settle()
        val recreated = controller!!.get()
        assertTrue(texts(root(recreated)).contains("Record 0"))
        val restored = all(root(recreated)).filterIsInstance<ScrollView>().single()
        assertEquals(300, restored.scrollY)
        assertEquals(View.GONE, dock(recreated).visibility)
    }
    @Test fun settingsSubpageKeepsNavigationBarClearanceWithAndWithoutKeyboard() {
        host.settingsSupported=true
        val activity=start("settings")
        tapSettingsRow(activity,"Appearance")
        val scroll=all(root(activity)).filterIsInstance<ScrollView>().single()
        val viewRoot=ReflectionHelpers.callInstanceMethod<Any>(root(activity),"getViewRootImpl")
        fun apply(ime:Boolean) {
            val frame=android.view.WindowInsets.Builder()
                .setSystemWindowInsets(android.graphics.Insets.of(0,24,0,if(ime)300 else 48))
                .setStableInsets(android.graphics.Insets.of(0,24,0,48)).build()
            ReflectionHelpers.setField(viewRoot,"mLastWindowInsets",frame)
            ViewCompat.dispatchApplyWindowInsets(root(activity),WindowInsetsCompat.toWindowInsetsCompat(frame,root(activity)))
            layout(activity)
        }
        apply(false);assertEquals(View.GONE,dock(activity).visibility);assertEquals(48,scroll.paddingBottom)
        apply(true);assertEquals(0,scroll.paddingBottom) // IME inset belongs to body, never doubled in scroll.
        val body=ReflectionHelpers.getField<View>(activity,"body")
        assertEquals(300,body.paddingBottom)
        apply(false);assertEquals(48,scroll.paddingBottom)
        scroll.fullScroll(View.FOCUS_DOWN)
        assertEquals(48,scroll.paddingBottom)
        assertTrue(scroll.getChildAt(0).bottom-scroll.scrollY<=scroll.height-scroll.paddingBottom)
    }
    @Test @Config(sdk=[29,30,31,32,33,34], qualifiers="w400dp-h800dp-notnight-mdpi")
    fun forcedDarkThemeUsesLightStatusIconsOnASystemLightDevice() {
        host.startupTheme="dark"
        val activity=start()
        val bars=androidx.core.view.WindowCompat.getInsetsController(activity.window,root(activity))
        assertFalse(bars.isAppearanceLightStatusBars)
        assertFalse(bars.isAppearanceLightNavigationBars)
        assertEquals(android.graphics.Color.TRANSPARENT, activity.window.statusBarColor)
        assertEquals(android.graphics.Color.TRANSPARENT, activity.window.navigationBarColor)
        assertFalse(activity.window.isStatusBarContrastEnforced)
        assertFalse(activity.window.isNavigationBarContrastEnforced)
        ReflectionHelpers.callInstanceMethod<Unit>(activity,"setThemeMode",ReflectionHelpers.ClassParameter.from(String::class.java,"light"))
        assertTrue(bars.isAppearanceLightStatusBars)
        assertTrue(bars.isAppearanceLightNavigationBars)
    }
    @Test @Config(sdk=[29,30,31,32,33,34], qualifiers="w400dp-h800dp-night-mdpi")
    fun forcedLightThemeUsesDarkStatusIconsAndSystemModeRestoresNightContrast() {
        host.startupTheme="light"
        val activity=start()
        val bars=androidx.core.view.WindowCompat.getInsetsController(activity.window,root(activity))
        assertTrue(bars.isAppearanceLightStatusBars)
        assertTrue(bars.isAppearanceLightNavigationBars)
        ReflectionHelpers.callInstanceMethod<Unit>(activity,"setThemeMode",ReflectionHelpers.ClassParameter.from(String::class.java,"system"))
        assertFalse(bars.isAppearanceLightStatusBars)
        assertFalse(bars.isAppearanceLightNavigationBars)
    }

    @Test fun keyboardInsetsHideDockAndClearScrollTailThenRestoreMeasuredOverlayClearance() {
        val activity = start()
        val scroll = all(root(activity)).filterIsInstance<ScrollView>().single()
        val initial = scroll.paddingBottom
        assertTrue(initial >= dock(activity).height)
        fun platformInsets(ime: Boolean) = android.view.WindowInsets.Builder()
            .setSystemWindowInsets(android.graphics.Insets.of(0, 24, 0, if (ime) 300 else 24))
            .setStableInsets(android.graphics.Insets.of(0, 24, 0, 24)).build()
        val viewRoot = ReflectionHelpers.callInstanceMethod<Any>(root(activity), "getViewRootImpl")
        fun dispatch(ime: Boolean) {
            val frame = platformInsets(ime)
            ReflectionHelpers.setField(viewRoot, "mLastWindowInsets", frame)
            val actualRoot = ViewCompat.getRootWindowInsets(root(activity))!!
            @Suppress("DEPRECATION")
            val stableBottom = actualRoot.stableInsets.bottom
            assertEquals("Fixture must supply the real attached root stable nav-bar inset", 24, stableBottom)
            val compat = WindowInsetsCompat.toWindowInsetsCompat(frame, root(activity))
            assertEquals("Fixture IME visibility before production listener", ime,
                compat.isVisible(WindowInsetsCompat.Type.ime()))
            assertEquals(if (ime) 300 else 0, compat.getInsets(WindowInsetsCompat.Type.ime()).bottom)
            assertEquals(24, compat.getInsets(WindowInsetsCompat.Type.navigationBars()).bottom)
            ViewCompat.dispatchApplyWindowInsets(root(activity), compat)
            layout(activity)
        }
        dispatch(true)
        assertEquals(View.GONE, dock(activity).visibility)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, dock(activity).importantForAccessibility)
        assertEquals(0, scroll.paddingBottom)
        dispatch(false)
        assertEquals(View.VISIBLE, dock(activity).visibility)
        assertEquals(dock(activity).height + 24 + activity.dp(26), scroll.paddingBottom)
        assertEquals(34, (dock(activity).layoutParams as android.widget.FrameLayout.LayoutParams).bottomMargin)
        assertEquals(0, dock(activity).paddingBottom)
    }
    @Test fun settingsSearchFiltersInPlaceAndSurvivesSecondaryPageAndRecreation() {
        host.settingsSupported = true
        val activity = start("settings")
        val home = all(root(activity)).filterIsInstance<NativeSettingsHomeView>().single()
        all(root(activity)).single { it.contentDescription == "Search settings" }.performClick(); settle()
        val field = all(root(activity)).filterIsInstance<EditText>().single()
        field.setText("Speech"); settle()
        assertSame(home, all(root(activity)).filterIsInstance<NativeSettingsHomeView>().single())
        val matches = all(home).filterIsInstance<MainSettingsRow>().filter { it.isShown }
        assertEquals(1, matches.size)
        assertTrue(matches.single().contentDescription.toString().startsWith("Speech settings"))
        activity.onCoreEvent("preferences", "{}")
        mainLooper().idleFor(java.time.Duration.ofMillis(300)); settle()
        assertSame(field, all(root(activity)).filterIsInstance<EditText>().single())
        tapSettingsRow(activity, "Speech settings")
        assertEquals(View.GONE, dock(activity).visibility)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals("Speech", all(root(activity)).filterIsInstance<EditText>().single().text.toString())
        controller!!.recreate(); settle()
        val recreated = controller!!.get()
        assertEquals("Speech", all(root(recreated)).filterIsInstance<EditText>().single().text.toString())
        all(root(recreated)).single { it.contentDescription == "Close search" }.performClick(); settle()
        assertTrue(all(root(recreated)).none { it is EditText })
        assertEquals(10, all(root(recreated)).filterIsInstance<NativeSettingsHomeView>().flatMap(::all).filterIsInstance<MainSettingsRow>().count { it.isShown })
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun diagnosticsRetentionEditorsPersistCountAndAudioDurationIndependently() {
        host.settingsSupported = true
        val activity = start("settings")
        tapSettingsRow(activity, "Advanced settings")
        tapSettingsRow(activity, "History retention")
        var sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
        assertTrue(sheet.isShowing)
        var field = all(sheet.window!!.decorView).filterIsInstance<EditText>().single()
        assertEquals("200", field.text.toString())
        field.setText("4"); sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertNotNull(field.error); assertTrue(host.mutationArguments.isEmpty())
        field.setText("25"); sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertFalse(sheet.isShowing)
        assertEquals(25, host.preferences.getInt("historyMaxEntries"))
        assertEquals(30, host.preferences.getInt("historyRetentionDays"))
        assertFalse(host.preferences.getBoolean("recordAudioForDebug"))
        tapSettingsRow(activity, "Debug recordings")
        sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
        field = all(sheet.window!!.decorView).filterIsInstance<EditText>().single()
        assertEquals("30", field.text.toString()); field.setText("14")
        touchControl(all(sheet.window!!.decorView).filterIsInstance<com.openless.app.mainui.components.NativeSwitch>().single())
        sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertFalse(sheet.isShowing)
        assertEquals(25, host.preferences.getInt("historyMaxEntries"))
        assertEquals(14, host.preferences.getInt("historyRetentionDays"))
        assertTrue(host.preferences.getBoolean("recordAudioForDebug"))
        assertEquals(2, host.mutationArguments.size)
        assertEquals(8L, host.mutationArguments.last().getLong("expectedRevision"))
    }
    @Test fun nestedSettingsReturnToTheirActualSourceAfterRecreation() {
        host.settingsSupported = true
        val activity = start("settings")
        tapSettingsRow(activity, "Check system permissions")
        tapSettingsRow(activity, "Shizuku status and recovery")
        controller!!.recreate(); settle()
        val recreated = controller!!.get()
        recreated.onBackPressedDispatcher.onBackPressed(); settle()
        assertTrue(all(root(recreated)).any { it is NativeInputSettingsView })
        assertEquals(View.GONE, dock(recreated).visibility)
        recreated.onBackPressedDispatcher.onBackPressed(); settle()
        assertTrue(all(root(recreated)).any { it is NativeSettingsHomeView })
        assertEquals(View.VISIBLE, dock(recreated).visibility)
    }
    @Test fun settingsTranslationConfigurationReturnsThroughTranslationInsteadOfSettingsRoot() {
        host.settingsSupported = true; host.batchBPorts = true
        val activity = start("settings")
        tapSettingsRow(activity, "Translation")
        assertTrue(texts(root(activity)).contains("English"))
        assertEquals(View.GONE, dock(activity).visibility)
        tapSettingsRow(activity, "Translation model")
        assertTrue(all(root(activity)).any { it is NativeSpeechSettingsView })
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertTrue(texts(root(activity)).contains("Translation model"))
        assertEquals(View.GONE, dock(activity).visibility)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.VISIBLE, dock(activity).visibility)
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun voiceEntryAndFixedL2HeaderMatchP13WithoutADuplicateLargeTitleOrDock() {
        host.settingsSupported = true; host.omniModelPorts = true
        val activity = start("settings")
        val home = all(root(activity)).filterIsInstance<NativeSettingsHomeView>().single()
        val input = all(home).filterIsInstance<MainSettingsGroup>().single {
            (it.getChildAt(0) as TextView).text == "Input and speech"
        }
        assertTrue(all(input).filterIsInstance<MainSettingsRow>().first().contentDescription.toString().startsWith("Speech settings,"))
        tapSettingsRow(activity, "Speech settings")
        val title = all(root(activity)).filterIsInstance<TextView>().single { it.text == "Speech settings" }
        assertEquals(17f, title.textSize, 0.01f)
        assertEquals(1f, title.alpha, 0f)
        assertEquals(View.GONE, dock(activity).visibility)
        val screen = ReflectionHelpers.getField<NativeMainScreen>(activity, "screen")
        screen.scroll.scrollTo(0, 600); settle()
        assertEquals(1f, title.alpha, 0f)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertTrue(all(root(activity)).any { it is NativeSettingsHomeView })
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun pipelineSwitchReusesThePageAndControlsAndNeverReloadsChannelLists() {
        host.settingsSupported = true; host.omniModelPorts = true
        val activity = start("settings")
        tapSettingsRow(activity, "Developer mode")
        val view = all(root(activity)).filterIsInstance<NativeSpeechSettingsView>().single()
        val control = all(view).filterIsInstance<com.openless.app.mainui.components.NativeSegmentedControl>().single()
        val channels = host.commands.count { it == "list_channels" }
        button(control, "Multimodal model").performClick(); settle()
        assertSame(view, all(root(activity)).filterIsInstance<NativeSpeechSettingsView>().single())
        assertSame(control, all(view).filterIsInstance<com.openless.app.mainui.components.NativeSegmentedControl>().single())
        assertTrue(button(control, "Multimodal model").isSelected)
        button(control, "Traditional").performClick(); settle()
        assertTrue(button(control, "Traditional").isSelected)
        assertEquals(channels, host.commands.count { it == "list_channels" })
        assertEquals(2, host.mutationArguments.size)
        assertEquals(7L, host.mutationArguments.first().getLong("expectedRevision"))
        assertEquals(8L, host.mutationArguments.last().getLong("expectedRevision"))
    }
    @Test fun unknownPipelineDoesNotOfferASelectionThatWouldOverwriteAnUnrecognizedMode() {
        host.settingsSupported = true; host.omniModelPorts = true
        ReflectionHelpers.getField<JSONObject>(host, "preferences").put("pipelineMode", "future-mode")
        val activity = start("settings")
        tapSettingsRow(activity, "Developer mode")
        val view = all(root(activity)).filterIsInstance<NativeSpeechSettingsView>().single()
        val selector = all(view).filterIsInstance<com.openless.app.mainui.components.NativeSegmentedControl>().single()
        assertTrue(all(selector).filterIsInstance<Button>().none { it.isEnabled })
        assertTrue(texts(view).any { it.contains("cannot be changed here") })
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun uncertainPipelineAcknowledgementReadsBackWithoutReplayingOrRebuilding() {
        host.settingsSupported = true; host.omniModelPorts = true
        val activity = start("settings")
        tapSettingsRow(activity, "Developer mode")
        val view = all(root(activity)).filterIsInstance<NativeSpeechSettingsView>().single()
        val selector = all(view).filterIsInstance<com.openless.app.mainui.components.NativeSegmentedControl>().single()
        host.failSettingMutation = true // Backend applies the edit, but its acknowledgement is lost.
        button(selector, "Multimodal model").performClick(); settle()
        assertEquals(1, host.mutationArguments.size)
        assertSame(view, all(root(activity)).filterIsInstance<NativeSpeechSettingsView>().single())
        assertTrue(button(selector, "Multimodal model").isSelected)
        assertFalse(view.busy)
        assertEquals(3, host.commands.count { it == "get_settings_snapshot" }) // pipeline initial/readback plus independent polish controls
        assertTrue(texts(view).any { it.contains("not confirmed") })
    }
    @Test fun returningFromAndroidSettingsRefreshesTheSameRowsWithoutWritingOrStartingCapture() {
        val activity = start("settings")
        tapSettingsRow(activity, "Keyboard and floating overlay")
        val view = all(root(activity)).filterIsInstance<NativeInputSettingsView>().single()
        val mic = all(view).filterIsInstance<MainSettingsRow>().single { it.contentDescription.toString().startsWith("Microphone permission,") }
        assertTrue(mic.contentDescription.toString().contains("Not allowed"))
        android.provider.Settings.Secure.putString(activity.contentResolver, android.provider.Settings.Secure.ENABLED_INPUT_METHODS,
            "${activity.packageName}/.OpenLessImeService")
        android.provider.Settings.Secure.putString(activity.contentResolver, android.provider.Settings.Secure.DEFAULT_INPUT_METHOD,
            "${activity.packageName}/.OpenLessImeService")
        shadowOf(activity.application).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        controller!!.pause().resume(); settle()
        assertSame(view, all(root(activity)).filterIsInstance<NativeInputSettingsView>().single())
        assertTrue(mic.contentDescription.toString().contains("Allowed"))
        assertTrue(host.mutationArguments.isEmpty())
        assertTrue(host.commands.none { it.contains("start_dictation") })
        assertNull(shadowOf(activity).lastRequestedPermission)
    }
    @Test fun helpStaysInAppAsInHtmlAndShizukuIsAChildOfAndroidInput() {
        val activity = start("settings")
        tapSettingsRow(activity, "Help center")
        assertEquals(View.GONE, dock(activity).visibility)
        assertNull(shadowOf(activity).nextStartedActivity)
        assertTrue(texts(root(activity)).contains("Enable keyboard"))
        assertTrue(texts(root(activity)).contains("Styles and translation"))
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        tapSettingsRow(activity, "Keyboard and floating overlay")
        tapSettingsRow(activity, "Shizuku status and recovery")
        assertTrue(all(root(activity)).any { it is NativeShizukuSettingsView })
        tapSettingsRow(activity, "Recover accessibility service")
        assertTrue(ReflectionHelpers.getField<NativeMainScreen>(activity, "screen").hasModal)
        latestDialog().getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); settle()
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertTrue(all(root(activity)).any { it is NativeInputSettingsView })
        assertEquals(View.GONE, dock(activity).visibility)
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun voiceEditEntryShowsTruthfulNoticeAndDoesNotWriteToExternalTarget() {
        val activity = start(panel = "voice-edit")
        val notice = latestDialog()
        assertTrue(texts(notice.window!!.decorView).any { it.contains("No external text") })
        assertEquals(View.GONE, dock(activity).visibility)
        notice.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertEquals(View.VISIBLE, dock(activity).visibility)
        assertEquals(0, mutationCount())
    }
    @Test fun vocabularyHeaderSelectionBarAndBackFormOneCoherentModeAcrossRecreation() {
        host.batchBPorts = true
        val activity = start("vocabulary")
        val add = all(root(activity)).single { it.contentDescription == "Add phrase" }
        val more = all(root(activity)).single { it.contentDescription == "More vocabulary actions" }
        assertEquals(activity.dp(48), add.width); assertEquals(activity.dp(48), more.width)
        more.performClick(); settle()
        val menu = latestDialog()
        menu.listView.performItemClick(menu.listView.getChildAt(0), 0, 0); settle()
        assertEquals(View.GONE, dock(activity).visibility)
        all(root(activity)).single { it.contentDescription == "Select all" }.performClick(); settle()
        assertTrue(texts(root(activity)).contains("59 selected"))
        assertTrue(all(root(activity)).filterIsInstance<NativeVocabularyRow>().all { it.isSelected })
        controller!!.recreate(); settle()
        val recreated = controller!!.get()
        assertEquals(View.GONE, dock(recreated).visibility)
        assertTrue(texts(root(recreated)).contains("59 selected"))
        all(root(recreated)).single { it.contentDescription == "Deselect all" }.performClick(); settle()
        assertTrue(texts(root(recreated)).contains("0 selected"))
        recreated.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.VISIBLE, dock(recreated).visibility)
        assertTrue(all(root(recreated)).any { it.contentDescription == "Add phrase" })
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun vocabularyTopHasOnlyOneHeaderSpaceAndUsesTheCompactBottomEditor() {
        val activity = start("vocabulary")
        val scroll = all(root(activity)).filterIsInstance<ScrollView>().single()
        val query = all(root(activity)).filterIsInstance<EditText>().single()
        val queryPosition = IntArray(2); val scrollPosition = IntArray(2)
        query.getLocationOnScreen(queryPosition); scroll.getLocationOnScreen(scrollPosition)
        assertEquals(0, scroll.paddingTop)
        assertTrue("query should not be pushed below duplicate headers", queryPosition[1] - scrollPosition[1] < activity.dp(90))
        all(root(activity)).single { it.contentDescription == "Add phrase" }.performClick(); settle()
        val editor = latestDialog()
        assertEquals(NativeSheetDialog.Presentation.WORD_EDITOR, editor.presentation)
        assertEquals(android.view.Gravity.BOTTOM, editor.window!!.attributes.gravity)
        val form = all(editor.window!!.decorView).filterIsInstance<com.openless.app.mainui.components.NativeVocabularyEditorFields>().single()
        assertSame(form.phrase.parent, form.counter.parent)
        assertEquals("0/20", form.counter.text.toString())
        assertEquals(1, all(form).filterIsInstance<EditText>().size)
        assertTrue(all(editor.window!!.decorView).filterIsInstance<android.widget.TextView>().none {
            it.text.toString().contains("备注") || it.hint?.toString()?.contains("Note") == true
        })
        editor.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); settle()
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun confirmedSingleDeleteAndItsCoreEchoKeepTheSameVocabularyPageAndSearchField() {
        val activity = start("vocabulary")
        val screen = ReflectionHelpers.getField<NativeMainScreen>(activity, "screen")
        val vocabulary = all(root(activity)).filterIsInstance<NativeVocabularyView>().single()
        val query = all(vocabulary).filterIsInstance<EditText>().single()
        val row = all(vocabulary).filterIsInstance<NativeVocabularyRow>().single()
        row.performClick(); settle()
        button(latestDialog().window!!.decorView, "Delete phrase").performClick(); settle()
        latestDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); settle()
        assertSame(screen, ReflectionHelpers.getField<NativeMainScreen>(activity, "screen"))
        assertSame(vocabulary, all(root(activity)).filterIsInstance<NativeVocabularyView>().single())
        assertSame(query, all(vocabulary).filterIsInstance<EditText>().single())
        // NativeRemovalMotionTest inspects individual frames. This integration gate checks event echoes and route identity.
        activity.onCoreEvent("backend:event", "{}")
        mainLooper().idleFor(java.time.Duration.ofMillis(700)); settle()
        assertSame(screen, ReflectionHelpers.getField<NativeMainScreen>(activity, "screen"))
        assertSame(query, all(vocabulary).filterIsInstance<EditText>().single())
        assertTrue(all(vocabulary).none { it is NativeVocabularyRow })
        assertEquals(1, host.commands.count { it == "remove_vocab" })
    }
    @Test fun singleVocabularyDeleteStillRequiresASecondConfirmationFromTheDirectEditor() {
        val activity = start("vocabulary")
        all(root(activity)).filterIsInstance<NativeVocabularyRow>().single().performClick(); settle()
        val editor = latestDialog()
        assertTrue(all(editor.window!!.decorView).filterIsInstance<EditText>().first().text.toString() == "Existing phrase")
        button(editor.window!!.decorView, "Delete phrase").performClick(); settle()
        val confirm = latestDialog()
        assertNotSame(editor, confirm)
        assertTrue(host.commands.none { it == "remove_vocab" })
        confirm.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); settle()
        assertTrue(host.commands.none { it == "remove_vocab" })
    }
    @Test fun installedStyleDetailsHideDockCopyRealExamplesAndReturnToTheSameRootCards() {
        host.nativeStylePorts = true
        val activity = start("style")
        val library = all(root(activity)).filterIsInstance<NativeStyleLibraryView>().single()
        val card = all(library).filterIsInstance<NativeStyleCard>().single { it.contentDescription.toString().startsWith("Actual style,") }
        assertTrue(all(root(activity)).any { it.contentDescription == "Edit styles" })
        card.performClick(); settle()
        assertEquals(View.GONE, dock(activity).visibility)
        assertTrue(ReflectionHelpers.getField<NativeMainScreen>(activity, "screen").hasInstalledStyleDetail)
        tapSettingsRow(activity, "Examples")
        all(root(activity)).single { it.contentDescription == "Copy content" }.performClick(); settle()
        val clipboard = activity.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
        assertTrue(clipboard.primaryClip!!.getItemAt(0).text.toString().contains("Real output"))
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.GONE, dock(activity).visibility)
        tapSettingsRow(activity, "Use this style")
        assertTrue(host.styleActive)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.VISIBLE, dock(activity).visibility)
        assertSame(library, all(root(activity)).filterIsInstance<NativeStyleLibraryView>().single())
        assertSame(card, all(library).filterIsInstance<NativeStyleCard>().single { it.contentDescription.toString().startsWith("Actual style,") })
        assertEquals("In use", card.useButton.text.toString())
        card.performClick(); settle(); controller!!.recreate(); settle()
        val recreated = controller!!.get()
        assertEquals(View.GONE, dock(recreated).visibility)
        recreated.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.VISIBLE, dock(recreated).visibility)
    }
    @Test fun styleImportHeaderOpensSystemZipPickerWithoutSendingAnImportBeforeSelection() {
        host.nativeStylePorts = true
        val activity = start("style")
        all(root(activity)).single { it.contentDescription == "Import style pack" }.performClick(); settle()
        val intent = shadowOf(activity).nextStartedActivityForResult.intent
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, intent.action)
        assertTrue(intent.getStringArrayExtra(Intent.EXTRA_MIME_TYPES)!!.contains("application/zip"))
        assertTrue(host.commands.none { it == "import_native_style_pack" })
    }
    @Test fun marketFirstOpenHasNoNetworkFailureOrFakeEmptyStateAndNoTopRightFloatingMenu() {
        host.batchAPorts = true
        val activity = start()
        tapDock(activity, "Market")
        val screen = ReflectionHelpers.getField<NativeMainScreen>(activity, "screen")
        val market = all(root(activity)).filterIsInstance<NativeStyleMarketView>().single()
        assertTrue(texts(market).none { it == "Could not load market" })
        assertTrue(texts(market).none { it == "No matching styles" })
        val marketView = all(root(activity)).filterIsInstance<NativeStyleMarketView>().single()
        assertTrue(all(marketView).none { it is com.openless.app.mainui.components.NativeSegmentedControl })
        assertTrue(texts(marketView).none { it in listOf("Popular", "Newest", "Load more") })
        assertEquals(View.GONE, dock(activity).visibility)
        assertTrue(all(root(activity)).none { (it.contentDescription == "Market filters" || it.contentDescription == "More actions") && it.isShown })
    }
    @Test fun marketScrollAutomaticallyLoadsNextPageAndStopsAfterLastPage() {
        host.batchAPorts = true
        host.marketFeedSize = 43
        val activity = start()
        tapDock(activity, "Market"); settle(); layout(activity)
        val screen = ReflectionHelpers.getField<NativeMainScreen>(activity, "screen")
        assertEquals(20, all(screen.scroll).filterIsInstance<NativeMarketCard>().size)
        screen.scroll.scrollTo(0, screen.scroll.getChildAt(0).height)
        settle(); layout(activity)
        assertEquals(40, all(screen.scroll).filterIsInstance<NativeMarketCard>().size)
        screen.scroll.scrollTo(0, screen.scroll.getChildAt(0).height)
        settle(); layout(activity)
        assertEquals(43, all(screen.scroll).filterIsInstance<NativeMarketCard>().size)
        assertTrue(texts(screen.scroll).contains("All styles loaded"))
        repeat(3) { screen.scroll.scrollTo(0, screen.scroll.getChildAt(0).height); settle(); layout(activity) }
        assertEquals(3, host.commands.count { it == "list_native_marketplace" })
    }

    @Test fun marketSearchFloatsOutsideTheListTracksImeAndReturnsAsTheSameFieldAfterDetail() {
        host.batchAPorts = true
        val activity = start()
        tapDock(activity, "Market")
        val screen = ReflectionHelpers.getField<NativeMainScreen>(activity, "screen")
        val field = all(root(activity)).filterIsInstance<EditText>().single()
        assertTrue(all(screen.scroll).none { it is EditText })
        assertTrue(all(screen.bottomBar).contains(field))
        val viewRoot = ReflectionHelpers.callInstanceMethod<Any>(root(activity), "getViewRootImpl")
        fun insets(ime: Boolean) {
            val frame = android.view.WindowInsets.Builder()
                .setSystemWindowInsets(android.graphics.Insets.of(0, 24, 0, if (ime) 300 else 24))
                .setStableInsets(android.graphics.Insets.of(0, 24, 0, 24)).build()
            ReflectionHelpers.setField(viewRoot, "mLastWindowInsets", frame)
            ViewCompat.dispatchApplyWindowInsets(root(activity), WindowInsetsCompat.toWindowInsetsCompat(frame, root(activity)))
            layout(activity)
        }
        insets(false)
        assertEquals(34, (screen.bottomBar.layoutParams as android.widget.FrameLayout.LayoutParams).bottomMargin)
        assertEquals(24 + 10 + maxOf(screen.bottomBar.height, 48) + 16, screen.scroll.paddingBottom)
        insets(true)
        assertEquals(0, (screen.bottomBar.layoutParams as android.widget.FrameLayout.LayoutParams).bottomMargin)
        assertEquals(300, ReflectionHelpers.getField<View>(activity, "body").paddingBottom)
        assertEquals(maxOf(screen.bottomBar.height, 48) + 16, screen.scroll.paddingBottom)
        insets(false)
        field.setText("kept query"); mainLooper().idleFor(java.time.Duration.ofMillis(280)); settle()
        all(screen.scroll).filterIsInstance<NativeMarketCard>().single().performClick(); settle()
        assertEquals(View.INVISIBLE, screen.bottomBar.visibility)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(View.VISIBLE, screen.bottomBar.visibility)
        assertSame(field, all(root(activity)).filterIsInstance<EditText>().single())
        assertEquals("kept query", field.text.toString())
        assertEquals(View.VISIBLE, screen.bottomBar.visibility)
        assertTrue(all(all(root(activity)).filterIsInstance<NativeStyleMarketView>().single()).none { it is com.openless.app.mainui.components.NativeSegmentedControl })
    }
    @Test fun nativeBackRestoresPreviousDestinationRatherThanFinishingImmediately() {
        val activity = start()
        tapDock(activity, "History")
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertFalse(activity.isFinishing)
        assertEquals("Home", all(dock(activity)).filterIsInstance<com.openless.app.mainui.components.NativeDockItem>().single { it.isSelected }.text.toString())
    }
}
