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

    @Test fun fabUsesOne202dpPanelWithTransparent48dpRowsAsInHtml() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val context = activity.createConfigurationContext(Configuration(activity.resources.configuration).apply { fontScale = 1f })
            val sections = mutableListOf<StyleSection>()
            val destinations = mutableListOf<MainDestination>()
            val dock = FloatingMainDock(context, labels, { destinations += it }, { sections += it })
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            layout(dock, context.dp(360))
            val fab = (dock.getChildAt(1) as LinearLayout).getChildAt(0)
            repeat(3) { index ->
                fab.performClick()
                val overlay = org.robolectric.util.ReflectionHelpers.getField<FrameLayout>(dock, "menu")
                val content = overlay.findViewWithTag<LinearLayout>("fab-menu")
                content.measure(View.MeasureSpec.makeMeasureSpec(context.dp(202), View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
                content.layout(0, 0, content.measuredWidth, content.measuredHeight)
                assertNotNull(content.background)
                assertEquals(context.dp(8), content.paddingLeft)
                assertEquals(context.dp(202), content.measuredWidth)
                assertTrue(overlay.indexOfChild(overlay.findViewWithTag("fab-backdrop")) < overlay.indexOfChild(content))
                assertEquals(3, content.childCount)
                repeat(3) { row ->
                    val button = content.getChildAt(row) as android.widget.TextView
                    assertEquals(context.dp(20), button.compoundDrawablesRelative[0]!!.bounds.width())
                    assertEquals(context.dp(12), button.compoundDrawablePadding)
                    assertEquals(android.view.Gravity.START or android.view.Gravity.CENTER_VERTICAL, button.gravity)
                    assertNull(button.stateListAnimator)
                    assertEquals(context.dp(48), button.height)
                    assertEquals(16f, button.textSize / context.resources.displayMetrics.scaledDensity, 0.1f)
                    assertEquals(0f, button.elevation)
                    assertEquals(if (row == 0) 0 else context.dp(2), (button.layoutParams as LinearLayout.LayoutParams).topMargin)
                }
                content.getChildAt(index).performClick()
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(260))
                assertNull(overlay.parent)
            }
            assertEquals(listOf(StyleSection.MARKETPLACE, StyleSection.TRANSLATION), sections)
            assertEquals(listOf(MainDestination.HISTORY), destinations)
        }
    }

    @Test fun fabContextActionsPrecedeGlobalRowsAndBackdropClosesWithoutNavigation() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val actions = mutableListOf<MainDestination>()
            val dock = FloatingMainDock(activity, labels, { fail("Backdrop cannot navigate") }, {})
            val host = FrameLayout(activity).apply { addView(dock) }
            activity.setContentView(host); layout(dock, 360)
            dock.onContextAction = { actions += it }
            for (destination in listOf(MainDestination.VOCABULARY, MainDestination.STYLE)) {
                dock.bind(destination)
                (dock.getChildAt(1) as LinearLayout).getChildAt(0).performClick()
                val overlay = org.robolectric.util.ReflectionHelpers.getField<FrameLayout>(dock, "menu")
                val panel = overlay.findViewWithTag<LinearLayout>("fab-menu")
                assertEquals(5, panel.childCount) // Context action, separator, market, translation, history.
                assertTrue(panel.getChildAt(0) is android.widget.TextView)
                assertFalse(panel.getChildAt(1) is android.widget.TextView)
                assertEquals("市场", (panel.getChildAt(2) as android.widget.TextView).text.toString())
                assertTrue(host.indexOfChild(overlay) < host.indexOfChild(dock))
                panel.getChildAt(0).performClick()
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(260))
            }
            assertEquals(listOf(MainDestination.VOCABULARY, MainDestination.STYLE), actions)
            (dock.getChildAt(1) as LinearLayout).getChildAt(0).performClick()
            val overlay = org.robolectric.util.ReflectionHelpers.getField<FrameLayout>(dock, "menu")
            overlay.findViewWithTag<View>("fab-backdrop").performClick()
            assertFalse(dock.closeMenu())
        }
    }

    @Test @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun liquidFieldHasOpaqueBodiesAndTransparentGapWhenSettled() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val field = LiquidFabField(activity, false)
        field.measure(View.MeasureSpec.makeMeasureSpec(268, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(420, View.MeasureSpec.EXACTLY))
        field.layout(0, 0, 268, 420)
        field.frame(202, 164, 68f, true)
        val bitmap = android.graphics.Bitmap.createBitmap(268, 420, android.graphics.Bitmap.Config.ARGB_8888)
        field.draw(android.graphics.Canvas(bitmap))
        assertTrue(android.graphics.Color.alpha(bitmap.getPixel(150, 230)) > 200)
        assertTrue(android.graphics.Color.alpha(bitmap.getPixel(226, 378)) > 200)
        assertEquals(0, android.graphics.Color.alpha(bitmap.getPixel(100, 378)))
        bitmap.recycle(); activity.finish()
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
