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
