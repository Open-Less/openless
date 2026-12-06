package com.openless.app.mainui.screens

import android.Manifest
import android.app.Activity
import android.content.DialogInterface
import android.os.Looper
import android.provider.Settings
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.ImageView
import android.widget.TextView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.junit.After
import org.junit.Before
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import org.robolectric.shadows.ShadowDialog
import java.util.Locale

/** P13 visual structure plus real, read-back-confirmed Android actions; never starts capture. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class,
    qualifiers = "w400dp-h800dp-mdpi")
@LooperMode(LooperMode.Mode.PAUSED)
class NativeSpeechSettingsViewTest {
    private lateinit var previous: Locale
    private lateinit var owner: ActivityController<Activity>
    private lateinit var host: UiFixtureGateway
    private var view: NativeSpeechSettingsView? = null
    private val routes = mutableListOf<Pair<Page, String?>>()
    private val commands = setOf("list_channels", "list_provider_descriptors", "get_settings_snapshot",
        "update_setting_fields", "get_native_omni_status", "get_native_local_models", "activate_native_model", "reorder_channels")
    @Before fun setup() {
        previous = Locale.getDefault(); Locale.setDefault(Locale.US)
        owner = Robolectric.buildActivity(Activity::class.java).setup().visible()
        host = UiFixtureGateway()
    }
    @After fun cleanup() {
        view?.close(); ShadowDialog.getLatestDialog()?.dismiss()
        owner.pause().stop().destroy(); shadowOf(Looper.getMainLooper()).idle()
        Locale.setDefault(previous)
    }
    private fun start(caps: Set<String> = commands, theme: MainUiTheme = MainUiTheme.light()): NativeSpeechSettingsView {
        return NativeSpeechSettingsView(owner.get(), host, NativeMainCapabilities(caps, true, true, false), theme) { page, id ->
            routes += page to id
        }.also { view = it; owner.get().setContentView(it); pump() }
    }
    private fun pump() { repeat(10) { host.drainWorker(); shadowOf(Looper.getMainLooper()).idle() } }
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun texts(v: View) = all(v).filterIsInstance<TextView>().map { it.text.toString() }
    private fun row(title: String) = all(view!!).filterIsInstance<MainSettingsRow>().first { it.contentDescription.toString().startsWith(title + ",") || it.contentDescription == title }
    private fun button(label: String) = all(view!!).filterIsInstance<Button>().single { it.text == label }
    private fun sheet() = (ShadowDialog.getLatestDialog() as NativeSheetDialog).also { shadowOf(Looper.getMainLooper()).idle() }
    private fun choose(index: Int = 0) { val d = sheet(); d.listView.performItemClick(d.listView.getChildAt(index), index, index.toLong()); pump() }

    @Test fun prototypeGroupsAndRowsUsePlainInsetCardsInExactP13Order() {
        val v = start()
        val groups = all(v).filterIsInstance<MainSettingsGroup>()
        assertEquals(listOf("Speech recognition engine", "Models and resources", "Capture and permissions", "Audio processing"),
            groups.take(4).map { (it.getChildAt(0) as TextView).text.toString() })
        val engineRows = all(groups[0]).filterIsInstance<MainSettingsRow>()
        assertEquals(2, engineRows.size) // No Apple-only provider on Android.
        assertTrue(engineRows[0].contentDescription.toString().startsWith("On-device speech,"))
        assertTrue(engineRows[1].contentDescription.toString().startsWith("Custom speech API,"))
        assertTrue(engineRows.all { all(it).none { child -> child is ImageView } })
        assertTrue(groups[0].rows.clipToOutline)
        val divider = groups[0].rows.getChildAt(1)
        val lp = divider.layoutParams as android.widget.LinearLayout.LayoutParams
        assertEquals(owner.get().dp(16), lp.marginStart); assertEquals(0, lp.marginEnd)
        assertEquals(owner.get().dp(16), engineRows[0].paddingStart)
        assertEquals(owner.get().dp(12), engineRows[0].paddingTop)
        assertTrue(host.mutationArguments.isEmpty())
        assertTrue(host.commands.none { it.contains("start_dictation") || it.contains("download") })
        assertNull(shadowOf(owner.get()).lastRequestedPermission)
    }
    @Test fun modelStatesAreRealAndCheckDoesNotClaimAnIntegrityValidationOrDownloadAnything() {
        val v = start()
        assertTrue(texts(v).contains("Local model download required"))
        host.modelInstalled = true; host.localActive = true
        button("Check model").performClick(); pump()
        assertTrue(texts(v).contains("SenseVoice · Local model ready"))
        assertTrue(row("On-device speech").isSelected)
        assertFalse(row("Custom speech API").isSelected)
        host.modelInstalled = false
        button("Check model").performClick(); pump()
        assertTrue(texts(v).contains("Selected model files are missing; download again"))
        host.modelPhase = "failed"
        button("Check model").performClick(); pump()
        assertTrue(texts(v).contains("Local model preparation failed; retry the download"))
        assertTrue(host.commands.none { it == "start_native_model_download" || it == "activate_native_model" })
    }
    @Test fun installedModelSheetSavesOnceAndReadbackConfirmsSelectionEvenAfterLostAck() {
        host.modelInstalled = true; host.failModelActivationAck = true
        start(); row("On-device speech").performClick()
        assertTrue(view!!.hasModal)
        assertEquals("SenseVoice", sheet().listView.adapter.getItem(0))
        choose()
        assertFalse(view!!.hasModal)
        assertEquals(1, host.commands.count { it == "activate_native_model" })
        assertTrue(row("On-device speech").isSelected)
        assertEquals(2, host.commands.count { it == "get_native_local_models" })
        row("On-device speech").performClick(); choose()
        assertEquals(1, host.commands.count { it == "activate_native_model" })
    }
    @Test fun emptyModelSheetOffersManagementWithoutFakingASenseVoiceInstallation() {
        start(); row("On-device speech").performClick()
        val d = sheet()
        assertTrue(texts(d.window!!.decorView).contains("No downloaded models. Download one first."))
        d.getButton(DialogInterface.BUTTON_POSITIVE).performClick()
        assertEquals(listOf(Page.LOCAL_MODELS to null), routes)
        assertFalse(host.commands.contains("activate_native_model"))
    }
    @Test fun providerSheetUsesPublicNamesAndOnePreferredMutationThenReloadsState() {
        host.modelInstalled = true; host.localActive = true
        start(); row("Custom speech API").performClick()
        val d = sheet()
        assertTrue(d.listView.adapter.getItem(0).toString().startsWith("Added channel ·"))
        choose()
        val request = host.requests.single { it.first == "reorder_channels" }.second
        assertEquals("asr", request.getString("kind"))
        assertEquals(listOf("channel1"), listOf(request.getJSONArray("ids").getString(0)))
        assertTrue(row("Custom speech API").isSelected)
        assertFalse(row("On-device speech").isSelected)
        assertTrue(host.commands.none { it == "set_credential" || it == "set_channel_enabled" })
    }
    @Test fun disabledProviderCannotBePromotedAndCancelNeverWrites() {
        host.channelEnabled = false
        start(); row("Custom speech API").performClick(); choose()
        assertFalse(host.commands.contains("reorder_channels"))
        row("Custom speech API").performClick()
        sheet().getButton(DialogInterface.BUTTON_NEGATIVE).performClick()
        assertFalse(view!!.hasModal); assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun permissionsRefreshInPlaceAndNavigationNeedsExplicitGesture() {
        val v = start()
        val mic = row("Microphone permission")
        assertTrue(mic.contentDescription.toString().contains("Grant access"))
        assertNull(shadowOf(owner.get()).nextStartedActivity)
        shadowOf(owner.get().application).grantPermissions(Manifest.permission.RECORD_AUDIO)
        v.refreshPlatformStatus()
        assertSame(mic, row("Microphone permission"))
        assertTrue(mic.contentDescription.toString().contains("Allowed"))
        mic.performClick()
        val intent = shadowOf(owner.get()).nextStartedActivity
        assertEquals(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, intent.action)
        assertEquals("package:${owner.get().packageName}", intent.data.toString())
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun captureMenuAndAudioSheetTruthfullyExposeAndroidLimitsWithoutFakeSwitches() {
        start(); row("Voice capture mode").performClick()
        assertEquals(1, sheet().listView.adapter.count)
        assertEquals("On demand", sheet().listView.adapter.getItem(0))
        choose(); row("Voice enhancement").performClick()
        assertTrue(texts(sheet().window!!.decorView).any { it.contains("does not expose audio processing settings") })
        assertTrue(all(sheet().window!!.decorView).none { it is NativeSwitch })
        assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun failedModelReadDoesNotKeepAStaleSelectableModelAndCanRetry() {
        host.modelInstalled = true; host.localActive = true
        val v = start(); host.failModelRead = true
        button("Check model").performClick(); pump()
        assertTrue(texts(v).contains("Could not read model status; retry"))
        assertFalse(row("On-device speech").isSelected)
        row("On-device speech").performClick()
        assertTrue(texts(sheet().window!!.decorView).contains("No downloaded models. Download one first."))
        sheet().dismiss(); host.failModelRead = false
        button("Check model").performClick(); pump()
        assertTrue(row("On-device speech").isSelected)
    }
    @Test fun multimodalPipelineCannotPretendToSwitchTheTraditionalEngine() {
        host.modelInstalled = true
        start(); button("Multimodal audio").performClick(); pump()
        row("On-device speech").performClick()
        assertFalse(view!!.hasModal)
        assertFalse(host.commands.contains("activate_native_model"))
        assertTrue(texts(owner.get().window.decorView).contains("Switch the pipeline to Transcribe + polish first"))
    }
    @Test fun unsupportedHostShowsReadOnlyStateWithoutIssuingUnsupportedCommands() {
        val v = start(setOf("list_channels"))
        assertTrue(texts(v).contains("This version only supports a read-only model catalog"))
        assertFalse(button("Check model").isEnabled)
        assertFalse(host.commands.contains("get_native_local_models"))
        row("On-device speech").performClick()
        assertFalse(host.commands.contains("activate_native_model"))
    }
    @Test @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun settingsPickerWrapsLongModelNamesWithoutClippingAndUsesATrailingCheck() {
        val name = "Zipformer Streaming bilingual (zh/en) — offline recognition model"
        val d = NativeSheetDialog.Builder(owner.get()).asSettingsPicker().setTitle("Choose model")
            .setSingleChoiceItems(arrayOf(name), 0) { _, _ -> }.show()
        shadowOf(Looper.getMainLooper()).idle()
        val list = d.listView
        list.measure(View.MeasureSpec.makeMeasureSpec(240, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.AT_MOST))
        list.layout(0, 0, 240, list.measuredHeight)
        val option = list.getChildAt(0)
        val label = all(option).filterIsInstance<TextView>().single()
        assertEquals(name, label.text.toString())
        assertTrue(label.lineCount > 1)
        assertTrue(option.measuredHeight >= label.measuredHeight + owner.get().dp(24))
        assertEquals(View.VISIBLE, all(option).filterIsInstance<ImageView>().single().visibility)
        assertEquals(NativeSheetDialog.Presentation.SETTINGS_PICKER, d.presentation)
        d.dismiss()
    }
    @Test fun closeDismissesOwnedSheetsAndLateResultsDoNotWriteOrReopenAnything() {
        start(); row("Custom speech API").performClick()
        val d = sheet(); assertTrue(d.isShowing)
        view!!.close(); assertFalse(d.isShowing)
        d.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); pump()
        assertTrue(routes.isEmpty()); assertTrue(host.mutationArguments.isEmpty())
    }
    @Test fun chineseCopyDarkThemeAndLargeTextRetainReadableRowsAndControls() {
        Locale.setDefault(Locale.SIMPLIFIED_CHINESE)
        val config = android.content.res.Configuration(owner.get().resources.configuration).apply { fontScale = 1.5f }
        @Suppress("DEPRECATION") owner.get().resources.updateConfiguration(config, owner.get().resources.displayMetrics)
        val v = start(theme = MainUiTheme.dark())
        assertTrue(texts(v).contains("语音识别引擎")); assertTrue(texts(v).contains("采集与权限"))
        val mode = row("语音采集方式")
        v.measure(View.MeasureSpec.makeMeasureSpec(320, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(2400, View.MeasureSpec.AT_MOST))
        v.layout(0, 0, 320, v.measuredHeight)
        assertTrue(mode.measuredHeight >= owner.get().dp(52))
        val labels = all(row("本地语音模型")).filterIsInstance<TextView>()
        assertEquals(MainUiTheme.dark().text, labels.first().currentTextColor)
        assertTrue(button("检查模型").measuredHeight >= owner.get().dp(48))
        assertTrue(all(v).filterIsInstance<TextView>().none { it.text.contains("Apple") })
    }
}
