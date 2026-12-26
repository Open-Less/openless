package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = Application::class)
class ImeClipboardDictionaryStateTest {
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()

    @Test fun historyShowsTabsButKeepsCardActionsHiddenUntilSwipe() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val panel = ImeClipboardPanel(c, ImePalette.resolve(false), View(c), false, {}, { _, _, _ -> })
            c.setContentView(panel)
            panel.render(1, listOf("word"))
            assertEquals(listOf("ime-tab-clips", "ime-tab-phrases", "ime-clip-item-0"),
                all(panel).filter { it.isClickable && it.isShown }.map { it.tag })
            assertNull(panel.findViewWithTag<View>("ime-tab-phrases").background)
            val card = panel.findViewWithTag<View>("ime-clip-item-0")
            val row = card.parent as ImeSwipeCard
            val density = c.resources.displayMetrics.density
            row.measure(View.MeasureSpec.makeMeasureSpec((320 * density).toInt(), View.MeasureSpec.EXACTLY), 0)
            row.layout(0, 0, row.measuredWidth, row.measuredHeight)
            fun touch(action: Int, x: Float) {
                val event = MotionEvent.obtain(0, 10, action, x * density, 24 * density, 0)
                row.dispatchTouchEvent(event)
                event.recycle()
            }
            touch(MotionEvent.ACTION_DOWN, 200f)
            touch(MotionEvent.ACTION_MOVE, 176f)
            touch(MotionEvent.ACTION_UP, 176f)
            assertEquals(-168f * density, card.translationX, 1f)
            for (name in listOf("delete", "polish", "save")) {
                val icon = row.findViewWithTag<View>("ime-clip-$name-0")
                assertTrue(icon.isShown && !icon.contentDescription.isNullOrBlank())
            }
        }
    }

    @Test fun longPressOnlyOpensMenuAndEachStyleActionUsesFullEntry() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val text = "line one\nline two\nline three"
            val requests = mutableListOf<Pair<String, Boolean>>()
            val validity = mutableListOf<() -> Boolean>()
            val panel = ImeClipboardPanel(c, ImePalette.resolve(false), View(c), false,
                { fail("Long press must not paste") }, { value, choose, valid ->
                    requests += value to choose
                    validity += valid
                })
            c.setContentView(panel)
            panel.render(1, listOf(text))
            val card = panel.findViewWithTag<View>("ime-clip-item-0")
            assertTrue(card.performLongClick())
            assertTrue(requests.isEmpty())
            panel.findViewWithTag<View>("ime-clipboard-polish-default").performClick()
            assertEquals(listOf(text to false), requests)
            assertTrue(validity.single()())
            assertTrue(card.performLongClick())
            assertFalse(validity.single()())
            panel.findViewWithTag<View>("ime-clipboard-polish-choose").performClick()
            assertEquals(listOf(text to false, text to true), requests)
            assertTrue(validity.last()())
            panel.render(2, emptyList())
            assertFalse(validity.last()())
            assertFalse(card.isAttachedToWindow)
        }
    }
}
