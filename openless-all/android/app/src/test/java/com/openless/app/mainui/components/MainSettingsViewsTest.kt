package com.openless.app.mainui.components

import android.graphics.Color
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w320dp-h800dp-mdpi")
class MainSettingsViewsTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()

    @Test fun groupedTokensAndInsetSeparatorsShareOneClippedCard() {
        assertEquals(16, MainUiSpace.PAGE)
        assertEquals(Color.rgb(236, 238, 242), MainUiTheme.light().canvas)
        assertEquals(Color.BLACK, MainUiTheme.dark().canvas)
        assertEquals(Color.rgb(28, 28, 30), MainUiTheme.dark().surface)
        val group = MainSettingsGroup(context, "Privacy")
        group.addRow(MainSettingsRow(context, "Retention", "30 days"))
        group.addRow(MainSettingsRow(context, "Debug audio", "Off"))
        assertTrue(group.rows.clipToOutline)
        assertEquals(3, group.rows.childCount)
        val separator = group.rows.getChildAt(1)
        val params = separator.layoutParams as LinearLayout.LayoutParams
        assertEquals(context.dp(56), params.marginStart)
        assertEquals(context.dp(16), params.marginEnd)
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, separator.importantForAccessibility)
        assertFalse(group.rows.getChildAt(0).isClickable)
        assertFalse(all(group.rows).filterIsInstance<TextView>().any { it.text == "›" })
    }

    @Test fun actionableRowIsOneAccessibleTargetAndReleasesNoActionUntilClicked() {
        var clicks = 0
        val row = MainSettingsRow(context, "Theme", "System", "Application appearance", onClick = { clicks++ })
        assertEquals(0, clicks)
        assertTrue(row.minimumHeight >= context.dp(48))
        assertTrue(row.isFocusable)
        assertEquals("Theme, System, Application appearance", row.contentDescription)
        assertEquals(1, all(row).count { it.importantForAccessibility == View.IMPORTANT_FOR_ACCESSIBILITY_YES })
        val info = AccessibilityNodeInfo.obtain()
        row.onInitializeAccessibilityNodeInfo(info)
        // The delegate supplies the Button role to the accessibility service.
        row.accessibilityDelegate!!.onInitializeAccessibilityNodeInfo(row, info)
        assertEquals(Button::class.java.name, info.className)
        assertTrue(row.performClick())
        assertEquals(1, clicks)
        row.isEnabled = false
        row.performClick()
        assertEquals(1, clicks)
        info.recycle()
    }

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun asynchronousLongValuesStackWithoutCrushingTitlesAtNormalFontSize() {
        val row = MainSettingsRow(context, "Processing mode", "Loading…", onClick = {})
        val summary = "Transcription and text processing"
        row.bindValue(summary)
        row.measure(View.MeasureSpec.makeMeasureSpec(context.dp(288), View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
        row.layout(0, 0, row.measuredWidth, row.measuredHeight)
        val labels = all(row).filterIsInstance<TextView>()
        val title = labels.single { it.text == "Processing mode" }
        val value = labels.single { it.text == summary }
        assertSame(title.parent, value.parent)
        assertTrue(value.top >= title.bottom)
        assertTrue(title.width >= context.dp(160))
        assertEquals("Processing mode, $summary", row.contentDescription)
        for (label in labels) {
            assertTrue(label.right <= (label.parent as View).width)
            assertTrue(label.bottom <= (label.parent as View).height)
            assertEquals(0, label.layout.getEllipsisCount(label.lineCount - 1))
        }
        row.bindValue("Off")
        assertNotSame(title.parent, value.parent)
        assertEquals("Processing mode, Off", row.contentDescription)
    }

    @Test fun largeFontsStackValuesAndGrowWithoutClippingAtPhoneWidth() {
        val resources = context.resources
        val original = android.content.res.Configuration(resources.configuration)
        try {
            val large = android.content.res.Configuration(original).apply { fontScale = 2f }
            @Suppress("DEPRECATION")
            resources.updateConfiguration(large, resources.displayMetrics)
            val title = "History retention and recording privacy"
            val value = "A long localized setting value that must remain readable"
            val row = MainSettingsRow(context, title, value, "Additional explanation", onClick = {})
            row.measure(View.MeasureSpec.makeMeasureSpec(context.dp(320), View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
            row.layout(0, 0, row.measuredWidth, row.measuredHeight)
            val labels = all(row).filterIsInstance<TextView>()
            val titleView = labels.single { it.text == title }
            val valueView = labels.single { it.text == value }
            assertSame(titleView.parent, valueView.parent)
            assertTrue(valueView.top >= titleView.bottom)
            assertTrue(row.height > context.dp(52))
            for (text in labels) {
                assertTrue(text.right <= (text.parent as View).width)
                assertTrue(text.bottom <= (text.parent as View).height)
                assertTrue(text.layout.getEllipsisCount(text.lineCount - 1) == 0)
            }
        } finally {
            @Suppress("DEPRECATION")
            resources.updateConfiguration(original, resources.displayMetrics)
        }
    }
}
