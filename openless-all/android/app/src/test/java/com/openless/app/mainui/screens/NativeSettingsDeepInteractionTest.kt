package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.DialogInterface
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.util.Locale

/** Regression contracts traced to HTML renderers AND their bindings, not screenshots of L1/L2 only. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class, qualifiers = "w400dp-h800dp-mdpi")
class NativeSettingsDeepInteractionTest {
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun texts(v: View) = all(v).filterIsInstance<TextView>().map { it.text.toString() }
    private fun pump(host: UiFixtureGateway) { repeat(10) { host.drainWorker(); shadowOf(Looper.getMainLooper()).idle() } }
    private fun english(run: () -> Unit) { val old = Locale.getDefault(); try { Locale.setDefault(Locale.US); run() } finally { Locale.setDefault(old) } }
    @Test fun everyHtmlRootDestinationIsDistinctAndNoInventedAboutAggregatorIsRequired() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val routes = mutableListOf<NativeSettingsRoute>()
            val home = NativeSettingsHomeView(owner.get(), MainUiTheme.light(), routes::add)
            all(home).filterIsInstance<MainSettingsRow>().forEach { it.performClick() }
            assertEquals(listOf(Page.ACCOUNT, Page.CHANNELS, Page.KEYBOARD, Page.APPEARANCE, Page.HELP, Page.RELEASE_NOTES, Page.PRIVACY, Page.LICENSE, Page.DEVELOPER), routes.map { it.page })
            assertTrue(routes.all { it.parent == null })
        }
    }
    @Test fun audioIsAChildPageWithRealRevisionBoundControls() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway()
            val page = NativeAudioEnhancementView(owner.get(), host, MainUiTheme.light())
            owner.get().setContentView(page); pump(host)
            assertTrue(texts(page).containsAll(listOf("Voice enhancement", "Background noise reduction", "Volume leveling", "Echo / reverb reduction", "Restore defaults")))
            assertEquals(4, all(page).filterIsInstance<NativeSwitch>().size)
            assertTrue(all(page).filterIsInstance<NativeSwitch>().all { it.isEnabled })
            all(page).filterIsInstance<NativeSwitch>().single { it.text == "Voice enhancement" }.performClick(); pump(host)
            assertTrue(host.preferences.getBoolean("audioEnhancementEnabled"))
            assertEquals(1, host.mutationArguments.size)
            assertFalse(ShadowDialog.getLatestDialog()?.isShowing == true)
            page.close()
        }
    }
    @Test fun helpPrivacyReleaseAndLicenseStayInAppWithNoUnboundExternalNavigation() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            for (page in listOf(Page.HELP, Page.PRIVACY, Page.RELEASE_NOTES, Page.LICENSE)) {
                val view = NativePrototypeSettingsView(owner.get(), MainUiTheme.dark(), page, { fail("No prototype push handler on these rows") }, {})
                owner.get().setContentView(view)
                all(view).filterIsInstance<MainSettingsRow>().forEach { assertFalse(it.isClickable) }
                assertNull(shadowOf(owner.get()).nextStartedActivity)
                assertTrue(all(view).none { it is EditText })
            }
        }
    }
    @Test fun typingDictionaryJumpUsesTheRealDestinationWithoutOpeningAConfigDialog() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            var jumps = 0
            val page = NativePrototypeSettingsView(owner.get(), MainUiTheme.light(), Page.IME_SCHEMES, {}, { jumps++ })
            owner.get().setContentView(page)
            all(page).filterIsInstance<MainSettingsRow>().single { it.contentDescription == "Manage personal dictionary" }.performClick()
            assertEquals(1, jumps)
            assertFalse(ShadowDialog.getLatestDialog()?.isShowing == true)
        }
    }
    @Test fun typingDefaultLayoutWritesTheActualImePreferenceAndNoCloudCalls() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val page = NativePrototypeSettingsView(owner.get(), MainUiTheme.light(), Page.IME_SCHEMES, {}, {})
            owner.get().setContentView(page)
            all(page).filterIsInstance<MainSettingsRow>().single { it.contentDescription.toString().startsWith("Default typing layout") }.performClick()
            val picker = ShadowDialog.getLatestDialog() as NativeSheetDialog
            picker.listView.performItemClick(picker.listView.adapter.getView(1, null, picker.listView), 1, 1)
            assertEquals("english", owner.get().getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE).getString("latin_input_mode", null))
        }
    }
    @Test fun settingsFormHasBottomEdgeGeometryHeaderActionsAndCancelNeverSubmits() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            var writes = 0
            val sheet = NativeSheetDialog.Builder(owner.get(), MainUiTheme.light()).asSettingsForm(true).setTitle("Configure provider")
                .setNegativeButton("Close", null).setPositiveButton("Done") { _, _ -> writes++ }.show()
            assertEquals(NativeSheetDialog.Presentation.SETTINGS_FORM, sheet.presentation)
            assertEquals(Gravity.BOTTOM, sheet.window!!.attributes.gravity)
            assertEquals(.28f, sheet.window!!.attributes.dimAmount, .001f)
            assertEquals("×", sheet.getButton(DialogInterface.BUTTON_NEGATIVE).text.toString())
            assertEquals("✓", sheet.getButton(DialogInterface.BUTTON_POSITIVE).text.toString())
            assertEquals(44, sheet.getButton(DialogInterface.BUTTON_POSITIVE).layoutParams.width)
            sheet.onBackPressed()
            assertFalse(sheet.isShowing); assertEquals(0, writes)
        }
    }
    @Test fun darkSettingsFormUsesThePrototypeScrimAndRemainsScrollable() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val sheet = NativeSheetDialog.Builder(owner.get(), MainUiTheme.dark()).asSettingsForm().setTitle("Password")
                .setView(MainUiViews.column(owner.get()).apply { repeat(30) { addView(MainUiViews.text(owner.get(), "Long field $it", 20f, MainUiTheme.dark().text)) } })
                .setNegativeButton("Close", null).show()
            assertEquals(.44f, sheet.window!!.attributes.dimAmount, .001f)
            assertTrue(all(sheet.window!!.decorView).any { it is android.widget.ScrollView })
            sheet.dismiss()
        }
    }
    @Test fun providerFormCancelClearsSecretsAndDoesNotWriteAnyCredentials() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway().apply { batchAPorts = true }
            val caps = NativeMainCapabilities(setOf("list_channels", "list_provider_descriptors", "get_native_channel_fields", "set_credential"), true, false, false)
            val form = NativeChannelEditorView(owner.get(), host, caps, "asr", "channel1", MainUiTheme.light()) {}
            owner.get().setContentView(form); pump(host)
            val key = all(form).filterIsInstance<EditText>().single { it.contentDescription == "API Key" }
            assertFalse(key.isSaveEnabled); assertTrue(key.text.isEmpty())
            key.setText("test-only-secret"); form.close()
            assertTrue(key.text.isEmpty()); assertTrue(host.mutationArguments.isEmpty())
        }
    }
    @Test fun addingProviderUsesTallSheetAndNestedPickerDoesNotDestroyItsDraft() = english {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val host = UiFixtureGateway().apply { settingsSupported = true; batchAPorts = true }
            val caps = NativeMainCapabilities(setOf("list_channels", "list_provider_descriptors", "get_native_channel_fields", "get_settings_snapshot", "get_native_omni_status", "create_channel", "set_credential"), true, false, false)
            val view = NativeSpeechSettingsView(owner.get(), host, caps, MainUiTheme.light(), true) { _, _ -> }
            owner.get().setContentView(view); pump(host)
            view.editProvider("asr", null); pump(host)
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            assertEquals(NativeSheetDialog.Presentation.SETTINGS_FORM, sheet.presentation)
            assertTrue(texts(sheet.window!!.decorView).contains("Add speech recognition provider"))
            assertTrue(all(sheet.window!!.decorView).filterIsInstance<Button>().none { it.text == "Save configuration" })
            val form = all(sheet.window!!.decorView).filterIsInstance<NativeChannelEditorView>().single()
            val key = all(form).filterIsInstance<EditText>().single { it.contentDescription == "API Key" }
            key.setText("draft-only-secret")
            all(form).single { it.contentDescription == "Choose provider" }.performClick()
            val menu = org.robolectric.util.ReflectionHelpers.getField<NativeSettingsMenu>(form, "menu")
            assertTrue(menu.isShowing); assertTrue(sheet.isShowing)
            menu.dismiss()
            assertTrue(sheet.isShowing); assertEquals("draft-only-secret", key.text.toString())
            sheet.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); pump(host)
            assertTrue(key.text.isEmpty())
            assertFalse(view.hasModal); assertTrue(host.mutationArguments.isEmpty())
            view.close()
        }
    }
    @Test fun explicitAncestrySurvivesAllRealL2ToL3ReturnPaths() {
        for ((parent, child) in listOf(Page.CHANNELS to Page.AUDIO_ENHANCEMENT, Page.CHANNELS to Page.DEVELOPER, Page.TRANSLATION to Page.DEVELOPER, Page.INSTALLATION to Page.INPUT, Page.INPUT to Page.SHIZUKU)) {
            val source = NativeSettingsRoute(parent)
            assertEquals(source, source.child(child).parent)
        }
    }
}
