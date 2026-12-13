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
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), header, { actions.add(it) }, {}, { false }, {})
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
        assertEquals(listOf("返回", "删除", "全字", "上翻", "下翻"), (0 until rail.childCount).map { (rail.getChildAt(it) as TextView).text.toString() })
        assertTrue((1..4).all { rail.getChildAt(it).top == rail.getChildAt(it-1).bottom })
        fun cell(index: Int) = body.findViewWithTag<TextView>("ime-cand-expanded-$index")
        val first = cell(0)
        assertTrue((0..3).all { cell(it).top == first.top && cell(it).left == it * first.width })
        assertEquals(first.bottom, cell(4).top)
        assertNull(first.background.current)
        first.isPressed = true; assertNotNull(first.background.current); first.isPressed = false
        rail.getChildAt(2).performClick()
        assertNull(cell(0)); assertEquals("你", cell(1).text.toString())
        rail.getChildAt(2).performClick(); assertNotNull(cell(0))
        rail.getChildAt(1).performClick(); assertEquals(listOf(ImeKeyAction.Backspace), actions)
        show("niha"); assertEquals(View.VISIBLE, body.visibility); assertNull(cell(0))
        show("niha", "你哈"); assertEquals("你哈", cell(0).text.toString())
        rail.getChildAt(0).performClick(); assertEquals(View.VISIBLE, toolbar.visibility)
        panel.findViewWithTag<View>("ime-cand-expand").performClick()
        show(null); assertEquals(View.GONE, body.visibility)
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

    @Test fun leftRailOffersLegalLeadingBoundariesAndClearsSelectionOnEdit() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit(listOf(ImeCandidateStrip.Item("西安", {})))
        val root = strip.expandedView
        root.bind("xian")
        strip.findViewWithTag<View>("ime-cand-expand").performClick(); layout(root)
        val choices = mutableListOf<String?>()
        root.filter = { draft, part -> assertEquals("xian", draft); choices.add(part) }
        val xi = root.findViewWithTag<View>("ime-expanded-prefix-xi")
        xi.performClick(); assertTrue(xi.isSelected)
        xi.performClick(); assertFalse(xi.isSelected)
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
