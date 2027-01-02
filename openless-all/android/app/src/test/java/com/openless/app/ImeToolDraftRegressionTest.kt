package com.openless.app

import android.app.Activity
import android.app.Application
import android.widget.Button
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeToolDraftRegressionTest {
    @Test fun liveTranslationIsUnderlinedAndWithdrawnOnEditWithoutSending() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val editor = ImeToolEditor(owner.get(), ImePalette.resolve(false), false,
                {}, { fail("generated") }, { fail("sent") }, {}, {}, {})
            val line = editor.findViewWithTag<android.widget.TextView>("ime-tool-translation-line")
            val frame = ImeStudioState("你好", "zh", "en", "Hello", "", emptyList())
            editor.render(frame, false)
            assertEquals("Hello", line.text.toString())
            assertTrue(line.paint.isUnderlineText)
            editor.source.setText("早安")
            assertEquals("", line.text.toString())
            editor.render(frame, false)
            assertEquals("", line.text.toString())
            editor.render(frame.copy(raw = "早安", preview = "Good morning"), false)
            assertEquals("Good morning", line.text.toString())
            editor.renderBusyState(true, false, false)
            assertEquals("", line.text.toString())
        }
    }
    @Test fun availableLanguagesSurviveEmptyUnsupportedAndMalformedSettings() {
        val config = JSONObject("""{"targetLanguage":"ja-JP","catalog":[{"nativeName":"中文","code":"zh-CN"}]}""")
        assertEquals(listOf("zh", "ja", "en", "ko"),
            ImeTranslationTargets.ordered("""["fr","中文","zh"]""", config))
        assertEquals("ja", ImeTranslationTargets.ordered("[]", config).first())
        assertEquals(listOf("en", "zh", "ja", "ko"), ImeTranslationTargets.ordered("invalid", null))
    }

    @Test fun targetShowsDefaultBeforeFirstFrameAndOpensThePicker() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            var targetTaps = 0
            val editor = ImeToolEditor(owner.get(), ImePalette.resolve(false), false,
                {}, {}, {}, {}, {}, { if (!it) targetTaps++ })
            val target = editor.findViewWithTag<Button>("ime-tool-target-language")
            assertEquals(imeLocalizedLanguageName(editor.resources, "en"), target.text.toString())
            assertNotNull(target.compoundDrawablesRelative[2])
            target.performClick()
            assertEquals(1, targetTaps)
            editor.render(ImeStudioState("", "zh", "ko", null, "", emptyList()), false)
            assertEquals(imeLocalizedLanguageName(editor.resources, "ko"), target.text.toString())
        }
    }

    @Test fun toolTypingKeepsActorCaretWithoutEchoingEditsOrSending() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            for (polish in listOf(false, true)) {
                val editor = ImeToolEditor(owner.get(), ImePalette.resolve(false), polish,
                    { fail("actor repaint echoed into edit") }, { fail("generated") }, { fail("sent") }, {}, {}, {})
                editor.render(ImeStudioState("😀中x", "zh", "en", null, "", emptyList(), cursor = 2), false)
                assertEquals("😀中x", editor.source.text.toString())
                assertEquals(3, editor.source.selectionStart)
                assertTrue(editor.source.isEnabled)
            }
        }
    }
}
