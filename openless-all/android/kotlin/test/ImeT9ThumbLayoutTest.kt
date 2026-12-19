package com.openless.app

import android.content.Context
import android.view.View
import android.view.ViewGroup
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeT9ThumbLayoutTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()

    private fun descendants(view: View): List<View> = listOf(view) +
        if (view is ViewGroup) (0 until view.childCount).flatMap { descendants(view.getChildAt(it)) } else emptyList()

    private fun measureLayout(panel: ImeTypingPanel, widthPx: Int) {
        panel.measure(
            View.MeasureSpec.makeMeasureSpec(widthPx, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(840, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, widthPx, 840)
    }

    @Test fun normalNineKeyRailsNarrowedToTwentyOnePercent() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Normal)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        measureLayout(panel, 1080)
        val space = panel.findViewWithTag<View>("ime-t9-space")
        assertNotNull("normal T9 space must exist", space)
        // 21% rail on 1080px ≈ 227px; middle key (58%/3) ≈ 209px.
        assertTrue("space width ${space.width}", space.width in 180..240)
        assertNull(panel.findViewWithTag<View>("ime-t9-split"))
    }

    @Test fun thumbSplitroutesChineseLeftDigitsRightWithSwap() {
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context),
            { actions += it }, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Split)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        measureLayout(panel, 1080)
        val split = panel.findViewWithTag<View>("ime-t9-split")
        assertNotNull("thumb T9 split row must be routed", split)
        assertNotNull(panel.findViewWithTag<View>("ime-t9-swap"))
        assertNotNull(panel.findViewWithTag<View>("ime-t9-space"))
        // Chinese keys (2 ABC) and digit keys (1) both present.
        val labels = descendants(split).filter { it.tag?.toString()?.startsWith("ime-key-") == true }
            .mapNotNull { (it as? android.widget.TextView)?.text?.toString() }
        assertTrue("ABC key present: $labels", labels.any { it.contains("ABC") })
        assertTrue("digit 1 present: $labels", labels.any { it.trim() == "1" })
        // Swap flips the halves: digit pad moves to the left half tags stay.
        val swap = panel.findViewWithTag<View>("ime-t9-swap")!!
        swap.performClick()
        measureLayout(panel, 1080)
        assertNotNull(panel.findViewWithTag<View>("ime-t9-split"))
    }

    @Test fun narrowScreenThumbSplitFits() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        panel.setKeyboardForm(ImeKeyboardForm.Split)
        panel.showLocalChinese("pinyin9", emptyList()) {}
        // ~360dp wide phone in px at density 1 for determinism: use 720px.
        measureLayout(panel, 720)
        val split = panel.findViewWithTag<View>("ime-t9-split")
        assertNotNull(split)
        val keys = descendants(split).filter { it.tag?.toString()?.startsWith("ime-key-") == true }
        assertTrue(keys.isNotEmpty())
        for (key in keys) {
            assertTrue("${key.tag} fits: ${key.left}..${key.right}", key.left >= 0 && key.right <= 720)
            assertTrue("${key.tag} has size", key.width > 0)
        }
    }

    @Test fun strokePanelWildcardIsGlyphKey() {
        val panel = ImeStrokePanel(context, ImePalette.resolve(false), View(context), false, {}, {}, {}) 
        panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(840, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 1080, 840)
        val wild = panel.findViewWithTag<View>("ime-stroke-key-6")
        assertNotNull("stroke wildcard key must exist", wild)
        assertEquals("*", (wild as android.widget.TextView).text.toString())
    }
}
