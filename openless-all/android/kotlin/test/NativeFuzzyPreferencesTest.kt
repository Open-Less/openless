package com.openless.app

import android.content.Context
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class NativeFuzzyPreferencesTest {
    @Test fun coldSettingsChangeDoesNotStartLegacyDecoder() {
        val app = RuntimeEnvironment.getApplication()
        val prefs = app.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        val generation = OpenLessRime.sessionGeneration
        for (groups in listOf(setOf("nl"), emptySet())) {
            RimeFuzzyPinyin.save(prefs, groups)
            OpenLessRime.applyFuzzyPinyin(app)
            assertEquals(groups, RimeFuzzyPinyin.selected(prefs))
            assertEquals(true, prefs.getBoolean("legacy_fuzzy_pending", false))
            assertEquals(false, OpenLessRime.isReady)
            assertEquals(generation, OpenLessRime.sessionGeneration)
            assertEquals(false, java.io.File(app.filesDir, "rime-user").exists())
        }
    }

    @Test fun deferredUpdateRetriesAndPreservesConcurrentChanges() {
        val prefs = RuntimeEnvironment.getApplication().getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        RimeFuzzyPinyin.save(prefs, setOf("nl"))
        val failure = runCatching { RimeFuzzyPinyin.deployPending(prefs) { error("busy") } }
        assertEquals(true, failure.isFailure)
        val seen = mutableListOf<Set<String>>()
        RimeFuzzyPinyin.deployPending(prefs) {
            seen.add(it)
            RimeFuzzyPinyin.save(prefs, emptySet())
        }
        repeat(2) { RimeFuzzyPinyin.deployPending(prefs) { seen.add(it) } }
        assertEquals(listOf(setOf("nl"), emptySet()), seen)
    }

    @Test fun followsSettingsWithoutLegacySession() {
        val app = RuntimeEnvironment.getApplication()
        val prefs = app.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        val decoder = ImeLiveRimeDecoder(app, initialize = { error("legacy init") },
            request = { _, _, _ -> error("legacy request") })
        RimeFuzzyPinyin.save(prefs, emptySet())
        assertEquals(emptyList<String>(), decoder.nativeFuzzyVariants("zang"))
        RimeFuzzyPinyin.save(prefs, setOf("zcs", "ang"))
        assertEquals(listOf("zhang", "zan"), decoder.nativeFuzzyVariants("zang"))
        assertEquals(emptyList<String>(), decoder.nativeFuzzyVariants("zi'an"))
        assertEquals(emptyList<String>(), ImeLiveRimeDecoder(app, scheme = "microsoft").nativeFuzzyVariants("zang"))
        RimeFuzzyPinyin.save(prefs, emptySet())
        assertEquals(emptyList<String>(), decoder.nativeFuzzyVariants("zang"))
    }
}
