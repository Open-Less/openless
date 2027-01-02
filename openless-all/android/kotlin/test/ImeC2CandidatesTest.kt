package com.openless.app

import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.CompletableFuture

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class ImeC2CandidatesTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private fun layout(view: View) {
        fun exact(x: Int) = View.MeasureSpec.makeMeasureSpec(x, View.MeasureSpec.EXACTLY)
        view.measure(exact(720), exact(400)); view.layout(0, 0, 720, 400)
    }

    @Test fun expandedUsesToolbarAndKeepsDeleteAvailableDuringEmptyDecodeFrame() {
        val header = View(context)
        val actions = mutableListOf<ImeKeyAction>()
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), header, { actions.add(it) }, {}, { false }, {},
            onLegacyBoundary = { _, _ -> })
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        fun show(raw: String?, vararg labels: String) {
            panel.submitCandidates(labels.map { ImeTypingPanel.Candidate(it, {}) }, raw, displayFrame = true)
            layout(panel)
        }
        show("nihaox", "你好些")
        panel.findViewWithTag<View>("ime-key-backspace").performClick()
        assertEquals(listOf(ImeKeyAction.Backspace), actions)
        actions.clear()
        show("nihao"); assertEquals(View.VISIBLE, panel.findViewWithTag<View>("ime-candidate-strip").visibility)
        show("nihao", "你好", "你", "泥", "拟", "尼")
        val toolbar = header.parent as View
        val body = panel.findViewWithTag<View>("ime-candidate-expanded-scroll").parent as View
        val oldHeight = (body.parent as View).height
        panel.findViewWithTag<View>("ime-cand-expand").performClick(); layout(panel)
        assertEquals(View.GONE, toolbar.visibility)
        assertEquals(oldHeight + toolbar.height, body.height)
        val rail = panel.findViewWithTag<ViewGroup>("ime-expanded-actions")
        assertEquals(listOf("返回", "删除", "全部", "上翻", "下翻"), (0 until rail.childCount).map { (rail.getChildAt(it) as TextView).text.toString() })
        assertTrue((1..4).all { rail.getChildAt(it).top == rail.getChildAt(it-1).bottom })
        fun cell(index: Int) = body.findViewWithTag<TextView>("ime-cand-expanded-$index")
        val first = cell(0)
        assertTrue((0..3).all { cell(it).top == first.top && cell(it).left == it * first.width })
        assertEquals(first.bottom, cell(4).top)
        // Expanded cells stay unfilled (divider lines separate them) while
        // press/focus still exposes a state background.
        assertNotNull(first.background)
        first.isPressed = true; assertNotNull(first.background.current); first.isPressed = false
        rail.getChildAt(2).performClick()
        assertEquals("单字", (rail.getChildAt(2) as TextView).text.toString())
        assertNull(cell(0)); assertEquals("你", cell(1).text.toString())
        rail.getChildAt(2).performClick(); assertNotNull(cell(0))
        assertEquals("全部", (rail.getChildAt(2) as TextView).text.toString())
        rail.getChildAt(1).performClick(); assertEquals(listOf(ImeKeyAction.Backspace), actions)
        show("niha"); assertEquals(View.VISIBLE, body.visibility); assertNull(cell(0))
        show("niha", "你哈"); assertEquals("你哈", cell(0).text.toString())
        rail.getChildAt(0).performClick(); assertEquals(View.VISIBLE, toolbar.visibility)
        panel.findViewWithTag<View>("ime-cand-expand").performClick()
        show(null); assertEquals(View.GONE, body.visibility)
    }

    @Test fun expandedGridPaintsDividersAndLeavesTrailingBlankCellsUnbound() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit(listOf("你", "好", "的", "吗", "吧").map { ImeCandidateStrip.Item(it, {}) })
        val root = strip.expandedView
        strip.findViewWithTag<View>("ime-cand-expand").performClick()
        layout(root); layout(root)
        val grid = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-0").parent as ViewGroup
        assertFalse("grid must draw its divider hairlines", grid.willNotDraw())
        assertEquals(5, grid.childCount)
        val first = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-0")
        val last = strip.expandedView.findViewWithTag<TextView>("ime-cand-expanded-4")
        assertTrue(last.top > first.top)
        // The last row holds one item; trailing empty cells bind no view and
        // therefore cannot be tapped.
        assertEquals(0, last.left)
        for (i in 0 until grid.childCount) {
            val child = grid.getChildAt(i)
            if (child.top == last.top) assertEquals(0, child.left)
        }
    }

    @Test fun scrollReusesOverlappingCellsAndAppendKeepsAbsoluteAnchor() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        val items = List(601) { ImeCandidateStrip.Item("候选$it", {},
            identity = ImeCandidateIdentity("候选$it", "test", it.toString(), it)) }
        strip.submit(items.take(240), "woxiangqu")
        val root = strip.expandedView
        strip.findViewWithTag<View>("ime-cand-expand").performClick()
        layout(root); layout(root)
        val scroll = root.findViewWithTag<android.widget.ScrollView>("ime-candidate-expanded-scroll")
        fun cell(i: Int) = root.findViewWithTag<View>("ime-cand-expanded-$i")
        val row = cell(0).height
        scroll.scrollTo(0, 36 * row + 7)
        val anchor = cell(156)
        assertEquals(39 * row, anchor.top)
        scroll.scrollBy(0, row)
        assertSame(anchor, cell(156))
        assertFalse(scroll.isLayoutRequested)
        val y = scroll.scrollY
        fun touch(action: Int) {
            val event = android.view.MotionEvent.obtain(0, 0, action, 25f, 25f, 0)
            try { scroll.dispatchTouchEvent(event) } finally { event.recycle() }
        }
        touch(android.view.MotionEvent.ACTION_DOWN)
        strip.submit(items, "woxiangqu")
        assertFalse(scroll.isLayoutRequested)
        layout(root)
        assertEquals(151 * row, scroll.getChildAt(0).height)
        assertEquals(y, scroll.scrollY)
        assertEquals(39 * row - y, cell(156).top - scroll.scrollY)
        scroll.scrollTo(0, Int.MAX_VALUE / 2)
        assertEquals(150 * row, cell(600).top)
        assertEquals(151 * row, scroll.scrollY + scroll.height)
        touch(android.view.MotionEvent.ACTION_CANCEL)
    }

    @Test fun railAdvancesBeforeHanSelectionAndKeepsExplicitSplits() {
        for (draft in listOf("woxiangqu", "wo'xiang'qu", "我woxiangqu")) {
            val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
            strip.submit(listOf(ImeCandidateStrip.Item("我想去", {})))
            val root = strip.expandedView
            root.bind(draft)
            strip.findViewWithTag<View>("ime-cand-expand").performClick(); layout(root)
            val paths = mutableListOf<String?>()
            root.filter = { source, part -> assertEquals(draft, source); paths.add(part) }
            for (part in listOf("wo", "xiang", "qu")) {
                root.findViewWithTag<View>("ime-expanded-prefix-$part").performClick()
                root.bind(draft)
            }
            assertEquals(listOf("wo", "wo'xiang", "wo'xiang'qu"), paths)
            assertEquals("qu", ImePinyinRecall.remainder(draft, "wo'xiang"))
            assertNull(ImePinyinRecall.remainder(draft, "wo'qu"))
        }
    }

    @Test fun pagingButtonsMoveTheGridButNotTheRails() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit((0..150).map { ImeCandidateStrip.Item("候选$it", {}) })
        val root = strip.expandedView
        root.bind("nihao")
        strip.findViewWithTag<View>("ime-cand-expand").performClick(); layout(root)
        val scroll = root.findViewWithTag<android.widget.ScrollView>("ime-candidate-expanded-scroll")
        val left = root.findViewWithTag<View>("ime-expanded-prefix-ni")
        val right = root.findViewWithTag<View>("ime-expanded-down")
        val fixed = left.top to right.top
        fun page(key: View) {
            key.performClick()
            org.robolectric.shadows.ShadowSystemClock.advanceBy(java.time.Duration.ofSeconds(1))
            scroll.computeScroll(); layout(root)
            assertEquals(fixed, left.top to right.top)
        }
        page(right); assertTrue(scroll.scrollY > 0)
        page(root.findViewWithTag("ime-expanded-up")); assertEquals(0, scroll.scrollY)
    }

    @Test fun railDragBeyondSlopDoesNotAdvanceSyllableButSubSlopTapDoes() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit(listOf(ImeCandidateStrip.Item("西安安", {})))
        val root = strip.expandedView
        root.bind("xianan")
        strip.findViewWithTag<View>("ime-cand-expand").performClick(); layout(root)
        val choices = mutableListOf<String?>()
        root.filter = { draft, part -> assertEquals("xianan", draft); choices.add(part) }
        val rail = requireNotNull(root.findViewWithTag<View>("ime-expanded-prefix-xi"))
        assertTrue(rail.width > 40)
        val y = rail.height / 2f
        fun send(action: Int, at: Long, x: Float) {
            android.view.MotionEvent.obtain(at, at, action, x, y, 0).let {
                try { rail.onTouchEvent(it) } finally { it.recycle() }
            }
        }
        // Horizontal swipe starting on the rail and releasing still inside
        // it must not advance the syllable cursor.
        send(android.view.MotionEvent.ACTION_DOWN, 0, 8f)
        send(android.view.MotionEvent.ACTION_MOVE, 16, rail.width - 8f)
        send(android.view.MotionEvent.ACTION_UP, 32, rail.width - 8f)
        assertTrue(choices.toString(), choices.isEmpty())
        // A sub-slop press still taps through exactly once. This detached
        // hierarchy (no activity/window) never completes View's own
        // pressed->click cycle on UP, so drive the real touch listener
        // with a sub-slop press and then the same performClick the
        // framework would post on UP; the expired flag is shared, so a
        // stale expired press would still be rejected here. The drag
        // above already proved the listener expires past slop (its UP
        // produced no choice despite ending inside the button).
        val railNow = requireNotNull(root.findViewWithTag<View>("ime-expanded-prefix-xi"))
        assertTrue(railNow.width > 40)
        val yNow = railNow.height / 2f
        fun sendNow(action: Int, at: Long, x: Float) {
            android.view.MotionEvent.obtain(at, at, action, x, yNow, 0).let {
                try { railNow.onTouchEvent(it) } finally { it.recycle() }
            }
        }
        val cx = railNow.width / 2f
        sendNow(android.view.MotionEvent.ACTION_DOWN, 100, cx)
        sendNow(android.view.MotionEvent.ACTION_MOVE, 108, cx + 2f)
        sendNow(android.view.MotionEvent.ACTION_UP, 116, cx + 2f)
        railNow.performClick()
        assertEquals(listOf("xi"), choices)
    }

    @Test fun finalSyllableCanBeReplacedAndDeleteUnwindsLocksBeforeEditing() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit(listOf(ImeCandidateStrip.Item("我先", {})))
        val root = strip.expandedView
        root.bind("woxian")
        strip.findViewWithTag<View>("ime-cand-expand").performClick(); layout(root)
        val paths = mutableListOf<String?>()
        var deletes = 0
        root.filter = { source, path -> assertEquals("woxian", source); paths.add(path) }
        root.delete = { deletes++ }
        fun tap(id: String) = root.findViewWithTag<View>("ime-expanded-$id").performClick()
        tap("prefix-wo")
        tap("prefix-xian")
        tap("prefix-xi")
        tap("prefix-an")
        repeat(3) { tap("delete") }
        assertEquals(listOf("wo", "wo'xian", "wo'xi", "wo'xi'an", "wo'xi", "wo", null), paths)
        assertEquals(0, deletes)
        tap("delete")
        assertEquals(1, deletes)
    }

    @Test fun leftRailOffersLegalLeadingBoundariesAndClearsSelectionOnEdit() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit(listOf(ImeCandidateStrip.Item("西安", {})))
        val root = strip.expandedView
        root.bind("xian")
        strip.findViewWithTag<View>("ime-cand-expand").performClick(); layout(root)
        val choices = mutableListOf<String?>()
        root.filter = { draft, part -> assertEquals("xian", draft); choices.add(part) }
        val xi = root.findViewWithTag<View>("ime-expanded-prefix-xi")
        xi.performClick()
        val undo = root.findViewWithTag<View>("ime-expanded-undo-prefix")
        assertTrue(undo.isSelected)
        assertNotNull(root.findViewWithTag<View>("ime-expanded-prefix-an"))
        undo.performClick(); assertNull(root.findViewWithTag<View>("ime-expanded-undo-prefix"))
        root.findViewWithTag<View>("ime-expanded-prefix-xian").performClick()
        assertEquals(listOf("xi", null, "xian"), choices)
        root.bind("西an"); assertNull(root.findViewWithTag<View>("ime-expanded-prefix-xian"))
        assertNotNull(root.findViewWithTag<View>("ime-expanded-prefix-an"))
        assertEquals(listOf("ni", "n"), ImePinyinRecall.boundaries("ni'hao"))
    }

    @Test fun correctionsAreBoundedDeduplicatedAndDoNotDisplaceExactOrUseStaleResults() {
        val words = mapOf("nihao" to "你好", "xiexie" to "谢谢")
        for ((input, expected) in mapOf("nihaoo" to "你好", "xieixe" to "谢谢", "nuhao" to "你好")) {
            val queries = mutableListOf<String>()
            val rows = ImePinyinRecall.improve(input, listOf("原词"), { true }) { spelling ->
                queries += spelling
                CompletableFuture.completedFuture(listOfNotNull(words[spelling], words[spelling], "你", spelling))
            }.get()
            assertTrue(queries.toString(), queries.size <= 8)
            assertEquals(1, rows.count { it == expected })
            if (input == "nuhao") assertEquals("原词", rows.first())
        }
        assertEquals(listOf("你"), ImePinyinRecall.improve("nii", emptyList(), { true }) {
            CompletableFuture.completedFuture(if (it == "ni") listOf("你") else emptyList())
        }.get())
        val strong = listOf("你好", "拟好", "你号")
        assertEquals(strong, ImePinyinRecall.improve("nihao", strong, { true }) { error("strong recall") }.get())
        var valid = true
        val stale = ImePinyinRecall.improve("nihaoo", emptyList(), { valid }) {
            valid = false; CompletableFuture.completedFuture(listOf("你好"))
        }
        assertTrue(stale.get().isEmpty())
        for (input in listOf("ni'hao", "64426", "a".repeat(100), "你hao")) assertTrue(ImePinyinRecall.corrections(input).isEmpty())
    }
}
