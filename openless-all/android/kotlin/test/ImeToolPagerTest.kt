package com.openless.app

import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.Shadows.shadowOf
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
class ImeToolPagerTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private fun layout(pager: ImeToolPager, width: Int = 400) {
        pager.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(250, View.MeasureSpec.EXACTLY))
        pager.layout(0, 0, width, 250)
        shadowOf(android.os.Looper.getMainLooper()).idle()
    }
    private fun pager(count: Int) = ImeToolPager(context, ImePalette.resolve(false),
        List(count) { View(context).apply { tag = "tool-$it"; isClickable = true } }).also { layout(it) }
    private fun swipe(pager: ImeToolPager, from: Float, to: Float, cancel: Boolean = false, y: Float = 60f) {
        val start = android.os.SystemClock.uptimeMillis()
        listOf(MotionEvent.ACTION_DOWN to from, MotionEvent.ACTION_MOVE to (from + to) / 2,
            (if (cancel) MotionEvent.ACTION_CANCEL else MotionEvent.ACTION_UP) to to).forEachIndexed { index, (action, x) ->
            val event = MotionEvent.obtain(start, start + index * 100L, action, x, y, 0)
            try { pager.scroll.dispatchTouchEvent(event) } finally { event.recycle() }
        }
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        pager.scroll.computeScroll()
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        pager.scroll.computeScroll()
    }
    private fun assertPage(pager: ImeToolPager, page: Int) {
        assertEquals(page, pager.selectedPage)
        assertEquals(page * pager.scroll.width, pager.scroll.scrollX)
        repeat(pager.pageCount) { index ->
            val dot = pager.findViewWithTag<View>("ime-tool-page-dot-$index")
            assertEquals(index == page, dot.isSelected)
            assertEquals(if (index == page) 1f else .25f, (dot as ViewGroup).getChildAt(0).alpha)
        }
    }

    @Test fun modeTabsShowIconsAboveAllLabels() {
        val pager = pager(8)
        fun checkTab(index: Int, prefix: String, options: List<String>) {
            pager.findViewWithTag<View>("ime-tools-tab-$index").performClick()
            layout(pager)
            options.forEach { option ->
                val card = pager.findViewWithTag<android.widget.TextView>("$prefix-$option")
                assertTrue(card.text.isNotBlank())
                assertTrue(card.compoundDrawables[1].bounds.width() > 0)
                assertTrue(card.isClickable)
            }
        }
        checkTab(1, "ime-tools-input", ImeKeyboardChoices.all.map { it.id })
        checkTab(2, "ime-tools-keyboard-form", listOf("normal", "onehand", "floating", "thumb"))
    }

    @Test fun priorityChipOwnsSymbolRowButNotNestedTools() {
        val palette = ImePalette.resolve(false)
        val header = ImeKeyboardHeader(context, palette, View(context), null, {}, {}, {}, {})
        val panel = ImeTypingPanel(context, palette, header, {}, {}, { false }, {})
        for (layer in listOf(ImeKeyboardLayer.NUMBERS, ImeKeyboardLayer.SYMBOLS)) {
            panel.renderKeyboard(layer, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "回车", false)
            var taps = 0
            panel.setClipboardSuggestion("测试提示", { taps++ }, {}, urgent = true)
            val chip = header.findViewWithTag<View>("ime-toolbar-clipboard-capsule")
            assertEquals(View.VISIBLE, chip.visibility)
            header.setPanelExpanded(true, allowChip = false)
            assertEquals(View.GONE, chip.visibility)
            header.setPanelExpanded(true, allowChip = true)
            chip.performClick(); chip.performClick()
            assertEquals(1, taps)
        }
    }

    @Test fun numericBrandOpensAndClosesToolsWithoutSwitchingLayers() {
        val palette = ImePalette.resolve(false)
        val header = ImeKeyboardHeader(context, palette, View(context), null, {}, {}, {}, {})
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(context, palette, header, { actions.add(it) }, {}, { false }, {})
        panel.renderKeyboard(ImeKeyboardLayer.NUMBERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "回车", false)
        val brand = header.findViewWithTag<View>("ime-toolbar-more")
        assertEquals("OpenLess 工具", brand.contentDescription)
        assertNull(brand.background)
        brand.performClick()
        assertEquals(View.VISIBLE, panel.findViewWithTag<View>("ime-tools-panel").visibility)
        assertEquals("收起面板", brand.contentDescription)
        brand.performClick()
        assertEquals("OpenLess 工具", brand.contentDescription)
        assertTrue(actions.isEmpty())
        panel.findViewWithTag<View>("ime-key-mode_numbers").performClick()
        assertEquals(ImeKeyAction.ToggleNumbers, actions.last())
    }

    @Test fun tilesSharePixelGridOnFullAndPartialPages() {
        val pager = pager(14)
        val gap = (12 * context.resources.displayMetrics.density).toInt()
        for (width in listOf(400, 283)) {
            layout(pager, width)
            for (start in listOf(0, 8)) {
                val page = pager.findViewWithTag<LinearLayout>("ime-tool-page-${start / 8}")
                val boxes = (start until minOf(start + 8, 14)).map { index ->
                    val tile = page.findViewWithTag<View>("tool-$index")
                    android.graphics.Rect(0, 0, tile.width, tile.height).also { page.offsetDescendantRectToMyCoords(tile, it) }
                }
                val side = boxes.first().width()
                boxes.forEachIndexed { i, box ->
                    assertEquals(side, box.width())
                    assertEquals(side, box.height())
                    assertEquals(boxes.first().left + i % 4 * (side + gap), box.left)
                    assertEquals(boxes.first().top + i / 4 * (side + gap), box.top)
                }
            }
        }
    }

    @Test fun pagesAlwaysHaveTwoRowsFourColumnsAndViewportWidth() {
        for (count in listOf(1, 8, 9, 16, 17)) {
            val pager = pager(count)
            assertEquals((count + 7) / 8, pager.pageCount)
            repeat(pager.pageCount) { index ->
                val page = pager.findViewWithTag<LinearLayout>("ime-tool-page-$index")
                assertEquals(400, page.width)
                assertEquals(2, page.childCount)
                repeat(2) { row -> assertEquals(4, (page.getChildAt(row) as ViewGroup).childCount) }
            }
            repeat(count) { assertNotNull(pager.findViewWithTag<View>("tool-$it")) }
            assertPage(pager, 0)
        }
    }

    @Test fun swipesSnapOneWholePageWithIndicatorsAndClampAtEdges() {
        val pager = pager(17)
        swipe(pager, 360f, 30f); assertPage(pager, 1)
        swipe(pager, 360f, 30f); assertPage(pager, 2)
        swipe(pager, 360f, 30f); assertPage(pager, 2)
        swipe(pager, 30f, 360f); assertPage(pager, 1)
        swipe(pager, 30f, 360f); assertPage(pager, 0)
        swipe(pager, 30f, 360f); assertPage(pager, 0)
    }

    @Test fun shortDragsAndCancelledSwipesReturnToPageAndDotsNavigate() {
        val pager = pager(9)
        swipe(pager, 200f, 195f); assertPage(pager, 0)
        swipe(pager, 360f, 30f, cancel = true); assertPage(pager, 0)
        pager.findViewWithTag<View>("ime-tool-page-dot-1").performClick()
        assertEquals(1, pager.selectedPage)
        pager.showPage(1, false)
        assertPage(pager, 1)
        layout(pager, 320)
        assertPage(pager, 1)
    }

    @Test fun swipingDoesNotActivateToolsButTappingDoes() {
        var clicks = 0
        val tile = View(context).apply { setOnClickListener { clicks++ } }
        val pager = ImeToolPager(context, ImePalette.resolve(false), listOf(tile) + List(8) { View(context) })
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        activity.setContentView(pager)
        layout(pager)
        val bounds = android.graphics.Rect(0, 0, tile.width, tile.height)
        pager.scroll.offsetDescendantRectToMyCoords(tile, bounds)
        assertTrue("tile must be laid out: $bounds", bounds.width() > 0 && bounds.height() > 0)
        swipe(pager, bounds.exactCenterX(), bounds.exactCenterX(), y = bounds.exactCenterY())
        assertEquals("tap at $bounds", 1, clicks)
        swipe(pager, bounds.exactCenterX(), bounds.exactCenterX() - 330f, y = bounds.exactCenterY())
        assertEquals(1, clicks)
        assertPage(pager, 1)
        activity.finish()
    }
}
