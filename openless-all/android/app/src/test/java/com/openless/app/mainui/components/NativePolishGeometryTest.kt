package com.openless.app.mainui.components

import android.app.Activity
import android.content.DialogInterface
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.util.ReflectionHelpers
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w400dp-h800dp-mdpi")
class NativePolishGeometryTest {
    private fun layout(view: View, width: Int) {
        view.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
        view.layout(0, 0, width, view.measuredHeight)
    }
    @Test fun heroSeamsRebaseInBothDirectionsAndResizeKeepsLogicalPage() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val reported = mutableListOf<Int>()
            val pager = NativeLoopingHeroPager(activity, { reported += it }) { View(activity).apply { minimumHeight = 100 } }
            activity.setContentView(FrameLayout(activity).apply { addView(pager, FrameLayout.LayoutParams(288, 140)) })
            layout(pager, 288)
            val step = 300
            assertEquals(step, pager.scrollX)
            repeat(3) {
                pager.scrollTo(4 * step, 0)
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(120))
                assertEquals(0, pager.logicalPage); assertEquals(step, pager.scrollX)
                pager.scrollTo(0, 0)
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(120))
                assertEquals(2, pager.logicalPage); assertEquals(3 * step, pager.scrollX)
            }
            pager.layoutParams.width = 360
            layout(pager, 360)
            assertEquals(2, pager.logicalPage); assertEquals(3 * 372, pager.scrollX)
            assertTrue(reported.containsAll(listOf(0, 2)))
        }
    }
    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun indicatorPixelsAreCenteredBelowTheCardWithoutFontPadding() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val indicator = NativeHeroIndicators(owner.get(), MainUiTheme.light(), {}).apply { selectedPage = 1 }
            indicator.measure(View.MeasureSpec.makeMeasureSpec(288, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(28, View.MeasureSpec.EXACTLY))
            indicator.layout(0, 0, 288, 28)
            val bitmap = Bitmap.createBitmap(288, 28, Bitmap.Config.ARGB_8888)
            indicator.draw(Canvas(bitmap))
            val pixels = (0 until 28).flatMap { y -> (0 until 288).filter { x -> Color.alpha(bitmap.getPixel(x, y)) > 0 }.map { x -> x to y } }
            assertTrue(pixels.isNotEmpty())
            assertEquals(144f, (pixels.minOf { it.first } + pixels.maxOf { it.first } + 1) / 2f, 1f)
            assertEquals(14f, (pixels.minOf { it.second } + pixels.maxOf { it.second } + 1) / 2f, 1f)
            assertTrue(pixels.maxOf { it.first } - pixels.minOf { it.first } < 36)
            bitmap.recycle()
        }
    }
    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun dockPressAndSelectionCannotChangePixelsInTheOuterVerticalMargin() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val a = owner.get()
            val dock = FloatingMainDock(a, DockLabels("Home", "History", "Words", "Settings", "Style", "My styles", "Market", "Translate"), {}, {})
            a.setContentView(FrameLayout(a).apply { addView(dock, FrameLayout.LayoutParams(360, 56)) })
            layout(dock, 360)
            fun draw() = Bitmap.createBitmap(360, 56, Bitmap.Config.ARGB_8888).also { dock.draw(Canvas(it)) }
            val before = draw()
            val button = (dock.getChildAt(0) as LinearLayout).getChildAt(3)
            assertNull(button.stateListAnimator); assertEquals(0f, button.elevation)
            button.isPressed = true; button.drawableHotspotChanged(button.width / 2f, 0f)
            dock.bind(MainDestination.SETTINGS)
            val lens = ReflectionHelpers.getField<android.animation.ValueAnimator?>(dock, "lens")
            for (ms in 0L..180L step 30L) {
                lens?.currentPlayTime = ms
                val frame = draw()
                for (y in (0..3) + (52..55)) for (x in 0 until 360) assertEquals("feedback overflow at $x,$y", before.getPixel(x, y), frame.getPixel(x, y))
                dock.displayedLenses().forEach { assertTrue(dock.feedbackBounds(it.side).contains(it.bounds)) }
                frame.recycle()
            }
            before.recycle()
        }
    }
    @Test fun dockRapidRetargetingOnlyTranslatesAFixedSizeCapsuleAndRebindingDoesNotRestartIt() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val a = owner.get()
            val dock = FloatingMainDock(a, DockLabels("Home", "History", "Words", "Settings", "Style", "My styles", "Market", "Translate"), {}, {})
            a.setContentView(FrameLayout(a).apply { addView(dock, FrameLayout.LayoutParams(360, 56)) })
            layout(dock, 360)
            val initial = checkNotNull(dock.displayedLens())
            dock.bind(MainDestination.SETTINGS)
            var animation = ReflectionHelpers.getField<android.animation.ValueAnimator>(dock, "lens")
            animation.currentPlayTime = 60
            val before = checkNotNull(dock.displayedLens())
            dock.bind(MainDestination.VOCABULARY)
            assertEquals(before, dock.displayedLens())
            animation = ReflectionHelpers.getField(dock, "lens")
            dock.bind(MainDestination.VOCABULARY)
            dock.setDockVisible(true)
            layout(dock, 360)
            assertSame(animation, ReflectionHelpers.getField<android.animation.ValueAnimator>(dock, "lens"))
            for (ms in 0L..180L step 20L) {
                animation.currentPlayTime = ms
                val frame = checkNotNull(dock.displayedLens())
                assertEquals(initial.width(), frame.width(), 0.01f)
                assertEquals(initial.height(), frame.height(), 0.01f)
                assertEquals(4f, frame.top, 0.01f); assertEquals(52f, frame.bottom, 0.01f)
                assertTrue(dock.feedbackBounds(0).contains(frame))
            }
            dock.setDockVisible(false)
            assertNull(ReflectionHelpers.getField<android.animation.ValueAnimator?>(dock, "lens"))
        }
    }
    @Test fun dockTabsHaveNoRippleOrPressShadowAndUseOnlyTheHtmlSelectionTint() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val a = owner.get()
            val dock = FloatingMainDock(a, DockLabels("Home", "History", "Words", "Settings", "Style", "My styles", "Market", "Translate"), {}, {})
            a.setContentView(FrameLayout(a).apply { addView(dock, FrameLayout.LayoutParams(360, 56)) })
            layout(dock, 360)
            fun buttons() = (0 until dock.childCount).flatMap { side ->
                val row = dock.getChildAt(side) as LinearLayout
                (0 until row.childCount).map { row.getChildAt(it) }
            }
            buttons().forEach { assertNull(it.background); assertNull(it.stateListAnimator); assertEquals(0f, it.elevation) }
            assertEquals(0x24787880, ReflectionHelpers.getField<android.graphics.Paint>(dock, "lensPaint").color)
            dock.updateTheme(MainUiTheme.dark()); dock.bind(MainDestination.SETTINGS)
            buttons().forEach { it.isPressed = true; assertNull(it.background); assertEquals(0f, it.translationZ) }
            assertEquals(0x24ffffff, ReflectionHelpers.getField<android.graphics.Paint>(dock, "lensPaint").color)
        }
    }
    @Test fun wordEditorAndDestructiveSheetHaveDistinctPrototypeLayouts() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val a = owner.get(); val theme = MainUiTheme.light()
            val fields = NativeVocabularyEditorFields(a, theme, "OpenLess", "Phrase")
            val editor = NativeSheetDialog.Builder(a, theme).asWordEditor().setTitle("Add phrase").setView(fields)
                .setNegativeButton("Cancel", null).setPositiveButton("Save", null).show()
            assertEquals(Gravity.BOTTOM, editor.window!!.attributes.gravity)
            val cancel = editor.getButton(DialogInterface.BUTTON_NEGATIVE); val confirm = editor.getButton(DialogInterface.BUTTON_POSITIVE)
            assertSame(cancel.parent, confirm.parent)
            assertEquals("×", cancel.text.toString()); assertEquals("✓", confirm.text.toString())
            assertEquals(48, cancel.layoutParams.width); assertEquals(48, confirm.layoutParams.height)
            assertSame(fields.phrase.parent, fields.counter.parent)
            assertEquals(52, fields.phrase.minimumHeight)
            assertFalse(fields.phrase.isSaveEnabled)
            fun inputs(view: View): Int = (if (view is android.widget.EditText) 1 else 0) +
                if (view is android.view.ViewGroup) (0 until view.childCount).sumOf { inputs(view.getChildAt(it)) } else 0
            assertEquals(1, inputs(fields))
            editor.dismiss()
            val deletion = NativeSheetDialog.Builder(a, theme).asActionSheet().setTitle("Delete?")
                .setNegativeButton("Cancel", null).setPositiveButton("Delete", null).show()
            assertEquals(Gravity.BOTTOM, deletion.window!!.attributes.gravity)
            assertNotSame(deletion.getButton(DialogInterface.BUTTON_POSITIVE).parent, deletion.getButton(DialogInterface.BUTTON_NEGATIVE).parent)
            assertEquals(theme.danger, deletion.getButton(DialogInterface.BUTTON_POSITIVE).currentTextColor)
            deletion.dismiss()
        }
    }
}
