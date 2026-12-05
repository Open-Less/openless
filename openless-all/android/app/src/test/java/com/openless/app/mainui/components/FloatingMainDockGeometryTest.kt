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
    private fun items(dock: FloatingMainDock) = (dock.getChildAt(0) as LinearLayout).let { row ->
        List(row.childCount) { row.getChildAt(it) as NativeDockItem }
    }
    private fun verifyGeometry(fontScale: Float = 1f) {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val context = activity.createConfigurationContext(Configuration(activity.resources.configuration).apply { this.fontScale = fontScale })
            val dock = FloatingMainDock(context, labels, {}, {})
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            for (width in listOf(288, 319, 360, 411).map { context.dp(it) }) {
                layout(dock, width)
                val original = items(dock)
                val capsuleWidth = dock.getChildAt(0).width
                for (destination in listOf(MainDestination.OVERVIEW, MainDestination.VOCABULARY, MainDestination.STYLE, MainDestination.SETTINGS)) {
                    dock.bind(destination)
                    layout(dock, width)
                    shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(360))
                    assertSame(original.first(), items(dock).first())
                    assertEquals(capsuleWidth, dock.getChildAt(0).width)
                    assertEquals(context.dp(56), dock.getChildAt(1).width)
                    val selected = items(dock).single { it.isSelected }
                    val lens = checkNotNull(dock.displayedLens())
                    assertEquals((selected.parent as View).left + selected.left.toFloat(), lens.left, 1f)
                    assertEquals(selected.width.toFloat(), lens.width(), 1f)
                    assertEquals(context.dp(48f), lens.height(), 1f)
                    assertTrue(items(dock).all { it.width >= context.dp(48) })
                }
            }
        }
    }
    @Test fun stableFourPlusOneAcrossWidths() = verifyGeometry()
    @Test @Config(qualifiers = "w400dp-h800dp-hdpi")
    fun fractionalDensity() = verifyGeometry()
    @Test fun accessibleFontScaleDoesNotRearrangeTabs() = verifyGeometry(2.5f)

    @Test fun fabCapsulesHaveAlignedIconsSpacingAndNoPlatformButtonInsetsAtLargeFont() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val context = activity.createConfigurationContext(Configuration(activity.resources.configuration).apply { fontScale = 2f })
            val sections = mutableListOf<StyleSection>()
            val destinations = mutableListOf<MainDestination>()
            val dock = FloatingMainDock(context, labels, { destinations += it }, { sections += it })
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            layout(dock, context.dp(360))
            val fab = (dock.getChildAt(1) as LinearLayout).getChildAt(0)
            repeat(3) { index ->
                fab.performClick()
                val popup = org.robolectric.util.ReflectionHelpers.getField<android.widget.PopupWindow>(dock, "menu")
                val content = popup.contentView as LinearLayout
                content.measure(View.MeasureSpec.makeMeasureSpec(popup.width, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
                content.layout(0, 0, content.measuredWidth, content.measuredHeight)
                assertNull(content.background)
                assertEquals(3, content.childCount)
                repeat(3) { row ->
                    val button = content.getChildAt(row) as android.widget.Button
                    assertEquals(context.dp(24), button.compoundDrawablesRelative[0]!!.bounds.width())
                    assertEquals(context.dp(14), button.compoundDrawablePadding)
                    assertEquals(android.view.Gravity.START or android.view.Gravity.CENTER_VERTICAL, button.gravity)
                    assertNull(button.stateListAnimator)
                    assertTrue(button.height >= context.dp(56))
                    assertTrue(button.height >= button.layout.height + button.paddingTop + button.paddingBottom)
                    assertEquals(if (row == 0) 0 else context.dp(8), (button.layoutParams as LinearLayout.LayoutParams).topMargin)
                }
                content.getChildAt(index).performClick()
                assertFalse(popup.isShowing)
            }
            assertEquals(listOf(StyleSection.MARKETPLACE, StyleSection.TRANSLATION), sections)
            assertEquals(listOf(MainDestination.HISTORY), destinations)
        }
    }

    @Test fun fabOpensWithoutNavigationAndBackDismissesWithoutMovingTabs() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val destinations = mutableListOf<MainDestination>()
            val dock = FloatingMainDock(activity, labels, { destinations += it }, {})
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            layout(dock, 360)
            val before = items(dock).map { it.left to it.width }
            val fab = (dock.getChildAt(1) as LinearLayout).getChildAt(0)
            fab.performClick()
            assertTrue(destinations.isEmpty())
            assertEquals(before, items(dock).map { it.left to it.width })
            assertTrue(dock.closeMenu())
            assertFalse(dock.closeMenu())
            fab.performClick()
            dock.setDockVisible(false)
            assertFalse(dock.closeMenu())
        }
    }
}
