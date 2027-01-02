package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeP2OptimizationTest {
    private val context get() = RuntimeEnvironment.getApplication()
    private fun descendants(view: View): Int = 1 + if (view is ViewGroup)
        (0 until view.childCount).sumOf { descendants(view.getChildAt(it)) } else 0

    @Test fun unopenedVoiceAndToolsStayAbsentAndOpenedContentIsReusedFor100Cycles() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val header = ImeKeyboardHeader(owner.get(), ImePalette.resolve(false), View(owner.get()), null, {}, {}, {}, {})
            val panel = ImeTypingPanel(owner.get(), ImePalette.resolve(false), header, {}, {}, { false }, {})
            owner.get().setContentView(panel)
            panel.renderVoice("idle", false, false)
            assertNull(panel.findViewWithTag<View>("ime-voice-sheet"))
            assertNull(panel.findViewWithTag<View>("ime-tool-pager"))
            panel.renderVoice("recording", true, false, .5f)
            val sheet = panel.findViewWithTag<View>("ime-voice-sheet")
            assertNotNull(sheet)
            panel.renderVoice("idle", false, false)
            header.onTools?.invoke()
            val pager = panel.findViewWithTag<ImeToolPager>("ime-tool-pager")
            assertNotNull(pager)
            assertEquals(4, pager.pageCount)
            assertEquals(pager.pageCount, pager.createdPageCount)
            val baseline = descendants(panel)
            val created = panel.uiTrace.total(ImeUiTrace.Event.VIEW_CREATE)
            repeat(100) {
                panel.closeTransientUi()
                panel.visibility = View.GONE
                panel.trimRenderCaches(true)
                panel.visibility = View.VISIBLE
                panel.renderVoice("recording", true, false, .5f)
                panel.renderVoice("idle", false, false)
                header.onTools?.invoke()
                assertSame(sheet, panel.findViewWithTag<View>("ime-voice-sheet"))
                assertSame(pager, panel.findViewWithTag<View>("ime-tool-pager"))
                assertEquals(baseline, descendants(panel))
                assertEquals(created, panel.uiTrace.total(ImeUiTrace.Event.VIEW_CREATE))
            }
        }
    }

    @Test fun toolTileFactoriesRunOnceAtPagerCreationAcrossPageChanges() {
        val calls = IntArray(17)
        val pager = ImeToolPager(context, ImePalette.resolve(false), 17, { index ->
            calls[index]++; View(context)
        })
        // Three common pages and two option pages are prepared before the first swipe.
        assertEquals(5, pager.pageCount)
        assertEquals(pager.pageCount, pager.createdPageCount)
        assertEquals(17, pager.createdTileCount)
        assertTrue(calls.all { it == 1 })
        repeat(100) {
            pager.showPage(1, false)
            pager.showPage(0, false)
        }
        assertEquals(17, calls.sum())
        pager.showPage(2, false)
        assertEquals(17, calls.sum())
        assertTrue(calls.all { it == 1 })
    }

    @Test fun programmaticPageChangeRevokesDownTargetBeforeInstantGeometryChange() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            var clicks = 0
            lateinit var tile: View
            val pager = ImeToolPager(owner.get(), ImePalette.resolve(false), 9, { index ->
                View(owner.get()).apply {
                    setOnClickListener { clicks++ }
                    if (index == 0) tile = this
                }
            })
            owner.get().setContentView(pager)
            pager.measure(View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(250, View.MeasureSpec.EXACTLY))
            pager.layout(0, 0, 400, 250)
            val bounds = android.graphics.Rect(0, 0, tile.width, tile.height)
            pager.scroll.offsetDescendantRectToMyCoords(tile, bounds)
            fun send(action: Int) {
                val event = MotionEvent.obtain(0, 10, action, bounds.exactCenterX(), bounds.exactCenterY(), 0)
                try { pager.scroll.dispatchTouchEvent(event) } finally { event.recycle() }
            }
            send(MotionEvent.ACTION_DOWN)
            pager.showPage(1, false)
            send(MotionEvent.ACTION_UP)
            assertEquals(0, clicks)
            assertFalse(tile.isPressed)
            assertEquals(1, pager.selectedPage)
        }
    }

    @Test fun chipAndFiltersReuseViewsAndDrawablesAcross100Updates() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        var pasted = 0
        strip.setQuickChip("first", { pasted = 1 }, {})
        val chip = strip.findViewWithTag<TextView>("ime-cand-quick-chip")
        val parent = chip.parent
        repeat(100) { index ->
            strip.setQuickChip(null, {}, {})
            strip.trimRenderCaches()
            strip.setQuickChip("next-$index", { pasted = index + 2 }, {})
            assertSame(chip, strip.findViewWithTag<View>("ime-cand-quick-chip"))
            assertSame(parent, chip.parent)
        }
        chip.performClick()
        assertEquals(101, pasted)
        assertEquals("next-99", chip.text.toString())
        strip.setSingleCharModeAvailable(true)
        strip.submit(listOf(ImeCandidateStrip.Item("单", {}), ImeCandidateStrip.Item("多字", {})), displayFrame = true)
        strip.findViewWithTag<View>("ime-cand-expand").performClick()
        val expanded = strip.expandedView as ViewGroup
        val mode = expanded.findViewWithTag<TextView>("ime-expanded-mode")
        assertEquals(View.VISIBLE, mode.visibility)
        assertEquals("全部", mode.text.toString())
        val modeBackground = mode.background
        repeat(100) {
            mode.performClick(); assertEquals("单字", mode.text.toString())
            mode.performClick(); assertEquals("全部", mode.text.toString())
            assertSame(modeBackground, mode.background)
            assertTrue(strip.widthCache.size <= 512)
            assertTrue(strip.widthCache.bytes <= 256 * 1024)
        }
    }

    @Test fun countersSurviveRingWrapAndNeverRetainPayloads() {
        val trace = ImeUiTrace(2)
        val scheduled = mutableListOf<() -> Unit>()
        val applied = mutableListOf<Int>()
        val mailbox = ImeFrameMailbox<Int>({ scheduled.add(it) }, { applied.add(it) }, trace)
        repeat(100) { mailbox.offer(it) }
        assertEquals(1, mailbox.pendingCount)
        scheduled.single().invoke()
        assertEquals(listOf(99), applied)
        assertEquals(100L, trace.total(ImeUiTrace.Event.SNAPSHOT_OFFER))
        assertEquals(99L, trace.total(ImeUiTrace.Event.SNAPSHOT_REPLACED))
        assertEquals(1L, trace.total(ImeUiTrace.Event.SNAPSHOT_APPLY))
        trace.cancel(ImeUiTrace.CancelReason.HIDDEN)
        trace.record(ImeUiTrace.Event.REPEAT_PENDING, 1)
        trace.record(ImeUiTrace.Event.REPEAT_PENDING, 0)
        assertEquals(1L, trace.cancellations(ImeUiTrace.CancelReason.HIDDEN))
        assertEquals(listOf(1L, 0L), trace.snapshot().map { it.value })
        trace.clear()
        assertTrue(trace.snapshot().isEmpty())
        assertEquals(0L, trace.total(ImeUiTrace.Event.SNAPSHOT_OFFER))
    }

    @Test fun measurementCountersTrackHitsMissesAndInvalidation() {
        val trace = ImeUiTrace()
        val cache = ImeNaturalWidthCache(trace = trace)
        val key = ImeNaturalWidthCache.Key("not in trace", null, 12f, 1f, 0f, 0f, "", null, 0, 0)
        assertEquals(42f, cache.width(key) { 42f })
        assertEquals(42f, cache.width(key) { error("cached") })
        cache.clear()
        assertEquals(1L, trace.total(ImeUiTrace.Event.MEASURE_HIT))
        assertEquals(1L, trace.total(ImeUiTrace.Event.MEASURE_MISS))
        assertEquals(1L, trace.total(ImeUiTrace.Event.MEASURE_INVALIDATE))
    }

    @Test fun twelveSemanticVariantsPreserveGeometryAndMotionOrdering() {
        for (dark in listOf(false, true)) for (gear in 0..2) for (reduced in listOf(false, true)) {
            val tokens = ImeSemanticTokens.resolve(dark)
            assertTrue(tokens.typography.bodySp > tokens.typography.captionSp)
            assertTrue(tokens.typography.candidateSp > 0)
            assertEquals(2, tokens.focus.strokeDp)
            assertTrue(tokens.disabled.alpha in 0f..1f)
            assertEquals(if (reduced) 0L else 180L, tokens.motion(reduced).durationMs)
            assertTrue(tokens.controlBackground(1f).isStateful)
            assertEquals(listOf(16f, 18.5f, 22f)[gear], tokens.typography.candidateSp(gear))
            for (surface in listOf(tokens.palette.key, tokens.palette.surface, tokens.palette.auxiliary)) {
                assertTrue(androidx.core.graphics.ColorUtils.calculateContrast(tokens.secondaryLabel, surface) >= 4.5)
                assertTrue(androidx.core.graphics.ColorUtils.calculateContrast(tokens.focus.color, surface) >= 3.0)
            }
            assertTrue(androidx.core.graphics.ColorUtils.calculateContrast(tokens.selectedLabel, tokens.selectedFill) >= 4.5)
        }
    }

    @Test fun reducedMotionKeepsCancellationBeforeFinalGeometryAndPageOrder() {
        val scale = android.animation.ValueAnimator::class.java.getDeclaredMethod("setDurationScale", Float::class.javaPrimitiveType)
        try {
            for (reduced in listOf(false, true)) {
                scale.invoke(null, if (reduced) 0f else 1f)
                val order = mutableListOf<String>()
                val panel = object : LinearLayout(context) {
                    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
                        if (event.actionMasked == MotionEvent.ACTION_CANCEL) order.add("cancel")
                        return true
                    }
                }
                val child = View(context)
                panel.addView(child)
                ImePanelMotion(panel, null).slide(120f)
                order.add("geometry")
                assertEquals(listOf("cancel", "geometry"), order)
                if (reduced) {
                    assertEquals(0f, panel.translationX)
                    assertFalse(ImeMotionGate.blocked(panel))
                }
                // Cancel the unattached animation to leave no gate behind in either mode.
                panel.animate().cancel()
                val created = mutableListOf<Int>()
                val pager = ImeToolPager(context, ImePalette.resolve(false), 9, { created.add(it); View(context) })
                pager.showPage(1)
                assertEquals((0..8).toList(), created)
                assertEquals(1, pager.selectedPage)
                pager.showPage(0, false)
            }
        } finally { scale.invoke(null, 1f) }
    }

    @Test fun trackedViewAndLayoutCountsRemainNumericAcrossTrim() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        strip.submit(listOf(ImeCandidateStrip.Item("one", {}), ImeCandidateStrip.Item("two", {})), displayFrame = true)
        strip.findViewWithTag<View>("ime-cand-expand").performClick()
        assertTrue(strip.uiTrace.total(ImeUiTrace.Event.VIEW_CREATE) >= 4)
        assertTrue(strip.uiTrace.total(ImeUiTrace.Event.REQUEST_LAYOUT) > 0)
        strip.trimRenderCaches()
        assertTrue(strip.uiTrace.total(ImeUiTrace.Event.VIEW_REMOVE) >= 2)
        assertTrue(strip.uiTrace.total(ImeUiTrace.Event.MEASURE_INVALIDATE) > 0)
    }

    @Test fun motionGateConsumesWholeStreamEvenWhenMotionEndsBeforeUp() {
        val content = LinearLayout(context)
        val child = View(context)
        content.addView(child)
        val shell = ImeFlexShell(context, content)
        var touches = 0
        child.setOnTouchListener { _, _ -> touches++; true }
        val ticket = ImeMotionGate.begin(child)
        assertTrue(ImeMotionGate.blocked(content))
        fun send(action: Int) {
            val event = MotionEvent.obtain(0, 0, action, 1f, 1f, 0)
            try { assertTrue(shell.dispatchTouchEvent(event)) } finally { event.recycle() }
        }
        send(MotionEvent.ACTION_DOWN)
        ImeMotionGate.end(child, ticket)
        send(MotionEvent.ACTION_UP)
        assertEquals(0, touches)
        assertFalse(ImeMotionGate.blocked(content))
        val newer = ImeMotionGate.begin(child)
        ImeMotionGate.end(child, ticket)
        assertTrue(ImeMotionGate.blocked(content))
        ImeMotionGate.end(child, newer)
    }
}
