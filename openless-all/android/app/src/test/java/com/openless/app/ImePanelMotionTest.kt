package com.openless.app

import android.app.Activity
import android.view.View
import android.widget.LinearLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class ImePanelMotionTest {
    @Test fun explicitHeaderIsExcludedWithSpeechDraftAndRaiseWrappers() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            for (draftEnabled in listOf(false, true)) {
                val header = View(context)
                val keys = View(context)
                val leading = View(context)
                val panel = LinearLayout(context).apply { addView(leading); addView(header); addView(keys) }
                val preview = View(context)
                val speech = LinearLayout(context).apply { if (draftEnabled) addView(preview); addView(panel) }
                val spacer = View(context)
                owner.get().setContentView(LinearLayout(context).apply { addView(speech); addView(spacer) })
                val motion = ImePanelMotion(panel, header)
                assertEquals(listOf(leading, keys), motion.targets())
                motion.slide(320f)
                assertEquals(0f, header.translationX)
                assertEquals(0f, preview.translationX)
                assertEquals(0f, spacer.translationX)
            }
        }
    }
    @Test fun nestedHeaderUsesIdentityRatherThanChildOrdinal() {
        val context = org.robolectric.RuntimeEnvironment.getApplication()
        val header = View(context)
        val body = View(context)
        val nested = LinearLayout(context).apply { addView(body); addView(header) }
        val footer = View(context)
        val panel = LinearLayout(context).apply { addView(nested); addView(footer) }
        assertEquals(listOf(body, footer), ImePanelMotion(panel, header).targets())
    }
}
