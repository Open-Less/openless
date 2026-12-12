package com.openless.app.mainui.components

import android.app.Activity
import android.content.DialogInterface
import android.content.res.Configuration
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Looper
import android.text.TextUtils
import android.view.MotionEvent
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w320dp-h750dp-mdpi")
class NativeControlsTest {
    private fun layout(view: View, width: Int, height: Int) {
        view.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, width, view.measuredHeight)
    }
    private fun idle(ms: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))
    private fun labels() = DockLabels("Overview longo", "Historical records", "Vocabulary list", "Preferences", "Styles", "My style library", "Marketplace", "Translation")

    @Test fun switchAcceptsRealTouchAndKeyboardNotJustProgrammaticClicks() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val toggle = NativeSwitch(owner.get(), MainUiTheme.light())
            owner.get().setContentView(toggle)
            layout(toggle, 320, 56)
            var changes = 0
            toggle.setOnCheckedChangeListener { _, _ -> changes++ }
            assertTrue("CompoundButton has no clickable default style", toggle.isClickable)
            assertTrue(toggle.isFocusable)
            for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                val event = MotionEvent.obtain(0, 10, action, 285f, 28f, 0)
                assertTrue(toggle.dispatchTouchEvent(event)); event.recycle()
            }
            idle(200)
            assertTrue(toggle.isChecked); assertEquals(1, changes)
            toggle.isEnabled = false
            for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                val event = MotionEvent.obtain(300, 310, action, 285f, 28f, 0)
                toggle.dispatchTouchEvent(event); event.recycle()
            }
            idle(200)
            assertEquals(1, changes)
            toggle.isEnabled = true
            toggle.requestFocus()
            toggle.dispatchKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, android.view.KeyEvent.KEYCODE_DPAD_CENTER))
            toggle.dispatchKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_UP, android.view.KeyEvent.KEYCODE_DPAD_CENTER))
            idle(200)
            assertFalse(toggle.isChecked); assertEquals(2, changes)
        }
    }

    @Test fun fixedDockGeometryAtLargeFontAndAcrossAnimatedGroupSwitch() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val scaled = activity.createConfigurationContext(Configuration(activity.resources.configuration).apply { fontScale = 2f })
            val dock = FloatingMainDock(scaled, labels(), {}, {})
            activity.setContentView(FrameLayout(activity).apply { addView(dock, FrameLayout.LayoutParams(288, 62)) })
            fun buttons(side: Int) = (dock.getChildAt(side) as LinearLayout).let { row ->
                List(row.childCount) { row.getChildAt(it) as NativeDockItem }
            }
            layout(dock, 288, 62)
            val old = buttons(0)
            assertEquals(56, dock.height)
            assertEquals(56, dock.getChildAt(1).width)
            assertEquals(10, dock.getChildAt(1).left - dock.getChildAt(0).right)
            assertEquals(4, dock.getChildAt(0).paddingLeft)
            assertTrue(old.all { it.caption.maxLines == 1 && it.caption.ellipsize == TextUtils.TruncateAt.END && it.height == 56 })
            dock.bind(MainDestination.STYLE, StyleSection.MY_STYLES)
            layout(dock, 288, 62)
            val incoming = buttons(0)
            assertEquals(4, incoming.size)
            assertSame(old.first(), incoming.first())
            idle(270)
            assertTrue(incoming.all { it.isEnabled && it.caption.maxLines == 1 && it.height == 56 })
            assertEquals("My style library", incoming.single { it.isSelected }.text.toString())
            dock.bind(MainDestination.OVERVIEW)
            layout(dock, 288, 62); idle(260)
            assertSame(old.first(), buttons(0).first())
        }
    }

    @Test fun unrelatedLayoutDoesNotInterruptSelectionLensSlide() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val dock = FloatingMainDock(activity, labels(), {}, {})
            activity.setContentView(FrameLayout(activity).apply { addView(dock, FrameLayout.LayoutParams(288, 62)) })
            layout(dock, 288, 62)
            fun lens() = org.robolectric.util.ReflectionHelpers.getField<android.animation.ValueAnimator?>(dock, "lens")
            dock.bind(MainDestination.VOCABULARY)
            val started = lens()
            assertNotNull(started)
            dock.requestLayout(); layout(dock, 288, 62)
            dock.bind(MainDestination.VOCABULARY)
            assertSame(started, lens())
            idle(360)
            assertNull(lens())
        }
    }

    @Test fun sheetPickerCommitsOnlyOnExplicitDoneAndCustomControlsRetainNativeInput() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val theme = MainUiTheme.light()
            val picks = mutableListOf<Int>()
            val picker = NativeOptionPicker(activity, "Provider", listOf("One", "Two"), theme, selected = { picks += it })
            val field = NativeTextField(activity, theme)
            val toggle = NativeSwitch(activity, theme)
            val slider = NativeSlider(activity, theme).apply { max = 72 }
            activity.setContentView(LinearLayout(activity).apply {
                orientation = LinearLayout.VERTICAL
                listOf(picker, field, toggle, slider).forEach { addView(it, LinearLayout.LayoutParams(-1, -2)) }
            })
            idle(16)
            assertTrue(field.background is StateListDrawable)
            assertFalse(field.isSaveEnabled)
            field.setText("Edited"); assertEquals("Edited", field.text.toString())
            toggle.performClick(); assertTrue(toggle.isChecked)
            layout(slider, 288, 48)
            for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                val event = MotionEvent.obtain(0, 0, action, 226f, 24f, 0)
                slider.dispatchTouchEvent(event); event.recycle()
            }
            assertTrue(slider.progress > 36)
            picker.performClick(); idle(24)
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            sheet.listView.performItemClick(sheet.listView.getChildAt(1), 1, 1)
            assertTrue(picks.isEmpty())
            sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle(24)
            assertEquals(listOf(1), picks)
            assertTrue(picker.text.startsWith("Two"))
            assertFalse(sheet.isShowing)
            NativeToast.show(activity, "Copied", theme)
            val root = activity.findViewById<FrameLayout>(android.R.id.content)
            val banner = root.getChildAt(root.childCount - 1)
            assertTrue(banner.background is LayerDrawable)
            assertFalse(banner.isClickable)
            assertFalse(banner.isFocusable)
            assertTrue((banner.layoutParams as FrameLayout.LayoutParams).topMargin >= activity.dp(56))
            NativeToast.show(activity, "Saved", theme)
            assertNull(banner.parent)
            assertEquals(2, root.childCount)
            idle(2400)
            assertNull(banner.parent)
        }
    }
}
