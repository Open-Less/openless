package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.DialogInterface
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.TextView
import com.openless.app.mainui.components.*
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowDialog
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class, qualifiers = "w400dp-h800dp-mdpi")
class NativeAppearanceDeveloperAcceptanceTest {
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun pump(host: UiFixtureGateway) { repeat(12) { host.drainWorker(); shadowOf(Looper.getMainLooper()).idle() } }
    private fun locale(locale: Locale, run: () -> Unit) { val old = Locale.getDefault(); try { Locale.setDefault(locale); run() } finally { Locale.setDefault(old) } }
    private val caps = NativeMainCapabilities(setOf("list_channels", "list_provider_descriptors", "get_native_channel_fields", "get_settings_snapshot", "get_native_omni_status", "create_channel", "set_credential", "update_setting_fields"), true, false, false)
    @Test fun emptyModelListOffersAddAndKeepsUnreadyActiveProviderVisible() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway().apply { channelsOverride = JSONArray(); configuredOmni = JSONArray() }
            val page = NativeDeveloperModelsView(owner.get(), host, caps, MainUiTheme.light()) { _, _ -> }
            owner.get().setContentView(page); pump(host)
            assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString().startsWith("No model channels configured.") })
            assertFalse("Incomplete saved channels must remain editable after a partial save", host.requests.single { it.first == "list_channels" && it.second.getString("kind") == "llm" }.second.getBoolean("configuredOnly"))
            assertTrue(all(page).filterIsInstance<TextView>().any { it.text == "+ Add provider" })
            assertFalse(all(page).filterIsInstance<TextView>().any { it.text == "Test channel" })
            assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString().startsWith("The active channel is not ready.") })
            page.close()
        }
    }
    @Test fun channelTestsShowLocalizedSuccessFailureAndRecoverFromTransportErrors() {
        val languages = listOf(
            Triple(Locale.US, "Test channel", "Test succeeded: channel is reachable"),
            Triple(Locale.SIMPLIFIED_CHINESE, "测试渠道", "测试成功：渠道连接正常"),
            Triple(Locale.JAPANESE, "チャンネルをテスト", "テスト成功：チャンネルに接続できました"))
        for ((language, button, success) in languages) locale(language) {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                val host = UiFixtureGateway()
                val page = NativeDeveloperModelsView(owner.get(), host, caps.copy(commands = caps.commands + "validate_native_channel"), MainUiTheme.light()) { _, _ -> }
                owner.get().setContentView(page); pump(host)
                val test = all(page).filterIsInstance<NativeGlyphButton>().last {
                    it.contentDescription.toString().startsWith(button) && it.contentDescription.toString().contains("Added channel")
                }
                fun runTest() { test.performClick(); pump(host) }
                assertTrue(host.requests.none { it.first == "validate_native_channel" })
                runTest()
                assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString().endsWith(success) })
                val inline = all(page).filterIsInstance<TextView>().single { it.text.toString().endsWith(success) }
                assertEquals(View.ACCESSIBILITY_LIVE_REGION_POLITE, inline.accessibilityLiveRegion)
                assertEquals(View.VISIBLE, inline.visibility)
                val group = test.parent.parent as ViewGroup
                assertTrue(group.indexOfChild(inline) > group.indexOfChild(test.parent as View))
                assertEquals("channel1", host.requests.last { it.first == "validate_native_channel" }.second.getString("id"))
                host.channelTestOk = false; runTest()
                val failure = all(page).filterIsInstance<TextView>().map { it.text.toString() }.single { it.startsWith("Added channel · ") }
                assertFalse(failure.endsWith(success)); assertFalse(page.busy)
                host.failChannelTest = true; runTest()
                assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString() == failure })
                host.failChannelTest = false; host.channelTestOk = true; runTest()
                assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString().endsWith(success) })
                page.close()
            }
        }
    }
    @Test fun channelActionsShareOneHorizontalRowInTestToggleEditDeleteOrder() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway()
            val page = NativeDeveloperModelsView(owner.get(), host,
                caps.copy(commands = caps.commands + setOf("validate_native_channel", "set_channel_enabled")), MainUiTheme.light()) { _, _ -> }
            pump(host)
            val rows = all(page).filterIsInstance<NativeGlyphButton>().filter {
                it.contentDescription == "Configure Added channel"
            }.map { it.parent as android.widget.LinearLayout }
            assertEquals(2, rows.size) // cloud ASR and text model channels
            rows.forEach { row ->
                assertEquals(android.widget.LinearLayout.HORIZONTAL, row.orientation)
                val buttons = all(row).filterIsInstance<NativeGlyphButton>()
                assertEquals(listOf("Test channel, Added channel", "Disable channel (keep configuration), Added channel",
                    "Configure Added channel", "Delete Added channel"), buttons.map { it.contentDescription.toString() })
                assertTrue(buttons.all { it.visibility == View.VISIBLE && it.parent === row })
                assertTrue(buttons.all { it.layoutParams.width == owner.get().dp(44) && it.layoutParams.height == owner.get().dp(44) })
            }
            assertFalse(all(page).filterIsInstance<MainSettingsRow>().any {
                it.contentDescription.toString().startsWith("Test channel") || it.contentDescription.toString().startsWith("Disable channel")
            })
            page.close()
        }
    }
    @Test fun multimodalPipelineHidesTextModelsAndTraditionalRestoresTheSameGroup() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway().apply {
                preferences.put("pipelineMode", "traditional").put("multimodalPipelineEnabled", false)
            }
            val page = NativeDeveloperModelsView(owner.get(), host, caps, MainUiTheme.light()) { _, _ -> }
            owner.get().setContentView(page); pump(host)
            val language = all(page).filterIsInstance<MainSettingsGroup>().single { group ->
                all(group).filterIsInstance<TextView>().any { it.text == "Text processing" }
            }
            val selector = all(page).filterIsInstance<NativeSegmentedControl>().single()
            val listReads = host.requests.count { it.first == "list_channels" }
            fun select(label: String) {
                all(selector).filterIsInstance<android.widget.Button>().single { it.text == label }.performClick()
                pump(host)
            }
            assertEquals(View.VISIBLE, language.visibility)
            select("Multimodal model")
            assertEquals(View.GONE, language.visibility)
            select("Traditional")
            assertEquals(View.VISIBLE, language.visibility)
            assertEquals(listReads, host.requests.count { it.first == "list_channels" })
            select("Multimodal model")
            page.close()
            val reopened = NativeDeveloperModelsView(owner.get(), host, caps, MainUiTheme.light()) { _, _ -> }
            pump(host)
            assertEquals(View.GONE, all(reopened).filterIsInstance<MainSettingsGroup>().single { group ->
                all(group).filterIsInstance<TextView>().any { it.text == "Text processing" }
            }.visibility)
            reopened.close()
        }
    }
    @Test fun disablingLanguageChannelKeepsConfigurationAndDoesNotDeleteOrPrefer() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway()
            val page = NativeDeveloperModelsView(owner.get(), host, caps.copy(commands = caps.commands + "set_channel_enabled"), MainUiTheme.light()) { _, _ -> }
            pump(host)
            all(page).filterIsInstance<NativeGlyphButton>().last { it.contentDescription.toString().startsWith("Disable channel (keep configuration)") }.performClick()
            pump(host)
            val request = host.requests.single { it.first == "set_channel_enabled" }.second
            assertEquals("llm", request.getString("kind")); assertFalse(request.getBoolean("enabled"))
            assertTrue(host.requests.none { it.first in setOf("delete_channel", "reorder_channels", "remove_credential") })
            assertTrue(all(page).filterIsInstance<NativeGlyphButton>().any { it.visibility == View.VISIBLE && it.contentDescription.toString().startsWith("Enable channel") })
            page.close()
        }
    }
    @Test fun cloudAsrCanDisableAndEnableWithoutDeletingConfiguration() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway()
            val page = NativeDeveloperModelsView(owner.get(), host, caps.copy(commands = caps.commands + "set_channel_enabled"), MainUiTheme.light()) { _, _ -> }
            pump(host)
            fun click(title: String) {
                all(page).filterIsInstance<NativeGlyphButton>().first { it.contentDescription.toString().startsWith(title) }.performClick()
                pump(host)
            }
            click("Disable channel (keep configuration)")
            val disable = host.requests.single { it.first == "set_channel_enabled" }.second
            assertEquals("asr", disable.getString("kind")); assertEquals("channel1", disable.getString("id"))
            assertFalse(disable.getBoolean("enabled")); assertEquals(3, disable.length())
            click("Enable channel")
            val enable = host.requests.last { it.first == "set_channel_enabled" }.second
            assertEquals("asr", enable.getString("kind")); assertEquals("channel1", enable.getString("id"))
            assertTrue(enable.getBoolean("enabled")); assertEquals(3, enable.length())
            assertTrue(host.requests.none { it.first in setOf("delete_channel", "reorder_channels", "remove_credential", "set_credential") })
            page.close()
        }
    }
    @Test fun localAndLoginBoundChannelsNeverOfferEnableDisable() = locale(Locale.US) {
        for (provider in listOf("sherpa-onnx-local", "sherpa-onnx", "apple-speech", "chatgpt_siwc", "codex_oauth")) {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                val host = UiFixtureGateway().apply {
                    channelsOverride = JSONArray().put(JSONObject().put("id", "protected").put("name", "Protected").put("providerType", provider).put("enabled", true))
                }
                val page = NativeDeveloperModelsView(owner.get(), host, caps.copy(commands = caps.commands + "set_channel_enabled"), MainUiTheme.light()) { _, _ -> }
                pump(host)
                assertFalse(provider, all(page).filterIsInstance<NativeGlyphButton>().any {
                    it.visibility == View.VISIBLE && (it.contentDescription.toString().startsWith("Disable channel") || it.contentDescription.toString().startsWith("Enable channel"))
                })
                assertTrue(host.requests.none { it.first == "set_channel_enabled" })
                page.close()
            }
        }
    }
    @Test fun cloudAsrHasARealValidationAction() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway()
            val page = NativeDeveloperModelsView(owner.get(), host, caps.copy(commands = caps.commands + "validate_native_channel"), MainUiTheme.light()) { _, _ -> }
            pump(host)
            all(page).filterIsInstance<NativeGlyphButton>().first { it.contentDescription.toString().startsWith("Test channel") }.performClick()
            pump(host)
            val request = host.requests.single { it.first == "validate_native_channel" }.second
            assertEquals("asr", request.getString("kind")); assertEquals("channel1", request.getString("id"))
            page.close()
        }
    }
    @Test fun unreadyActiveIdentityIsMarkedInsteadOfTheFirstVisibleChannel() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway().apply {
                activeChannelId = "second"; activeChannelReady = false
                channelsOverride = JSONArray().put(JSONObject().put("id", "first").put("name", "Ready first").put("providerType", "openai").put("enabled", true))
                    .put(JSONObject().put("id", "second").put("name", "Actual active").put("providerType", "openai").put("enabled", true))
            }
            val page = NativeDeveloperModelsView(owner.get(), host, caps, MainUiTheme.light()) { _, _ -> }
            pump(host)
            assertFalse(all(page).any { it.isSelected && it.contentDescription?.toString()?.startsWith("Ready first") == true })
            assertEquals(2, all(page).count { it.isSelected && it.contentDescription?.toString()?.startsWith("Actual active") == true })
            assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString().startsWith("The active channel is not ready.") })
            page.close()
        }
    }
    @Test fun lastChannelCanBeDeletedOnlyAfterConfirmationAndPersistedTestsAreDisplayed() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host=UiFixtureGateway().apply {
                channelsOverride=JSONArray().put(JSONObject().put("id","channel1").put("name","Only model").put("providerType","openai").put("enabled",true).put("lastTest",JSONObject().put("ok",false)))
            }
            val page=NativeDeveloperModelsView(owner.get(),host,caps.copy(commands=caps.commands+setOf("delete_channel","validate_native_channel")),MainUiTheme.light()){_,_->}
            owner.get().setContentView(page);pump(host)
            assertTrue(all(page).filterIsInstance<TextView>().any{it.text.toString().endsWith("Last test failed; test again")})
            val remove=all(page).last{it.contentDescription=="Delete Only model"}
            remove.performClick();assertTrue(host.requests.none{it.first=="delete_channel"})
            val sheet=ShadowDialog.getLatestDialog() as NativeSheetDialog
            sheet.getButton(DialogInterface.BUTTON_NEGATIVE).performClick();pump(host)
            assertTrue(host.requests.none{it.first=="delete_channel"})
            remove.performClick();(ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick();pump(host)
            assertEquals("channel1",host.requests.single{it.first=="delete_channel"}.second.getString("id"))
            page.close()
        }
    }
    @Test fun selectedAccentNameIsLocalizedAndCanvasIsAnIndependentCard() {
        for ((language, expected) in listOf(Locale.SIMPLIFIED_CHINESE to "靛紫", Locale.US to "Indigo", Locale.JAPANESE to "インディゴ")) locale(language) {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                val activity = owner.get()
                activity.getSharedPreferences("openless_main_appearance", Context.MODE_PRIVATE).edit().putString("accent", "#5856D6").commit()
                val host = UiFixtureGateway()
                val page = NativeAppearanceSettingsView(activity, host, caps, MainUiTheme.light()) {}
                pump(host)
                assertTrue(all(page).filterIsInstance<TextView>().any { it.text == expected })
                val palette = all(page).single { it.tag == "appearance-accent-palette" } as ViewGroup
                assertEquals(5, palette.childCount)
                assertEquals(1, (0 until palette.childCount).count { palette.getChildAt(it).isSelected })
                val selected = (0 until palette.childCount).map { palette.getChildAt(it) }.single { it.isSelected }
                assertEquals(expected, selected.contentDescription)
                val colors = all(page).filterIsInstance<MainSettingsGroup>().single { all(it).contains(palette) }
                assertEquals(3, colors.childCount) // heading, accent card, independent canvas card
                assertEquals(activity.dp(8), (colors.getChildAt(2).layoutParams as android.widget.LinearLayout.LayoutParams).topMargin)
                page.close()
            }
        }
    }
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Test fun accentSelectionRendersSurfaceGapAndColorOuterRing() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val color = Color.rgb(88, 86, 214)
            val drawable = NativeAccentSwatchDrawable(owner.get(), color, Color.WHITE, true)
            drawable.setBounds(0, 0, 48, 48)
            val bitmap = Bitmap.createBitmap(48, 48, Bitmap.Config.ARGB_8888)
            drawable.draw(Canvas(bitmap))
            assertEquals(color, bitmap.getPixel(24, 24))
            assertEquals(Color.WHITE, bitmap.getPixel(43, 24))
            assertEquals(color, bitmap.getPixel(45, 24))
            bitmap.recycle()
        }
    }
    @Test fun localLanguageModelUsesReachableEndpointRequiredModelAndOptionalKey() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway().apply {
                providerCatalogOverride = JSONArray().put(JSONObject().put("providerType", "lmstudio").put("labelKey", "lmstudio")
                    .put("authRequirement", "endpoint_model_optional_api_key").put("defaultEndpoint", "http://localhost:1234/v1"))
            }
            var saved = false
            val form = NativeChannelEditorView(owner.get(), host, caps, "llm", null, MainUiTheme.light()) { saved = true }
            owner.get().setContentView(form); pump(host)
            val fields = all(form).filterIsInstance<EditText>()
            fun field(label: String) = fields.single { it.contentDescription == label }
            assertTrue(all(form).filterIsInstance<TextView>().any { it.text.contains("localhost means this phone") })
            field("Base URL").setText("http://192.168.1.10:1234/v1")
            form.save(); pump(host)
            assertFalse(saved); assertTrue(host.mutationArguments.isEmpty())
            field("Model name").setText("qwen3-8b")
            assertTrue(field("API Key").text.isEmpty())
            form.save(); pump(host)
            assertTrue(saved)
            assertEquals("lmstudio", host.requests.single { it.first == "create_channel" }.second.getString("providerType"))
            assertEquals(setOf("ark.endpoint", "ark.model_id"), host.mutationArguments.map { it.getString("account") }.toSet())
            assertTrue(host.requests.none { it.first == "validate_native_channel" })
            form.close()
        }
    }
    @Test fun nativeAsrAuthDoesNotInventRequiredEndpointOrModelFields() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway().apply {
                providerCatalogOverride = JSONArray().put(JSONObject().put("providerType", "volcengine").put("labelKey", "volcengine")
                    .put("authRequirement", "volcengine"))
            }
            var saved = false
            val form = NativeChannelEditorView(owner.get(), host, caps, "asr", null, MainUiTheme.light()) { saved = true }
            owner.get().setContentView(form); pump(host)
            val fields = all(form).filterIsInstance<EditText>()
            assertEquals(2, fields.size)
            assertTrue(fields.none { it.contentDescription == "Base URL" || it.contentDescription == "Model name" })
            fields.forEach { it.setText("fixture-secret") }
            form.save(); pump(host)
            assertTrue(saved)
            assertEquals(setOf("volcengine.app_key", "volcengine.access_key"), host.mutationArguments.map { it.getString("account") }.toSet())
            form.close()
        }
    }
    @Test fun optionalKeyPolicyKeepsVendorDefaultsAndPresetsProtected() {
        val provider = NativeProviderDescriptor("ark", "ark", "api_key_unless_custom_endpoint", "https://api.vendor.test/v1",
            endpointPresets = listOf("https://region.vendor.test/v1"))
        assertFalse(NativeScreenData.optionalProviderKey(provider, "https://api.vendor.test/v1/chat/completions/"))
        assertFalse(NativeScreenData.optionalProviderKey(provider, "https://region.vendor.test/v1"))
        assertFalse(NativeScreenData.optionalProviderKey(provider, "https://REGION.vendor.test:443/v1/models"))
        assertFalse(NativeScreenData.optionalProviderKey(provider.copy(endpointPresets = listOf("https://region.vendor.test/v3")), "https://region.vendor.test/v3/chat/completions"))
        assertFalse(NativeScreenData.optionalProviderKey(provider, ""))
        assertTrue(NativeScreenData.optionalProviderKey(provider, "http://192.168.1.10:1234/v1"))
        assertFalse(NativeScreenData.optionalProviderKey(provider.copy(authRequirement = "api_key"), "http://192.168.1.10:1234/v1"))
    }
    @Test fun developerShowsCoreStrategyWithoutFakeStreamingSwitchAndCancelNeverCreatesAChannel() = locale(Locale.US) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway()
            val page = NativeDeveloperModelsView(owner.get(), host, caps, MainUiTheme.light()) { _, _ -> }
            owner.get().setContentView(page); pump(host)
            assertEquals(1, all(page).filterIsInstance<NativeSwitch>().size) // real Core polish strategy, not a fake pipeline switch
            page.editProvider("llm", null); pump(host)
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            val form = all(sheet.window!!.decorView).filterIsInstance<NativeChannelEditorView>().single()
            assertTrue(all(form).none { it is NativeSwitch })
            sheet.getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); pump(host)
            assertFalse(page.hasModal)
            assertTrue(host.requests.none { it.first == "create_channel" || it.first == "set_credential" })
            page.close()
        }
    }
}
