package com.openless.app

import android.app.Activity
import android.view.View
import android.widget.FrameLayout
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "xxhdpi")
class ImeModeHeightRegressionTest {
    @Test fun replacementRetainsNumberRowPolicyButNotStalePixels() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putBoolean("ime_number_row", true).commit()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), {}, {}, { false }, {})
            val content = FrameLayout(c)
            val shell = ImeFlexShell(c, content)
            fun swap(child: View) {
                content.removeAllViews()
                content.addView(child, FrameLayout.LayoutParams(-1, 900))
                fun exact(px: Int) = View.MeasureSpec.makeMeasureSpec(px, View.MeasureSpec.EXACTLY)
                shell.measure(exact(1080), exact(2340))
                shell.layout(0, 0, 1080, 2340)
            }
            swap(panel)
            assertEquals(68, shell.numberRowExtraPx(900))
            swap(View(c)) // clipboard has no typing panel
            assertEquals(68, shell.numberRowExtraPx(900))
            swap(View(c)) // another replacement after a resize
            assertEquals(79, shell.numberRowExtraPx(1020))
            prefs.edit().putBoolean("ime_number_row", false).commit()
            swap(panel)
            swap(View(c))
            assertEquals(0, shell.numberRowExtraPx(900))
        }
    }
}
