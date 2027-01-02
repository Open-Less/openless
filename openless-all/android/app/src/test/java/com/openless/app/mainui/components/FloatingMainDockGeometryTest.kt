package com.openless.app.mainui.components

import android.app.Activity
import android.content.res.Configuration
import android.os.Looper
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w400dp-h800dp-mdpi")
class FloatingMainDockGeometryTest {
    private val labels = DockLabels("概览", "历史", "词典", "设置", "风格", "风格", "市场", "翻译")
    private fun layout(dock: FloatingMainDock, width: Int) {
        dock.layoutParams = dock.layoutParams.apply { this.width = width }
        dock.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
        dock.layout(0, 0, width, dock.measuredHeight)
    }
    @Test fun bothDockGroupsKeepSettingsAndStyleActionsReachable() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val destinations = mutableListOf<MainDestination>()
            val sections = mutableListOf<StyleSection>()
            val dock = FloatingMainDock(activity, labels, { destinations += it }, { sections += it })
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            for (width in listOf(288, 360, 480)) {
                dock.bind(MainDestination.OVERVIEW)
                layout(dock, width)
                val group = dock.getChildAt(0) as LinearLayout
                assertEquals(4, group.childCount)
                val settings = group.getChildAt(3) as android.widget.Button
                assertEquals("设置", settings.text.toString())
                assertTrue(settings.width >= activity.dp(48))
                settings.performClick()
                assertEquals(MainDestination.SETTINGS, destinations.last())
                dock.bind(MainDestination.STYLE)
                layout(dock, width)
                assertFalse(settings.isEnabled)
                val styles = dock.getChildAt(2) as LinearLayout
                styles.getChildAt(1).performClick()
                assertEquals(StyleSection.MARKETPLACE, sections.last())
                dock.setDockVisible(false)
                assertFalse(styles.getChildAt(1).isEnabled)
                dock.setDockVisible(true)
            }
        }
    }
}
