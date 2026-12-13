package com.openless.app

import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import org.robolectric.util.ReflectionHelpers.getField
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@LooperMode(LooperMode.Mode.PAUSED)
class ImeBatchThreeRenderingTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private fun key(text: String, size: Float = 20f) = ImeNaturalWidthCache.Key(
        text, null, size, 1f, 0f, 0f, "zh-CN", null, 0, 0)
    private fun layout(view: View, height: Int = 400) {
        view.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, 1080, height)
    }
    private fun frame() = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(96))
    private fun touch(view: View, action: Int) {
        MotionEvent.obtain(0, 10, action, 15f, 15f, 0).let { view.dispatchTouchEvent(it); it.recycle() }
    }

    @Test fun lruHonorsEntryAndByteBoundsAndAccessOrderAndBypassesHugeText() {
        val cache = ImeNaturalWidthCache(2, 1024)
        var measures = 0
        fun width(text: String) = cache.width(key(text)) { measures++; 10f }
        width("a"); width("b"); width("a"); width("c"); width("a")
        assertEquals(3, measures)
        width("b"); assertEquals(4, measures)
        repeat(600) { width("字".repeat(80) + it) }
        assertTrue(cache.size <= 2); assertTrue(cache.bytes <= 1024)
        val size = cache.size
        width("x".repeat(2000)); assertEquals(size, cache.size)
        cache.clear(); assertEquals(0, cache.bytes); assertEquals(0, cache.size)
        val defaults = ImeNaturalWidthCache()
        repeat(2000) { defaults.width(key("$it")) { 10f } }
        assertEquals(512, defaults.size); assertTrue(defaults.bytes <= 256 * 1024)
    }

    @Test fun fontShapingFieldsDoNotAlias() {
        val cache = ImeNaturalWidthCache()
        val base = key("👩‍💻אב𠀀")
        val variants = listOf(base, base.copy(sizePx = 24f), base.copy(typeface = "bold"),
            base.copy(letterSpacing = .1f), base.copy(locales = "ar"), base.copy(direction = 4),
            base.copy(features = "kern"), base.copy(scaleX = 2f), base.copy(skewX = .2f))
        variants.forEachIndexed { index, k -> assertEquals(index.toFloat(), cache.width(k) { index.toFloat() }) }
        assertEquals(variants.size, cache.size)
    }

    @Test fun leaseIsLatestWinsAndCancelDropsPendingWithoutGrantingSelection() {
        val lease = ImeDisplayLease<Int>()
        assertEquals(1, lease.offer(1))
        lease.begin(); repeat(1000) { assertNull(lease.offer(it)) }
        assertEquals(999, lease.release()); assertNull(lease.release())
        lease.begin(); lease.offer(3); lease.cancel(); assertNull(lease.release())
    }

    @Test fun ringHasStableChronologyAndNumericOnlyPayloads() {
        val trace = ImeUiTrace(3)
        repeat(10) { trace.record(ImeUiTrace.Event.TOUCH_DOWN, it.toLong(), it.toLong() * 10) }
        assertEquals(listOf(7L, 8L, 9L), trace.snapshot().map { it.value })
        assertEquals(listOf(70L, 80L, 90L), trace.snapshot().map { it.timeNs })
        trace.clear(); assertTrue(trace.snapshot().isEmpty())
    }

    @Test fun identicalKeyboardAndPressesKeepStaticRevisionsAndGeometry() {
        val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
        fun render() = panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Enter", false)
        render(); layout(panel, 960)
        val grid = getField<ViewGroup>(panel, "grid")
        val first = grid.getChildAt(0)
        val revision = getField<Long>(first, "visualRevision")
        val geometry = panel.geometryStamp
        val style = panel.styleStamp
        val bitmap = Bitmap.createBitmap(1080, 960, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        first.draw(canvas)
        val fitted = getField<Long>(first, "fittedRevision")
        repeat(100) { render(); first.isPressed = it % 2 == 0; first.draw(canvas) }
        assertEquals(revision, getField<Long>(first, "visualRevision"))
        assertEquals(fitted, getField<Long>(first, "fittedRevision"))
        assertEquals(geometry, panel.geometryStamp); assertEquals(style, panel.styleStamp)
        assertFalse(grid.isLayoutRequested)
        bitmap.recycle()
    }

    @Test fun expandedGridIsLazyAndAllThousandCandidatesRemainReachableThroughBoundedScrollWindows() {
        val strip = ImeCandidateStrip(context, ImePalette.resolve(false), false)
        layout(strip)
        val items = List(1000) { index -> ImeCandidateStrip.Item("词$index", {}) }
        strip.submit(items)
        assertFalse(getField<Boolean>(strip, "expandedCreated"))
        assertTrue(getField<List<*>>(strip, "rowSlots").size <= 128)
        strip.findViewWithTag<View>("ime-cand-expand").performClick()
        layout(strip.expandedView, 280)
        val firstSlots = getField<List<*>>(strip, "expandedSlots").size
        assertTrue(firstSlots in 1..128)
        val scroll = strip.expandedView.findViewWithTag<android.widget.ScrollView>("ime-candidate-expanded-scroll")
        for (y in 0..12000 step 250) {
            scroll.scrollTo(0, y); layout(scroll, 280)
            assertTrue(getField<List<*>>(strip, "expandedSlots").size <= 128)
            assertTrue(strip.widthCache.size <= 512)
            assertTrue(strip.widthCache.bytes <= 256 * 1024)
        }
        scroll.scrollTo(0, Int.MAX_VALUE); layout(scroll, 280)
        assertNotNull(strip.expandedView.findViewWithTag<View>("ime-cand-expanded-999"))
        scroll.scrollTo(0, 0); layout(scroll, 280)
        assertNotNull(strip.expandedView.findViewWithTag<View>("ime-cand-expanded-0"))
        strip.trimRenderCaches(); assertTrue(strip.widthCache.size <= 128)
        strip.closeExpanded(); strip.trimRenderCaches(); assertEquals(0, strip.widthCache.size)
    }

    @Test fun downAndScrollDeferSnapshotsUntilSafeBoundaryAndNeverRetargetClick() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        try {
            val host = FrameLayout(activity); activity.setContentView(host)
            val strip = ImeCandidateStrip(activity, ImePalette.resolve(false), false)
            host.addView(strip, FrameLayout.LayoutParams(1080, 100))
            var chosen = ""
            strip.submit(listOf(ImeCandidateStrip.Item("old", { chosen = "old" }))); frame(); layout(strip, 100)
            touch(strip, MotionEvent.ACTION_DOWN)
            repeat(30) { i -> strip.submit(listOf(ImeCandidateStrip.Item("new$i", { chosen = "new$i" }))) }
            frame()
            assertEquals("old", strip.findViewWithTag<TextView>("ime-cand-0").text.toString())
            touch(strip, MotionEvent.ACTION_UP); frame()
            assertNotEquals("new29", chosen)
            assertEquals("new29", strip.findViewWithTag<TextView>("ime-cand-0").text.toString())
            touch(strip, MotionEvent.ACTION_DOWN)
            strip.submit(listOf(ImeCandidateStrip.Item("cancelled", {})))
            host.removeView(strip); host.addView(strip); frame()
            assertEquals("new29", strip.findViewWithTag<TextView>("ime-cand-0").text.toString())
        } finally { activity.finish() }
    }

    @Test fun semanticThemesAndLazyInkShellReleaseAreDeterministic() {
        for (dark in listOf(false, true)) {
            val tokens = ImeSemanticTokens.resolve(dark)
            assertEquals(ImePalette.resolve(dark), tokens.palette)
            assertNotEquals(tokens.keyboardSurface, tokens.primaryLabel)
        }
        val ink = ImeLazyInkOverlay(context) {}
        layout(ink)
        assertNull(ink.content); ink.reset(); ink.setInk(emptyList()); assertNull(ink.content)
        ink.setInk(listOf(listOf(.1f to .2f)))
        assertNotNull(ink.content)
        ink.release(); assertNull(ink.content); assertEquals(0, ink.childCount)
    }
}
