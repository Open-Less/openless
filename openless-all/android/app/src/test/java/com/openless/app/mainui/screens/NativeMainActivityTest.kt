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
    var voiceSupported = false
    var failMutation = false
    var failNextHistory = false
    private val queue = NativeCommandQueue(Executor { work.addLast(it) }, Executor { main.post(it) }) { command, raw ->
        commands.add(command)
        val args = JSONObject(raw)
        val value: Any = when (command) {
            "test_initialize" -> JSONObject().put("contractVersion", "2.0.0").put("backend", JSONObject().put("running", true))
            "get_native_capabilities" -> if (failCapabilities) error("fixture capabilities unavailable") else capabilities()
            "get_history_count" -> 120
            "get_activity_stats" -> JSONArray()
            "get_history" -> {
                if (failNextHistory) { failNextHistory = false; error("fixture read failure") }
                JSONArray().apply { repeat(120) { index -> put(JSONObject().put("id", "h$index")
                    .put("createdAt", "2026-11-28T00:00:00Z").put("rawTranscript", "Original $index")
                    .put("finalText", "Record $index").put("hasAudioRecording", false)) } }
            }
            "list_vocab" -> JSONArray().put(JSONObject().put("id", "v1").put("phrase", "Existing phrase").put("note", "Actual note").put("enabled", true))
            "list_style_packs" -> JSONArray().put(JSONObject().put("id", "style1").put("name", "Actual style").put("description", "Stored description").put("enabled", true))
            "get_settings" -> JSONObject().put("themeMode", "system").put("historyRetentionDays", 30).put("recordAudioForDebug", false)
            "list_channels" -> JSONArray().put(JSONObject().put("id", "channel1").put("name", "Added channel").put("providerType", "openai").put("enabled", true))
            "add_vocab", "update_vocab", "remove_vocab", "set_vocab_enabled" -> {
                mutationArguments.add(args)
                duringMutation?.invoke()
                if (failMutation) error("fixture mutation acknowledgement lost")
                if (command == "add_vocab") JSONObject().put("id", "created").put("phrase", args.getString("phrase")).put("enabled", true)
                else JSONObject.NULL
            }
            else -> error("Unexpected test host command: $command")
        }
        JSONObject().put("ok", true).put("value", value).toString()
    }
    private fun capabilities() = JSONObject().put("contractVersion", "2.0.0")
        .put("platform", JSONObject().put("supportsInAppDictation", voiceSupported).put("supportsOverlay", false))
        .put("supportedCommands", JSONArray(listOf("get_history_count", "get_activity_stats", "get_history", "list_vocab",
            "list_style_packs", "get_settings", "list_channels", "add_vocab", "update_vocab", "remove_vocab", "set_vocab_enabled")))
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
        val activity = start()
        assertTrue(texts(root(activity)).any { it.contains("Native data service is not ready") })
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
