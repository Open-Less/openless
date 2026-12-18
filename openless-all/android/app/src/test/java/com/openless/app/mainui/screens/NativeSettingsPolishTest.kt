package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.GradientDrawable
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import com.openless.app.mainui.components.*
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class, qualifiers = "w320dp-h800dp-mdpi")
class NativeSettingsPolishTest {
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun pump(host: UiFixtureGateway) { repeat(10) { host.drainWorker(); shadowOf(Looper.getMainLooper()).idle() } }
    private fun english(run: () -> Unit) { val old = Locale.getDefault(); try { Locale.setDefault(Locale.US); run() } finally { Locale.setDefault(old) } }
    private fun toggle(page: View, label: String) = all(page).filterIsInstance<NativeSwitch>().single { it.text == label }
    @Test fun allFourAudioControlsSaveCorePointersAndSurviveReopening() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway()
            val page = NativeAudioEnhancementView(owner.get(), host, MainUiTheme.light())
            owner.get().setContentView(page); pump(host)
            for (label in listOf("Voice enhancement", "Background noise reduction", "Volume leveling", "Dereverberation")) {
                touchControl(toggle(page, label))
                assertTrue(all(page).filterIsInstance<NativeSwitch>().none { it.isEnabled })
                pump(host)
            }
            assertTrue(host.preferences.getBoolean("audioEnhancementEnabled"))
            val dsp = host.preferences.getJSONObject("audioDsp")
            assertEquals("off", dsp.getString("noiseReduction")); assertFalse(dsp.getBoolean("agcEnabled")); assertEquals(35, dsp.getInt("dereverbLevel"))
            assertEquals(listOf(7L, 8L, 9L, 10L), host.mutationArguments.map { it.getLong("expectedRevision") })
            page.close()
            val reopened = NativeAudioEnhancementView(owner.get(), host, MainUiTheme.light()); pump(host)
            assertTrue(toggle(reopened, "Voice enhancement").isChecked)
            assertFalse(toggle(reopened, "Background noise reduction").isChecked)
            assertFalse(toggle(reopened, "Volume leveling").isChecked)
            assertTrue(toggle(reopened, "Dereverberation").isChecked)
            all(reopened).filterIsInstance<MainSettingsRow>().single().performClick(); pump(host)
            assertFalse(host.preferences.getBoolean("audioEnhancementEnabled")); assertEquals(0, dsp.getInt("dereverbLevel"))
            assertEquals("rnnoise", dsp.getString("noiseReduction")); assertTrue(dsp.getBoolean("agcEnabled"))
            // Footer is not duplicated after saves.
            assertEquals(1, all(reopened).filterIsInstance<TextView>().count { it.text.startsWith("Applies to the next recording.") })
            reopened.close()
        }
    }
    @Test fun ambiguousAudioReceiptDisablesFurtherWritesAndReopenReadsActualState() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway().apply { failSettingMutation = true }
            val page = NativeAudioEnhancementView(owner.get(), host, MainUiTheme.light()); pump(host)
            toggle(page, "Voice enhancement").performClick(); pump(host)
            assertEquals(1, host.mutationArguments.size)
            assertTrue(all(page).filterIsInstance<NativeSwitch>().none { it.isEnabled })
            all(page).filterIsInstance<MainSettingsRow>().single().performClick(); pump(host)
            assertEquals(1, host.mutationArguments.size)
            page.close()
            val reopened = NativeAudioEnhancementView(owner.get(), host, MainUiTheme.light()); pump(host)
            assertTrue(toggle(reopened, "Voice enhancement").isChecked); reopened.close()
        }
    }
    @Test fun leavingAudioPageBeforeReadOrWriteReceiptCannotRepopulateIt() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway()
            val page = NativeAudioEnhancementView(owner.get(), host, MainUiTheme.light())
            page.close(); pump(host)
            assertTrue(all(page).filterIsInstance<NativeSwitch>().isEmpty())
            assertTrue(host.mutationArguments.isEmpty())
        }
    }
    private fun appearance(activity: Activity, host: UiFixtureGateway) = NativeAppearanceSettingsView(activity, host,
        NativeMainCapabilities(setOf("get_settings_snapshot", "update_setting_fields"), true, false, false), MainUiTheme.light(), {})
    @Test fun languageRowOpensThreeChoiceSheetAndCancelDoesNotChangeLocale() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway(); val page = appearance(owner.get(), host)
            owner.get().setContentView(page); pump(host)
            all(page).filterIsInstance<MainSettingsRow>().single { it.contentDescription.toString().startsWith("Interface language") }.performClick()
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            assertTrue(sheet.isShowing); assertEquals(NativeSheetDialog.Presentation.SETTINGS_PICKER, sheet.presentation)
            assertEquals(listOf("简体中文", "English", "日本語"), (0 until sheet.listView.adapter.count).map { sheet.listView.adapter.getItem(it).toString() })
            sheet.dismiss()
            assertNull(owner.get().getSharedPreferences("openless_main_appearance", Context.MODE_PRIVATE).getString("locale", null))
            assertEquals("en", Locale.getDefault().language); page.close()
        }
    }
    @Test fun japaneseChoicePersistsOnlyAfterExplicitSelection() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = UiFixtureGateway(); val page = appearance(owner.get(), host); pump(host)
            all(page).filterIsInstance<MainSettingsRow>().single { it.contentDescription.toString().startsWith("Interface language") }.performClick()
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            sheet.listView.performItemClick(sheet.listView.adapter.getView(2, null, sheet.listView), 2, 2)
            assertEquals("ja", owner.get().getSharedPreferences("openless_main_appearance", Context.MODE_PRIVATE).getString("locale", null))
            assertFalse(sheet.isShowing); assertTrue(host.mutationArguments.isEmpty()); page.close()
        }
    }
    @Test fun accentLabelAndSwatchesNeverOverlapAtTwoHundredPercentFontScale() = english {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity = owner.get()
            val config = Configuration(activity.resources.configuration).apply { fontScale = 2f }
            @Suppress("DEPRECATION") activity.resources.updateConfiguration(config, activity.resources.displayMetrics)
            val host = UiFixtureGateway(); val page = appearance(activity, host); pump(host)
            page.measure(View.MeasureSpec.makeMeasureSpec(288, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
            page.layout(0, 0, 288, page.measuredHeight)
            val label = all(page).filterIsInstance<TextView>().single { it.text == "Accent color" }
            val palette = all(page).single { it.tag == "appearance-accent-palette" } as ViewGroup
            fun bounds(view: View) = android.graphics.Rect().also { view.getDrawingRect(it); page.offsetDescendantRectToMyCoords(view, it) }
            assertTrue(bounds(label).bottom <= bounds(palette).top)
            assertEquals(5, palette.childCount)
            for (i in 0 until palette.childCount) {
                val swatch = palette.getChildAt(i)
                assertTrue(swatch.height >= activity.dp(48)); assertTrue(swatch.bottom <= palette.height)
                assertTrue(swatch.left >= 0 && swatch.right <= palette.width)
            }
            page.close()
        }
    }
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun skyActuallyRendersGradientAndTracksAccentWhilePlainStaysFlat() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get(); val prefs = context.getSharedPreferences("openless_main_appearance", Context.MODE_PRIVATE)
            fun pixels(): List<Int> {
                val drawable = MainUiTheme.appearance(context, "light").canvasDrawable(context)
                drawable.setBounds(0, 0, 320, 640)
                val bitmap = Bitmap.createBitmap(320, 640, Bitmap.Config.ARGB_8888); drawable.draw(Canvas(bitmap))
                return listOf(bitmap.getPixel(0, 0), bitmap.getPixel(160, 320), bitmap.getPixel(319, 639)).also { bitmap.recycle() }
            }
            prefs.edit().putString("canvas", "sky").putString("accent", "#2B5EED").commit()
            assertTrue(MainUiTheme.appearance(context, "light").canvasDrawable(context) is GradientDrawable)
            val blue = pixels(); assertTrue(blue.distinct().size > 1)
            prefs.edit().putString("accent", "#10B981").commit(); assertNotEquals(blue, pixels())
            prefs.edit().putString("canvas", "plain").commit(); assertEquals(1, pixels().distinct().size)
        }
    }
    @Test fun japaneseCopyIncludesNavigationAudioSafetyAndDynamicValues() {
        val old = Locale.getDefault()
        try {
            Locale.setDefault(Locale.JAPANESE)
            val copy = MainUiCopy()
            assertEquals("キーボード設定", copy.text("键盘设置", "Keyboard settings"))
            assertEquals("音声強化", copy.text("语音增强", "Voice enhancement"))
            assertEquals("30日", NativeSettingsCopy(copy).retention(30))
            assertEquals("8件を選択", copy.text("已选8项", "8 selected"))
            assertEquals("保存を確認できませんでした。画面を開き直して確認してください。自動再試行はしません。", copy.text("", "Save not confirmed. Reopen to check; no automatic retry."))
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                val home = NativeSettingsHomeView(owner.get(), MainUiTheme.light(), {})
                home.filter("キーボード")
                assertEquals(2, all(home).filterIsInstance<MainSettingsRow>().count { it.visibility == View.VISIBLE })
                assertTrue(all(home).filterIsInstance<TextView>().any { it.text == "キーボード設定" })
            }
        } finally { Locale.setDefault(old) }
    }
}
