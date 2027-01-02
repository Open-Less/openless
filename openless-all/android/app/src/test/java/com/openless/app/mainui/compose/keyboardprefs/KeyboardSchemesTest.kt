package com.openless.app.mainui.compose.keyboardprefs

import com.openless.app.ImeChineseCodes
import com.openless.app.ImeChineseIndex
import com.openless.app.ImeKeyboardModeConfig
import com.openless.app.ImeLocalTerms
import com.openless.app.ImeModelLayers
import com.openless.app.ImeScriptPreference
import com.openless.app.OpenLessMigrationState
import com.openless.app.imeOptions
import com.openless.app.mainui.screens.GatewayTestApplication
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class)
class KeyboardSchemesTest {
    private val context = RuntimeEnvironment.getApplication()
    private val prefs = context.imeOptions()
    private val store = SchemePreferences(context)

    @Before fun reset() { prefs.edit().clear().commit() }

    @Test fun defaultsAndDirectFlagsMatchIme() {
        val values = store.snapshot()
        assertEquals("full", values.scheme)
        assertEquals(800, values.penalty)
        assertEquals(0, values.enabledCount)
        assertEquals(setOf("ime_model_l2", "public_dictionary_updates"), values.flags.filterValues { it }.keys)
        assertTrue(prefs.all.isEmpty())
        assertFalse(values.flags.containsKey("cloud_pinyin_enabled"))
        assertFalse(store.toggle("cloud_pinyin_enabled", true))
        assertFalse(prefs.contains("cloud_pinyin_enabled"))
        for (key in ImeLocalTerms.packs.map { it.key } + listOf("ime_model_l2", "ime_model_l3", "public_dictionary_updates")) {
            val next = !values.flags.getValue(key)
            assertTrue(store.toggle(key, next))
            assertEquals(next, prefs.getBoolean(key, !next))
        }
        assertEquals(ImeModelLayers(false, true), ImeModelLayers.read(prefs))
    }

    @Test fun pickerAndSettingsSwitchTogetherAndLocalIndexDecodesTheSelectedLayout() {
        var observed = store.snapshot()
        val stop = store.observe {
            observed = store.snapshot()
            assertFalse("Layout and actor must change atomically", observed.legacy)
        }
        ImeKeyboardModeConfig.activate(prefs, "pinyin9")
        assertEquals("t9", observed.selected)
        for ((id, layout, code) in listOf(Triple("flypy", "double", "hc"), Triple("wubi86", "wubi", "vbg"),
            Triple("t9", "pinyin9", "426"), Triple("full", "pinyin26", "hao"))) {
            assertTrue(store.scheme(id))
            assertEquals(id, observed.selected)
            val choice = prefs.getString("ime_keyboard_choice", null)!!
            assertEquals(layout, choice)
            val actor = ImeKeyboardModeConfig.sessionConfig(prefs)
            assertEquals(if (id == "t9") "full" else id, actor.getString("scheme"))
            assertEquals(id == "t9", actor.getBoolean("t9"))
            assertEquals(id != "full", choice in ImeChineseCodes.modes)
            if (choice in ImeChineseCodes.modes) {
                val index = ImeChineseIndex(choice) { asset ->
                    when (asset) {
                        "rime/wubi86.dict.yaml" -> "好\tvbg\t100"
                        "rime/ice_8105.dict.yaml" -> "好\thao\t100"
                        "rime/zh.tsv" -> ""
                        else -> error(asset)
                    }.byteInputStream()
                }
                assertEquals("好", index.lookup(code).first())
            }
        }
        ImeKeyboardModeConfig.activate(prefs, "double")
        assertEquals("flypy", observed.selected)
        stop()
        assertFalse(prefs.contains("ime_actor_enabled"))
    }

    @Test fun legacySchemesRemainUntilExplicitSupportedChoice() {
        for (scheme in listOf("natural", "microsoft", "sogou", "abc", "pyjj", "ziguang", "wubi98", "unknown")) {
            prefs.edit().putString("ime_keyboard_choice", "pinyin26")
                .putString("ime_actor_pro", """{"scheme":"$scheme","t9":true,"other":42}""").commit()
            val before = prefs.all
            assertTrue(store.snapshot().legacy)
            assertNull(store.snapshot().selected)
            assertFalse(store.scheme(scheme))
            assertEquals(before, prefs.all)
            assertTrue(store.fuzzy(1, true))
            assertEquals(scheme, store.snapshot().scheme)
            assertTrue(store.scheme("full"))
            assertFalse(store.snapshot().legacy)
            assertEquals(42, ImeKeyboardModeConfig.read(prefs).getInt("other"))
        }
    }

    @Test fun lateChangesPreserveOtherEditorsAndUnknownBits() {
        var observed = store.snapshot()
        val stop = store.observe { observed = store.snapshot() }
        prefs.edit().putString("ime_actor_pro", """{"fuzzy":4096,"other":"keep"}""").commit()
        repeat(10) { assertTrue(store.fuzzy(it, true)) }
        assertEquals(10, observed.enabledCount)
        assertTrue(store.fuzzy(3, false))
        assertEquals(4096 + 1023 - 8, observed.mask)
        assertFalse(store.fuzzy(10, false))
        assertTrue(store.penalty(3200))
        assertFalse(store.penalty(999))
        val config = ImeKeyboardModeConfig.read(prefs)
        assertEquals(3200, config.getInt("penalty"))
        assertEquals("keep", config.getString("other"))
        stop()
        assertTrue(store.penalty(100))
        assertEquals(3200, observed.penalty)
    }

    @Test fun scriptUsesGlobalPreferenceAndDoesNotMigrateOnOpen() {
        prefs.edit().putBoolean("stroke_traditional_output", true)
            .putString("ime_actor_pro", """{"traditional":false,"t9":true}""").commit()
        assertTrue(store.snapshot().flags.getValue("traditional"))
        assertFalse(prefs.contains("ime_traditional_output"))
        assertTrue(store.toggle("traditional", false))
        assertFalse(ImeScriptPreference.read(context))
        assertFalse(ImeKeyboardModeConfig.read(prefs).has("traditional"))
        assertTrue(store.snapshot().t9)
    }

    @Test fun restoreAndMalformedActorDataBlockDestructiveWrites() {
        val lease = OpenLessMigrationState.acquire("")
        try {
            assertFalse(store.toggle("cloud_pinyin_enabled", true))
            assertFalse(store.toggle("traditional", true))
            assertFalse(store.scheme("flypy"))
            assertFalse(store.fuzzy(0, true))
            assertFalse(store.penalty(100))
            assertTrue(prefs.all.isEmpty())
        } finally {
            OpenLessMigrationState.finish(lease, false)
        }
        prefs.edit().putString("ime_actor_pro", "broken").commit()
        assertFalse(store.toggle("traditional", true))
        assertFalse(store.fuzzy(0, true))
        assertEquals("broken", prefs.getString("ime_actor_pro", null))
    }
}
