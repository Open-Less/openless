package com.openless.app.mainui.components

import android.app.Activity
import android.content.res.Configuration
import android.graphics.RectF
import android.os.Looper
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
import org.robolectric.util.ReflectionHelpers
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w400dp-h800dp-mdpi")
class FloatingMainDockGeometryTest {
    private val labels = DockLabels("首页", "历史记录", "词典", "设置", "风格", "我的风格", "风格市场", "翻译目标")
    private fun layout(dock: FloatingMainDock, width: Int) {
        // Keep the attached parent's next traversal at this width too; advancing the
        // looper must not silently resize a manually laid-out dock back to MATCH_PARENT.
        dock.layoutParams?.let { params ->
            if (params.width != width) { params.width = width; dock.layoutParams = params }
        }
        dock.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
        dock.layout(0, 0, width, dock.measuredHeight)
    }
    private fun items(dock: FloatingMainDock) = (0 until dock.childCount).flatMap { side ->
        val row = dock.getChildAt(side) as LinearLayout
        (0 until row.childCount).map { row.getChildAt(it) as NativeDockItem }
    }
    private fun near(expected: Float, actual: Float) = assertEquals(expected, actual, 1f)
    private fun aligned(dock: FloatingMainDock) {
        val lens = checkNotNull(dock.displayedLens())
        val selected = items(dock).single { it.isSelected }
        val row = selected.parent as LinearLayout
        val x = (row.left + selected.left).toFloat()
        val inset = if (row.childCount == 1) dock.context.dp(4f) else 0f
        near(x + inset, lens.left)
        near(x + selected.width - inset, lens.right)
        near(dock.context.dp(4f), lens.top)
        near(dock.height - dock.context.dp(4f), lens.bottom)
        near(x + selected.width / 2f, lens.centerX())
        near(dock.height / 2f, lens.centerY())
        for (item in items(dock)) {
            assertEquals(LinearLayout.VERTICAL, item.orientation)
            assertEquals(0, item.paddingTop + item.paddingBottom + item.paddingLeft + item.paddingRight)
            assertEquals(0, item.minimumHeight)
            assertFalse(item.caption.includeFontPadding)
            near(item.width / 2f, item.image.left + item.image.width / 2f)
            // In a labelled item it is the icon+caption stack, not the icon alone,
            // that shares the lens's vertical centre. Both share its horizontal axis.
            val bottom = if (item.caption.visibility == View.VISIBLE) item.caption.bottom else item.image.bottom
            near(item.height / 2f, (item.image.top + bottom) / 2f)
            if ((item.parent as LinearLayout).childCount == 1) {
                near(item.height / 2f, item.image.top + item.image.height / 2f)
                assertEquals(View.GONE, item.caption.visibility)
            }
        }
    }
    private fun verifyGeometry(fontScale: Float = 1f) {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val context = activity.createConfigurationContext(Configuration(activity.resources.configuration).apply { this.fontScale = fontScale })
            val dock = FloatingMainDock(context, labels, {}, {})
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            for (width in listOf(288, 319, 360, 411).map { context.dp(it) }) {
                for (destination in MainDestination.entries) {
                    dock.bind(destination)
                    layout(dock, width)
                    shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
                    aligned(dock)
                    if (destination == MainDestination.STYLE) for (section in StyleSection.entries) {
                        dock.bind(destination, section)
                        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(200))
                        aligned(dock)
                    }
                }
            }
        }
    }
    @Test fun everyDestinationAlignsAtOddAndEvenPhoneWidths() = verifyGeometry()
    @Test @Config(qualifiers = "w400dp-h800dp-hdpi")
    fun fractionalDensityUsesTheSameCoordinateSpace() = verifyGeometry()
    @Test fun largeFontsKeepTheStackAndIndependentIconCentred() = verifyGeometry(2.5f)

    @Test fun standaloneItemsAndTheirCircularSelectionBoundsAreConcentric() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val dock = FloatingMainDock(activity, labels, {}, {})
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            for (destination in listOf(MainDestination.OVERVIEW, MainDestination.STYLE)) {
                dock.bind(destination)
                layout(dock, 319)
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
                val single = items(dock).single { (it.parent as LinearLayout).childCount == 1 }
                // Check the independent circle's selection geometry as well as its icon.
                // Normal navigation expands/collapses the group when this item is tapped.
                items(dock).forEach { it.isSelected = it === single }
                val circle = ReflectionHelpers.callInstanceMethod<RectF>(dock, "selectedBounds")
                val row = single.parent as LinearLayout
                near(circle.width(), circle.height())
                near(row.left + row.width / 2f, circle.centerX())
                near(row.height / 2f, circle.centerY())
                near(circle.centerX(), row.left + single.left + single.image.left + single.image.width / 2f)
                near(circle.centerY(), single.top + single.image.top + single.image.height / 2f)
            }
        }
    }

    @Test fun resizeDuringSelectionSlideReconcilesLensInTheSameLayout() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val dock = FloatingMainDock(activity, labels, {}, {})
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            layout(dock, 319)
            dock.bind(MainDestination.SETTINGS)
            assertNotNull(ReflectionHelpers.getField<android.animation.ValueAnimator?>(dock, "lens"))
            layout(dock, 411)
            aligned(dock)
            assertNull(ReflectionHelpers.getField<android.animation.ValueAnimator?>(dock, "lens"))
        }
    }
    @Test fun everyMorphFrameKeepsSeparateLensesAndMovingScaledIconsInsideTheirOwnBases() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity=owner.get();val dock=FloatingMainDock(activity,labels,{}, {})
            activity.setContentView(FrameLayout(activity).apply{addView(dock)})
            layout(dock,360)
            dock.bind(MainDestination.SETTINGS)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(220))
            val before=dock.displayedContents()
            dock.bind(MainDestination.STYLE);layout(dock,360)
            val animation=ReflectionHelpers.getField<android.animation.ValueAnimator>(dock,"morph")
            for (ms in 0L..220L step 10L) {
                animation.currentPlayTime=ms
                val left=dock.displayedSplit().toFloat();val right=left+activity.dp(MainUiSpace.DOCK_GAP)
                for(frame in dock.displayedLenses()) {
                    assertTrue(frame.alpha>0f)
                    if(frame.side==0)assertTrue(frame.bounds.right<=left)else assertTrue(frame.bounds.left>=right)
                }
                for(frame in dock.displayedContents()) {
                    if(frame.side==0)assertTrue("left icon $ms: $frame",frame.centerX<=left)
                    else assertTrue("right icon $ms: $frame",frame.centerX>=right)
                    assertTrue(frame.scale in 0f..1f)
                }
                if(ms==110L) {
                    assertEquals(setOf(0,1),dock.displayedLenses().map{it.side}.toSet())
                    assertTrue(dock.displayedContents().any{it.scale<0.9f})
                    assertTrue(kotlin.math.abs(before.first().centerX-dock.displayedContents().first().centerX)>1f)
                }
            }
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
            aligned(dock)
            dock.bind(MainDestination.OVERVIEW);layout(dock,360)
            val reverse=ReflectionHelpers.getField<android.animation.ValueAnimator>(dock,"morph")
            for(ms in 0L..220L step 10L) {
                reverse.currentPlayTime=ms
                val gapStart=dock.displayedSplit().toFloat();val gapEnd=gapStart+activity.dp(MainUiSpace.DOCK_GAP)
                assertTrue(dock.displayedLenses().all{it.bounds.right<=gapStart||it.bounds.left>=gapEnd})
                assertTrue(dock.displayedContents().all{it.centerX<=gapStart||it.centerX>=gapEnd})
            }
        }
    }

    @Test fun groupMorphAndInterruptedReverseRetainOneContinuousLens() {
        Robolectric.buildActivity(Activity::class.java).setup().visible().use { owner ->
            val activity = owner.get()
            val dock = FloatingMainDock(activity, labels, {}, {})
            activity.setContentView(FrameLayout(activity).apply { addView(dock) })
            layout(dock, 360)
            val start = RectF(checkNotNull(dock.displayedLens()))
            dock.bind(MainDestination.STYLE)
            assertEquals(start, dock.displayedLens())
            layout(dock, 360)
            assertEquals(start, dock.displayedLens())
            repeat(6) {
                shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(16))
                val lens = checkNotNull(dock.displayedLens())
                assertTrue(lens.width() > 0)
                near(31f, lens.centerY())
            }
            val interrupted = RectF(checkNotNull(dock.displayedLens()))
            dock.bind(MainDestination.HISTORY)
            assertEquals(interrupted, dock.displayedLens())
            layout(dock, 360)
            assertEquals(interrupted, dock.displayedLens())
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
            aligned(dock)
            dock.bind(MainDestination.STYLE)
            layout(dock, 360)
            dock.bind(MainDestination.STYLE, StyleSection.TRANSLATION)
            layout(dock, 360)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
            aligned(dock)
            // Resize a live group transition as well as an ordinary selection slide.
            dock.bind(MainDestination.OVERVIEW)
            layout(dock, 360)
            layout(dock, 411)
            aligned(dock)
        }
    }
}
