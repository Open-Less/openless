package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
@org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
class ImeSevenPolishTest {
    private fun layout(v: View, w: Int = 1080, h: Int = 900) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }
    @Test fun chineseUppercaseLabelsKeepLowercasePinyinAndShiftBecomesSeparator() {
        for (letterCase in ImeLetterCase.entries) {
            val idle = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, letterCase, "Return").flatten()
            val q = idle.single { it.id == "letters_r1_c1" }
            assertEquals("Q", q.label); assertEquals(ImeKeyAction.Text("q"), q.action)
            assertEquals(ImeKeyAction.Shift, idle.single { it.id == "shift" }.action)
            val active = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, letterCase, "Return", true).flatten()
            assertEquals(ImeKeyAction.Text("'"), active.single { it.id == "syllable_separator" }.action)
            assertEquals("分词", active.single { it.id == "syllable_separator" }.label)
            assertEquals(1, active.count { it.action == ImeKeyAction.Language })
        }
    }
    @Test fun numbersAreLanguageNeutralWithRightHandThreeByThreeGrid() {
        for (language in ImeTypingLanguage.entries) {
            val rows = ImeKeyboardLayouts.rows(ImeKeyboardLayer.NUMBERS, language, ImeLetterCase.LOWER, "Done")
            assertEquals(listOf(listOf("1","2","3"), listOf("4","5","6"), listOf("7","8","9")), rows.take(3).map { it.subList(1, 4).map { k -> k.label } })
            assertEquals("0", rows.last()[2].label)
            assertFalse(rows.flatten().any { it.action == ImeKeyAction.Language })
            assertEquals("回车", rows.flatten().single { it.action == ImeKeyAction.Enter }.label)
        }
    }
    @Test fun independentPinyinPillEditsAtTappedOffsetAndLogoReturnsWhenIdle() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val palette = ImePalette.resolve(false)
            val header = ImeKeyboardHeader(c, palette, View(c), null, {}, {}, {}, {})
            var cursor = -1; var rawCommits = 0
            val actions = mutableListOf<ImeKeyAction>()
            val panel = ImeTypingPanel(c, palette, header, { actions += it }, {}, { false }, {},
                onPreeditCursor = { cursor = it; true }, onCommitRawPreedit = { rawCommits++ })
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "Return", false)
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好", {})), "nihao"); imePresentationFrame(); layout(panel)
            val pill = panel.findViewWithTag<View>("ime-preedit-pill")
            val label = panel.findViewWithTag<TextView>("ime-cand-preedit")
            val strip = panel.findViewWithTag<View>("ime-candidate-strip")
            assertEquals(View.VISIBLE, pill.visibility)
            assertTrue(pill.bottom <= (strip.parent as View).top)
            assertEquals(0, (strip.layoutParams as FrameLayout.LayoutParams).marginStart)
            assertEquals(View.GONE, header.findViewWithTag<View>("ime-toolbar-more").visibility)
            val x = label.paddingLeft + label.paint.measureText("ni") + 1f
            for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                val event = MotionEvent.obtain(0, 20, action, x, label.height / 2f, 0)
                label.dispatchTouchEvent(event); event.recycle()
            }
            assertEquals(2, cursor); assertEquals(0, rawCommits)
            panel.findViewWithTag<View>("ime-key-syllable_separator").performClick()
            assertEquals(ImeKeyAction.Text("'"), actions.last())
            panel.submitCandidates(emptyList(), null); imePresentationFrame(); layout(panel)
            assertEquals(View.INVISIBLE, pill.visibility)
            assertEquals(View.VISIBLE, header.findViewWithTag<View>("ime-toolbar-more").visibility)
            assertNotNull(panel.findViewWithTag<View>("ime-key-shift"))
        }
    }
    @Test fun floatingScalesEntireHierarchyAndTouchCoordinatesTogether() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get(); val prefs = c.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().putString("ime_keyboard_form", "Floating").putInt("ime_floating_width_dp", 300).putInt("ime_floating_height_dp", 240).commit()
            var clicks = 0
            val content = LinearLayout(c).apply { orientation = LinearLayout.VERTICAL }
            val key = TextView(c).apply { text = "Q"; textSize = 24f; setPadding(12, 8, 12, 8); setOnClickListener { clicks++ } }
            content.addView(key, LinearLayout.LayoutParams(-1, 300))
            val shell = ImeFlexShell(c, content); c.setContentView(shell); imePresentationFrame(); layout(shell)
            val before = shell.touchBounds()
            assertEquals(before.width().toFloat() / content.width, content.scaleX, .001f)
            assertEquals(before.height().toFloat() / content.height, content.scaleY, .001f)
            val x = before.exactCenterX(); val y = before.top + before.height() * .5f
            for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                val event = MotionEvent.obtain(0, 20, action, x, y, 0)
                shell.dispatchTouchEvent(event); event.recycle()
            }
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals(1, clicks)
            prefs.edit().putInt("ime_floating_width_dp", 360).putInt("ime_floating_height_dp", 320).commit(); layout(shell)
            assertTrue(shell.touchBounds().width() > before.width())
            assertTrue(shell.touchBounds().height() > before.height())
            assertEquals(24f * c.resources.displayMetrics.scaledDensity, key.textSize, .01f)
            prefs.edit().putString("ime_keyboard_form", "Normal").commit(); layout(shell)
            assertEquals(1f, content.scaleX); assertEquals(1f, content.scaleY)
        }
    }
    @Test fun toolTilesAreSmallerSpacedAndUseFlatRoundedCardsInFourColumns() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{})
            c.setContentView(panel);header.onTools?.invoke();layout(panel)
            val tools=panel.findViewWithTag<ViewGroup>("ime-tools-panel")
            val pager=tools.findViewWithTag<ImeToolPager>("ime-tool-pager")
            pager.showPage(0,false)
            tools.visibility=View.VISIBLE; layout(panel)
            val page=pager.findViewWithTag<ViewGroup>("ime-tool-page-0")
            val row=page.getChildAt(0) as ViewGroup
            val slot=row.getChildAt(0) as ViewGroup
            val tile=slot.getChildAt(0)
            val density=c.resources.displayMetrics.density
            assertEquals(4,row.childCount)
            assertTrue(tile.width > 0)
            val gap = (12*density).toInt()
            assertTrue(tile.width <= (78*density).toInt() - gap)
            assertEquals(gap, slot.width-tile.width)
            assertEquals(tile.width, tile.height)
            assertEquals(gap, row.height-tile.height)
            val last = row.getChildAt(3)
            assertEquals(row.width.toFloat(), (slot.left + last.right).toFloat(), 1f)
            repeat(row.childCount) { index ->
                val cell = row.getChildAt(index) as ViewGroup
                assertTrue(cell.left >= 0 && cell.right <= row.width)
                if (index > 0) assertTrue(row.getChildAt(index-1).right <= cell.left)
                val card = cell.getChildAt(0)
                assertTrue(card.isShown && card.isEnabled && card.isClickable)
                assertTrue(card.left >= 0 && card.top >= 0 && card.right <= cell.width && card.bottom <= cell.height)
                assertEquals(card.width,card.height)
                val bounds = android.graphics.Rect(0,0,card.width,card.height)
                panel.offsetDescendantRectToMyCoords(card,bounds)
                assertTrue(bounds.left >= 0 && bounds.top >= 0 && bounds.right <= panel.width && bounds.bottom <= panel.height)
                assertEquals(0f,card.elevation,0f)
                val inset = card.background as android.graphics.drawable.InsetDrawable
                val padding = android.graphics.Rect()
                inset.getPadding(padding)
                val edge = (3*density).toInt()
                assertEquals(android.graphics.Rect(edge,edge,edge,edge),padding)
                val background = inset.drawable as android.graphics.drawable.GradientDrawable
                assertEquals(android.graphics.drawable.GradientDrawable.RECTANGLE,background.shape)
                assertEquals((12*density).toInt().toFloat(),background.cornerRadius,0f)
                assertEquals(0xFFF7F7F7.toInt(),background.color!!.defaultColor)
            }
        }
    }
}
