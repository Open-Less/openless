package com.openless.app

import android.app.Activity
import android.view.View
import android.widget.Button
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
class ImeRequestedFixesTest {
    @Test fun predictionCrossDismissesWithoutExpandingAndNormalCandidatesStillExpand() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            var dismissed=0
            val strip=ImeCandidateStrip(c,ImePalette.resolve(false),false)
            c.setContentView(strip)
            strip.submit(listOf(ImeCandidateStrip.Item("世界",{})),null,"",displayFrame=true)
            strip.setPredictionDismiss { dismissed++ }
            val action=strip.findViewWithTag<View>("ime-cand-expand")
            assertEquals("关闭联想",action.contentDescription)
            action.performClick()
            assertEquals(1,dismissed)
            assertEquals(View.GONE,strip.expandedView.visibility)
            strip.setPredictionDismiss(null)
            action.performClick()
            assertEquals(View.VISIBLE,strip.expandedView.visibility)
        }
    }
    @Test fun translationSendIsEnabledForSourceEvenWithoutAnExistingPreview() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();var sends=0
            // 英文 UI locale：目标语言名以英文显示（en -> English，zh -> Chinese）。
            setUiLocale(c.resources, java.util.Locale.US)
            val editor=ImeToolEditor(c,ImePalette.resolve(false),false,{}, {}, {sends++}, {}, {}, {})
            c.setContentView(editor)
            editor.render(ImeStudioState("你好","zh","en",null,"",emptyList(),"","","",false,false),false)
            assertEquals("English", editor.findViewWithTag<Button>("ime-tool-target-language").text.toString())
            assertEquals("English", imeLocalizedLanguageName(c.resources, "en_US"))
            assertEquals("Chinese", imeLocalizedLanguageName(c.resources, "zh-CN"))
            val send=editor.findViewWithTag<Button>("ime-tool-send")
            assertTrue(send.isEnabled)
            send.performClick()
            assertEquals(1,sends)
            // 中文 UI locale：目标语言名以中文显示（zh -> 中文，en -> 英语，
            // 注意是「英语」而非英文 locale 下的专名「English」）。
            setUiLocale(c.resources, java.util.Locale.SIMPLIFIED_CHINESE)
            editor.render(ImeStudioState("你好","en","zh",null,"",emptyList(),"","","",false,false),false)
            assertEquals("中文", editor.findViewWithTag<Button>("ime-tool-target-language").text.toString())
            assertEquals("中文", imeLocalizedLanguageName(c.resources, "zh-CN"))
            assertEquals("英语", imeLocalizedLanguageName(c.resources, "en_US"))
            assertTrue(send.isEnabled)
            send.performClick()
            assertEquals(2,sends)
        }
    }
    // Robolectric/Activity 资源在测试内共享；设置目标 UI locale 同时刷新 configuration.locales。
    private fun setUiLocale(resources: android.content.res.Resources, locale: java.util.Locale) {
        val config = android.content.res.Configuration(resources.configuration)
        config.setLocales(android.os.LocaleList(locale))
        @Suppress("DEPRECATION")
        resources.updateConfiguration(config, resources.displayMetrics)
    }
    @Test fun contextNamesDoNotReplaceTheDecoderLongTail() {
        val rows=(1..100).map { "候选$it" }
        assertEquals(rows,ImeContactNames.complete("hou",rows,emptyList()))
    }
    @Test fun explicitTranslationToolUsesProviderWithoutEnablingOtherExperiments() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val prefs=owner.get().getSharedPreferences("tool-fix",0)
            val config=ImeKeyboardModeConfig.sessionConfig(prefs,"translation")
            assertTrue(config.getBoolean("translation_cloud"))
            assertFalse(config.getBoolean("ai_panel"))
            assertFalse(ImeKeyboardModeConfig.sessionConfig(prefs).getBoolean("translation_cloud"))
        }
    }
}
