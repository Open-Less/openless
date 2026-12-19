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
            val editor=ImeToolEditor(c,ImePalette.resolve(false),false,{}, {}, {sends++}, {}, {}, {})
            c.setContentView(editor)
            editor.render(ImeStudioState("你好","zh","en",null,"",emptyList(),"","","",false,false),false)
            // 目标语言以界面本地化名显示，而非原始代码 en。
            assertEquals("English", editor.findViewWithTag<Button>("ime-tool-target-language").text.toString())
            val send=editor.findViewWithTag<Button>("ime-tool-send")
            assertTrue(send.isEnabled)
            send.performClick()
            assertEquals(1,sends)
            editor.render(ImeStudioState("你好","en","zh",null,"",emptyList(),"","","",false,false),false)
            assertEquals("中文", editor.findViewWithTag<Button>("ime-tool-target-language").text.toString())
            assertEquals("中文", imeLocalizedLanguageName(c.resources, "zh-CN"))
            assertEquals("English", imeLocalizedLanguageName(c.resources, "en_US"))
        }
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
