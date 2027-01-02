package com.openless.app

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28], qualifiers = "xxhdpi")
class ImeToolbarCandidateGeometryTest {
    private fun layout(view: View, width: Int, height: Int = 162) {
        view.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, width, height)
    }

    @Test fun fourFixedSlotsAndHideFitAcrossWidthsThemesAndToolbarRefreshes() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            for (dark in listOf(false, true)) {
                var hides = 0
                val actions = mutableListOf<String>()
                val bar = ImeKeyboardHeader(c, ImePalette.resolve(dark), View(c), null, {}, {}, {}, { hides++ })
                bar.onToolbarAction = { actions += it }
                c.setContentView(bar)
                for (order in listOf("voice,polish,translation,settings", "settings,clipboard,voice,language", "settings,clipboard,numbers,language")) {
                    prefs.edit().clear().putString("ime_toolbar_hidden", "").putString("ime_toolbar_order", order).commit()
                    bar.refreshToolbar()
                    for (width in listOf(280, 540, 720, 1080, 1440)) {
                        layout(bar, width)
                        val slots = bar.findViewWithTag<LinearLayout>("ime-toolbar-fixed-slots")
                        val hide = bar.findViewWithTag<View>("ime-toolbar-hide")
                        assertEquals(4, slots.childCount)
                        assertEquals(View.VISIBLE, hide.visibility)
                        assertTrue(hide.left >= slots.right)
                        assertTrue(hide.right <= bar.width - bar.paddingRight)
                        assertEquals(hide.width, hide.height)
                        assertTrue(hide.width <= 36 * c.resources.displayMetrics.density)
                        var previousRight = 0
                        for (i in 0 until slots.childCount) {
                            val key = slots.getChildAt(i)
                            assertTrue(key.width > 0)
                            assertTrue("width=$width order=$order slot=$i", key.left >= previousRight)
                            assertTrue(key.right <= slots.width)
                            assertEquals(0f, (key.layoutParams as LinearLayout.LayoutParams).weight, 0f)
                            assertNotEquals("ime-toolbar-voice", key.tag)
                            assertEquals(key.height, key.width)
                            assertEquals(hide.width, key.width)
                            key.performClick()
                            assertEquals(key.tag.toString().removePrefix("ime-toolbar-"), actions.last())
                            previousRight = key.right
                        }
                        hide.performClick()
                        assertTrue(hides > 0)
                        bar.setCandidatesActive(true)
                        layout(bar, width)
                        assertEquals(View.GONE, hide.visibility)
                        bar.refreshToolbar()
                        assertEquals(View.GONE, hide.visibility)
                        bar.setCandidatesActive(false)
                        layout(bar, width)
                        assertTrue(hide.isShown)
                    }
                }
            }
        }
    }

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun candidateViewportClipsDrawingAndHitTargetsBeforeIndependentChevronSlot() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            for (dark in listOf(false, true)) {
                var selections = 0
                var expansions = 0
                val strip = ImeCandidateStrip(c, ImePalette.resolve(dark), false,
                    onExpansionChanged = { expansions++ })
                c.setContentView(strip)
                strip.submit((0..29).map { ImeCandidateStrip.Item("候选词测试$it", { selections++ }) },
                    null, displayFrame = true)
                for (width in listOf(280, 540, 720, 1080)) {
                    layout(strip, width)
                    val scroll = strip.findViewWithTag<HorizontalScrollView>("ime-candidate-horizontal-scroll")
                    val expand = strip.findViewWithTag<View>("ime-cand-expand")
                    assertSame(strip, expand.parent)
                    assertSame(strip, scroll.parent)
                    assertEquals(1f, (scroll.layoutParams as LinearLayout.LayoutParams).weight, 0f)
                    assertEquals((44 * c.resources.displayMetrics.density).toInt(), expand.width)
                    assertTrue(scroll.width > 0)
                    assertEquals(scroll.right, expand.left)
                    assertTrue(expand.right <= strip.width - strip.paddingRight)
                    assertTrue(strip.clipChildren && strip.clipToPadding)
                    assertTrue(scroll.clipChildren && scroll.clipToPadding)
                    // A child paints right through its viewport boundary if clipping regresses.
                    val row = scroll.getChildAt(0) as LinearLayout
                    for (i in 0 until row.childCount) (row.getChildAt(i) as? TextView)?.apply {
                        setTextColor(Color.MAGENTA)
                        setBackgroundColor(Color.MAGENTA)
                    }
                    for (offset in listOf(0, 137, row.width)) {
                        scroll.scrollTo(offset, 0)
                        val image = Bitmap.createBitmap(width, 162, Bitmap.Config.ARGB_8888)
                        strip.draw(Canvas(image))
                        for (x in expand.left until expand.right) for (y in 0 until image.height) {
                            assertNotEquals("Candidate paint in expand slot at $x,$y", Color.MAGENTA, image.getPixel(x, y))
                        }
                        image.recycle()
                    }
                    scroll.scrollTo(0, 0)
                    val first = strip.findViewWithTag<View>("ime-cand-0")
                    val bounds = Rect()
                    assertTrue("width=$width first=${first.left},${first.top},${first.width},${first.height} scroll=${scroll.width},${scroll.height} offset=${scroll.scrollX} row=${row.width},${row.height}", first.getGlobalVisibleRect(bounds))
                    assertTrue(bounds.right <= scroll.right)
                    fun tap(x: Float, y: Float) {
                        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                            val event = MotionEvent.obtain(0, 10, action, x, y, 0)
                            strip.dispatchTouchEvent(event)
                            event.recycle()
                        }
                        shadowOf(Looper.getMainLooper()).idle()
                    }
                    val previousSelections = selections
                    tap(scroll.left + minOf(first.width, scroll.width) / 2f, strip.height / 2f)
                    assertEquals(previousSelections + 1, selections)
                    assertEquals(0, expansions)
                    tap(expand.left + expand.width / 2f, strip.height / 2f)
                    assertEquals(previousSelections + 1, selections)
                    assertEquals(1, expansions)
                    strip.closeExpanded()
                    expansions = 0
                }
            }
        }
    }
}
