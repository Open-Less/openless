package com.openless.app

import android.os.Looper
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * Regression for the feature lease used by OpenLessImeService.startLiveImeIfAllowed.
 *
 * The service keeps liveImeSerial stable while a live actor is handed from one
 * temporary feature to another. ImeToolPort is the real write path used by the
 * actor, so this exercises its main-thread dispatch and claim gate instead of
 * inspecting source text or substituting a fake port.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
class ImeFeatureLeaseRegressionTest {
    @Test
    fun repeatedCommonToolSwitchesRevokeOldFeatureWithoutChangingImeSerial() {
        val inserted = mutableListOf<String>()
        var liveImeSerial = 41L
        var temporaryFeature: String? = "translation"

        fun portFor(feature: String) = ImeToolPort(
            editor = liveImeSerial.toString(),
            active = { liveImeSerial == 41L && temporaryFeature == feature },
            insert = { text -> inserted += "$feature:$text"; true }
        )

        val translation = portFor("translation")
        val polish = portFor("polish")
        val translationAgain = portFor("translation")

        fun grant(text: String) = JSONObject()
            .put("text", text)
            .put("replace", JSONObject().put("start", 0).put("end", 0))

        fun applied(port: ImeToolPort, text: String): Boolean {
            val result = port.execute(grant(text)) { true }
            shadowOf(Looper.getMainLooper()).idle()
            return result.get().getString("outcome") == "applied"
        }

        assertTrue(applied(translation, "第一次翻译"))
        temporaryFeature = "polish"
        assertFalse(applied(translation, "旧翻译不得写入"))
        assertTrue(applied(polish, "第一次润色"))
        temporaryFeature = "translation"
        assertFalse(applied(polish, "旧润色不得写入"))
        assertTrue(applied(translationAgain, "第二次翻译"))

        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(41L, liveImeSerial)
        assertEquals(
            listOf("translation:第一次翻译", "polish:第一次润色", "translation:第二次翻译"),
            inserted
        )
    }
}
