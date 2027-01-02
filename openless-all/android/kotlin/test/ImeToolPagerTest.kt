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
        // The indicator is the horizontal thumb strip (no per-page dots):
        // its content description reports tab, position and total pages.
        val indicators = pager.findViewWithTag<View>("ime-tool-page-indicators")
        assertNotNull(indicators)
        // Tab 0 spans every common page; only the two trailing option
        // pages belong to tabs 1/2 (see ImeToolPager.showPage).
        val tabName = when {
            page < pager.pageCount - 2 -> "常用功能"
            page == pager.pageCount - 2 -> "输入方式"
            else -> "键盘模式"
        }
        assertEquals("$tabName，第 ${page + 1} 页，共 ${pager.pageCount} 页", indicators.contentDescription)
    }
    private fun tapIndicators(pager: ImeToolPager, fraction: Float) {
        val indicators = pager.findViewWithTag<View>("ime-tool-page-indicators")
        val start = android.os.SystemClock.uptimeMillis()
        val x = indicators.width * fraction
        listOf(MotionEvent.ACTION_DOWN to x, MotionEvent.ACTION_UP to x).forEachIndexed { index, (action, eventX) ->
            val event = MotionEvent.obtain(start, start + index * 100L, action, eventX, indicators.height / 2f, 0)
            try { indicators.dispatchTouchEvent(event) } finally { event.recycle() }
        }
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        pager.scroll.computeScroll()
    }
    private fun dragIndicators(pager: ImeToolPager, fromFraction: Float, toFraction: Float) {
        val indicators = pager.findViewWithTag<View>("ime-tool-page-indicators")
        val start = android.os.SystemClock.uptimeMillis()
        listOf(MotionEvent.ACTION_DOWN to fromFraction,
            MotionEvent.ACTION_MOVE to (fromFraction + toFraction) / 2,
            MotionEvent.ACTION_MOVE to toFraction,
            MotionEvent.ACTION_UP to toFraction).forEachIndexed { index, (action, fraction) ->
            val event = MotionEvent.obtain(start, start + index * 100L, action, indicators.width * fraction, indicators.height / 2f, 0)
            try { indicators.dispatchTouchEvent(event) } finally { event.recycle() }
        }
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        pager.scroll.computeScroll()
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
            val commonPages = (count + 7) / 8
            // Real layout: common-function pages followed by the input-mode
            // and keyboard-form option pages reached via the top tabs.
            assertEquals(commonPages + 2, pager.pageCount)
            repeat(commonPages) { index ->
                val page = pager.findViewWithTag<LinearLayout>("ime-tool-page-$index")
                assertEquals(400, page.width)
                assertEquals(2, page.childCount)
                repeat(2) { row -> assertEquals(4, (page.getChildAt(row) as ViewGroup).childCount) }
            }
            // Option pages carry no ime-tool-page-N grid; their card
            // structure is covered by modeTabsShowIconsAboveAllLabels via
            // the tab routes below (inputs on common+1, forms on common+2).
            pager.showPage(commonPages, false); layout(pager)
            ImeKeyboardChoices.all.forEach { choice ->
                val card = pager.findViewWithTag<android.widget.TextView>("ime-tools-input-${choice.id}")
                assertNotNull("input option ${choice.id}", card)
                assertTrue(card.text.isNotBlank())
            }
            pager.showPage(commonPages + 1, false); layout(pager)
            listOf("normal", "onehand", "floating", "thumb").forEach { form ->
                val card = pager.findViewWithTag<android.widget.TextView>("ime-tools-keyboard-form-$form")
                assertNotNull("keyboard form $form", card)
                assertTrue(card.text.isNotBlank())
            }
            assertEquals(pager.pageCount - 1, pager.selectedPage)
            pager.showPage(0, false); layout(pager)
            repeat(count) { assertNotNull(pager.findViewWithTag<View>("tool-$it")) }
            assertPage(pager, 0)
        }
    }

    @Test fun swipesSnapOneWholePageWithIndicatorsAndClampAtEdges() {
        val pager = pager(17)
        // 17 tools = 3 common pages + 2 option pages = 5 pages total.
        assertEquals(5, pager.pageCount)
        swipe(pager, 360f, 30f); assertPage(pager, 1)
        swipe(pager, 360f, 30f); assertPage(pager, 2)
        swipe(pager, 360f, 30f); assertPage(pager, 3)
        swipe(pager, 360f, 30f); assertPage(pager, 4)
        swipe(pager, 360f, 30f); assertPage(pager, 4)
        swipe(pager, 30f, 360f); assertPage(pager, 3)
        swipe(pager, 30f, 360f); assertPage(pager, 2)
        swipe(pager, 30f, 360f); assertPage(pager, 1)
        swipe(pager, 30f, 360f); assertPage(pager, 0)
        swipe(pager, 30f, 360f); assertPage(pager, 0)
    }

    @Test fun shortDragsAndCancelledSwipesReturnToPageAndDotsNavigate() {
        val pager = pager(9)
        swipe(pager, 200f, 195f); assertPage(pager, 0)
        swipe(pager, 360f, 30f, cancel = true); assertPage(pager, 0)
        // Indicator strip tap navigates (replaces the retired dot tap): a
        // tap at the middle of the strip selects the middle page.
        val middleFraction = 1f / (pager.pageCount - 1).coerceAtLeast(1)
        tapIndicators(pager, middleFraction)
        assertEquals(1, pager.selectedPage)
        assertPage(pager, 1)
        // A drag along the strip follows the thumb fraction on move.
        dragIndicators(pager, middleFraction, 0f)
        assertPage(pager, 0)
        pager.showPage(1, false)
        assertPage(pager, 1)
        layout(pager, 320)
        // onSizeChanged posts the re-snap to the new page pitch; drain the
        // posted runnable before asserting the resized offset.
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        assertPage(pager, 1)
    }

    @Test fun tappingFloatingAfterSwipeKeepsTargetUntilClickRuns() {
        val activity = org.robolectric.Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        try {
            val pager = pager(1)
            activity.setContentView(pager)
            layout(pager)
            repeat(pager.pageCount - 1) {
                swipe(pager, pager.scroll.width * .9f, pager.scroll.width * .1f)
            }
            assertPage(pager, pager.pageCount - 1)
            val tile = pager.findViewWithTag<View>("ime-tools-keyboard-form-floating")
            val origin = IntArray(2).also { pager.scroll.getLocationOnScreen(it) }
            val position = IntArray(2).also { tile.getLocationOnScreen(it) }
            val x = position[0] - origin[0] + tile.width / 2f
            val y = position[1] - origin[1] + tile.height / 2f
            assertTrue(tile.isShown && tile.width > 0 && tile.height > 0)
            swipe(pager, x, x, y = y)
            assertEquals(ImeKeyboardForm.Floating.name,
                context.getSharedPreferences("openless_ime_ui", android.content.Context.MODE_PRIVATE)
                    .getString("ime_keyboard_form", null))
            assertPage(pager, 0)
        } finally {
            activity.finish()
        }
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
