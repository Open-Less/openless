package com.openless.app.mainui.screens

import android.app.AlertDialog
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
import com.openless.app.mainui.components.FloatingMainDock
import com.openless.app.mainui.core.NativeCommandQueue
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
import org.robolectric.shadows.ShadowAlertDialog
import org.robolectric.Shadows.shadowOf
import org.robolectric.util.ReflectionHelpers
import java.util.ArrayDeque
import java.util.Locale
import java.util.concurrent.Executor

/** Test-only Application: never calls production Application.onCreate or loads JNI. */
class GatewayTestApplication : Application(), NativeUiGatewayOwner {
    var fake = UiFixtureGateway()
    override val nativeUiGateway: NativeUiGateway get() = fake
}

/** Native host effects only are faked; screen Views and lifetime queue are real. */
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
        android.provider.Settings.Global.putFloat(RuntimeEnvironment.getApplication().contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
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
        val button = all(dock(activity)).filterIsInstance<Button>().single { it.text.toString() == label }
        assertTrue("Native dock button must be enabled", button.isEnabled)
        assertTrue(button.performClick()); settle()
    }
    private fun button(view: View, label: String): Button = all(view).filterIsInstance<Button>().single { it.text.toString() == label }
    private fun latestDialog(): AlertDialog = ShadowAlertDialog.getLatestAlertDialog().also { assertTrue(it.isShowing) }
    private fun addEditor(activity: MainActivity): AlertDialog {
        tapDock(activity, "Words")
        assertTrue(button(root(activity), "Add phrase").performClick())
        val dialog = latestDialog()
        all(dialog.window!!.decorView).filterIsInstance<EditText>().first().setText("New native phrase")
        return dialog
    }
    private fun mutationCount() = host.commands.count { it in listOf("add_vocab", "update_vocab", "remove_vocab", "set_vocab_enabled") }

    @Test fun defaultHostOpensRealKeyboardSettingsFromSettingsDock() {
        val activity = start()
        tapDock(activity, "Settings")
        mapOf(
            "Input schemes and dictionaries" to "Schemes",
            "Keyboard appearance and layout" to "Layout",
            "Key feedback and gestures" to "Feedback",
            "Typing habits" to "Typing",
            "External keyboard" to "Hardware",
            "Connect to computer" to "Computer",
        ).forEach { (label, destination) ->
            assertTrue(all(root(activity)).single { it.contentDescription?.toString() == label }.performClick())
            val intent = shadowOf(activity).nextStartedActivity
            assertEquals(com.openless.app.NativeKeyboardSettingsActivity::class.java.name, intent.component?.className)
            assertEquals(destination, intent.getStringExtra("com.openless.app.keyboard.START"))
        }
    }

    @Test fun fiveDestinationsLoadRealGatewayResultsAndUseNativeDockSelection() {
        val activity = start()
        assertTrue(texts(root(activity)).contains("Retained records"))
        assertTrue(texts(root(activity)).contains("120"))
        tapDock(activity, "History")
        assertTrue(texts(root(activity)).contains("Record 0"))
        assertTrue(texts(root(activity)).contains("Showing 100 of 120 items"))
        tapDock(activity, "Words"); assertTrue(texts(root(activity)).contains("Existing phrase"))
        tapDock(activity, "Settings"); assertTrue(texts(root(activity)).contains("Added channel"))
        tapDock(activity, "Style"); assertTrue(texts(root(activity)).contains("Actual style"))
        assertEquals(listOf("Words", "My styles", "Market", "Translate"),
            all(dock(activity)).filterIsInstance<Button>().map { it.text.toString() })
        assertEquals("My styles", all(dock(activity)).filterIsInstance<Button>().single { it.isSelected }.text.toString())
    }
    @Test fun incompleteHostCapabilitiesNeverTriggerRecordingOverlayOrPermissionEffects() {
        val activity = start()
        assertTrue(texts(root(activity)).any { it.contains("not ready to replace") })
        assertTrue(texts(root(activity)).any { it.contains("Recording port migration") })
        tapDock(activity, "Settings")
        assertTrue(texts(root(activity)).any { it.contains("overlay port is not implemented") })
        assertTrue(host.commands.none { it.contains("start_dictation") || it.contains("overlay") || it.contains("permission") })
    }
    @Test fun capabilityFailureStaysOnStartupErrorInsteadOfTreatingRunningBackendAsReady() {
        host.failCapabilities = true
        // Resolve the failed cold start before attaching the window to the paused Compose clock.
        val owner = Robolectric.buildActivity(MainActivity::class.java).create().start().resume()
        controller = owner
        repeat(10) { host.drainWorker(); mainLooper().idle() }
        val activity = owner.visible().get()
        settle()
        // The default Views host embeds a Compose startup/recovery panel.
        val startup = all(root(activity)).filterIsInstance<androidx.compose.ui.node.RootForTest>().single()
        fun containsError(node: androidx.compose.ui.semantics.SemanticsNode): Boolean {
            val text = node.config.getOrElse(androidx.compose.ui.semantics.SemanticsProperties.Text) { emptyList() }
            return text.any { it.text.contains("Native data service is not ready") } || node.children.any(::containsError)
        }
        assertTrue(containsError(startup.semanticsOwner.rootSemanticsNode))
        assertEquals(View.GONE, dock(activity).visibility)
        assertTrue(host.commands.none { it == "get_history" || it == "get_history_count" })
    }
    @Test fun bindAndGroupReplacementMakeOldDockButtonsInert() {
        val activity = start()
        val oldHistory = all(dock(activity)).filterIsInstance<Button>().single { it.text.toString() == "History" }
        tapDock(activity, "Style")
        assertFalse(oldHistory.isEnabled)
        oldHistory.performClick(); settle()
        assertTrue(texts(root(activity)).contains("Actual style"))
        tapDock(activity, "Market")
        assertTrue(texts(root(activity)).any { it.contains("still being migrated") })
        assertEquals("Market", all(dock(activity)).filterIsInstance<Button>().single { it.isSelected }.text.toString())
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
        assertEquals(View.VISIBLE, dock(activity).visibility)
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
        assertTrue(button(root(controller!!.get()), "Add phrase").isEnabled)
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
        assertEquals("History", all(dock(recreated)).filterIsInstance<Button>().single { it.isSelected }.text.toString())
    }
    @Test fun keyboardInsetsHideDockAndClearScrollTailThenRestoreMeasuredOverlayClearance() {
        val activity = start("history")
        val scroll = all(root(activity)).filterIsInstance<ScrollView>().single()
        val initial = scroll.paddingBottom
        assertTrue(initial >= dock(activity).height)
        // API 29 has no platform per-type IME visibility bit. Real adjustResize
        // dispatch uses systemWindow.bottom=IME height and a stable nav-bar bottom.
        // AndroidX unwraps/re-wraps dispatch; its Builder's overridden type array is
        // not a substitute for the attached root's stable WindowInsets (core1.13.1
        // Impl20.getInsetsForType / getRootStableInsets). Model the framework cache,
        // whose exact field is verified in Android10 ViewRootImpl.getWindowInsets.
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
        assertTrue(scroll.paddingBottom >= dock(activity).height + 24)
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
    @Test fun nativeBackRestoresPreviousDestinationRatherThanFinishingImmediately() {
        val activity = start()
        tapDock(activity, "History"); tapDock(activity, "Settings")
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertFalse(activity.isFinishing)
        assertEquals("History", all(dock(activity)).filterIsInstance<Button>().single { it.isSelected }.text.toString())
    }
}
