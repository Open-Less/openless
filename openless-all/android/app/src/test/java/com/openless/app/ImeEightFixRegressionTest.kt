package com.openless.app

import android.app.Activity
import android.content.Context
import android.view.View
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
class ImeEightFixRegressionTest {
    @Test fun candidateStripNeverCreatesSecondPreedit() {
        val strip = ImeCandidateStrip(RuntimeEnvironment.getApplication(), ImePalette.resolve(false), false) {}
        strip.submit(emptyList(), "nihao")
        assertNull(strip.findViewWithTag<View>("ime-cand-preedit"))
    }

    @Test fun expandedToolsAndPickerDoNotExposeRetiredEntries() {
        assertFalse(ImeToolbarConfig.tools.containsKey("handwriting"))
        assertFalse(ImeKeyboardChoices.all.any { it.id == "pinyin14" })
    }

    @Test fun sideInsetCancelAndResetRestorePreferences() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val prefs = owner.get().getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            prefs.edit().putInt("keyboard_side_inset_dp", 24).commit()
            val editor = ImeDockedPositionEditor(owner.get(), prefs, {}, {})
            assertNotNull(editor.findViewWithTag<View>("ime-position-left"))
            assertNotNull(editor.findViewWithTag<View>("ime-position-right"))
            editor.findViewWithTag<View>("ime-position-reset").performClick()
            assertEquals(0, editor.insetDp)
            assertEquals(24, prefs.getInt("keyboard_side_inset_dp", 0))
            editor.findViewWithTag<View>("ime-position-cancel").performClick()
            assertEquals(24, prefs.getInt("keyboard_side_inset_dp", 0))
        }
    }

    @Test fun canonicalDoublePinyinAndT9QueriesUseExactSchemaAndFinishSegmentedChoices() {
        for (scheme in listOf("full", "flypy", "natural")) {
            var input = ""
            var selected = false
            val calls = mutableListOf<String>()
            val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), true, scheme,
                initialize = {}, generation = { 1L }, request = { op, _, arg ->
                    calls += op
                    when(op) {
                        "create_exact" -> JSONObject().put("session", "private")
                        "clear" -> { input = ""; selected = false; JSONObject() }
                        "key" -> { input += arg.toInt().toChar(); JSONObject() }
                        "candidates" -> JSONObject().put("revision", 1).put("candidates", JSONArray().put("你"))
                        "select_absolute" -> { selected = true; JSONObject().put("input", input).put("commit", "") }
                        "confirm" -> { check(selected); JSONObject().put("input", "").put("commit", "你好") }
                        else -> JSONObject()
                    }
                })
            try {
                assertEquals(listOf("你好"), decoder.decode("ni'hao").get(5, TimeUnit.SECONDS))
                assertTrue(calls.contains("create_exact"))
                assertFalse(calls.contains("create_wubi"))
                assertTrue(calls.contains("confirm"))
                assertEquals("ni'hao", input)
            } finally { decoder.close() }
        }
    }
}
