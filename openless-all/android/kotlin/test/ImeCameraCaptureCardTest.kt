package com.openless.app

import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.RectF
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.widget.TextView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class ImeCameraCaptureCardTest {

    private fun projectRoot(): File {
        var dir: File? = File(requireNotNull(System.getProperty("user.dir"))).absoluteFile
        while (dir != null) {
            if (File(dir, "app/src/main/AndroidManifest.xml").isFile) return dir
            dir = dir.parentFile
        }
        error("Cannot locate app/src/main/AndroidManifest.xml from ${System.getProperty("user.dir")}")
    }

    private fun layout(view: View, width: Int = 900, height: Int = 1600) {
        view.measure(
            View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.AT_MOST),
        )
        view.layout(0, 0, view.measuredWidth, view.measuredHeight)
        ShadowLooper.idleMainLooper()
    }

    private fun touch(view: View, action: Int, x: Float, y: Float, downTime: Long) {
        val event = MotionEvent.obtain(downTime, SystemClock.uptimeMillis(), action, x, y, 0)
        view.dispatchTouchEvent(event)
        event.recycle()
    }

    private fun blocks(): List<ImeOcrBlock> = listOf(
        ImeOcrBlock("第一行", 0f, 0f, 100f, 20f),
        ImeOcrBlock("第二行", 0f, 30f, 100f, 50f),
        ImeOcrBlock("第三行", 0f, 70f, 100f, 90f),
    )

    @Test fun captureActivityIsFloatingTranslucentOutsideMainTask() {
        val manifest = File(projectRoot(), "app/src/main/AndroidManifest.xml").readText()
        val block = Regex(
            """<activity[^>]*android:name="\.ImeCameraCaptureActivity"[\s\S]*?/>""",
        ).find(manifest)?.value
        assertNotNull("ImeCameraCaptureActivity declaration missing", block)
        assertTrue(block!!.contains("Theme.Translucent.NoTitleBar"))
        assertTrue(block.contains("taskAffinity=\"\""))
        assertTrue(block.contains("excludeFromRecents=\"true\""))
        assertTrue(block.contains("stateUnchanged"))
    }

    @Test fun permissionHopIsAlsoFloatingAndOutsideMainTask() {
        val manifest = File(projectRoot(), "app/src/main/AndroidManifest.xml").readText()
        val block = Regex(
            """<activity[^>]*android:name="\.CameraPermissionActivity"[\s\S]*?/>""",
        ).find(manifest)?.value
        assertNotNull(block)
        assertTrue(block!!.contains("Theme.Translucent.NoTitleBar"))
        assertTrue(block.contains("taskAffinity=\"\""))
        assertTrue(block.contains("excludeFromRecents=\"true\""))
    }

    @Test fun launchIntentUsesNoAnimationOwnTaskAndExcludesRecents() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val intent = ImePhotoCapture.captureActivityIntent(activity)
        assertEquals(ImeCameraCaptureActivity::class.java.name, intent.component?.className)
        val flags = intent.flags
        assertTrue(flags and Intent.FLAG_ACTIVITY_NEW_TASK != 0)
        assertTrue(flags and Intent.FLAG_ACTIVITY_CLEAR_TOP != 0)
        assertTrue(flags and Intent.FLAG_ACTIVITY_NO_ANIMATION != 0)
        assertTrue(flags and Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS != 0)
    }

    @Test fun geometryFitsPhotoCentredAndMapsPixelBoxes() {
        val wide = ImeOcrSelectionGeometry.fitCenter(1000, 500, 0f, 0f, 400f, 400f)
        assertEquals(0f, wide.left, .01f)
        assertEquals(100f, wide.top, .01f)
        assertEquals(400f, wide.width(), .01f)
        assertEquals(200f, wide.height(), .01f)

        val tall = ImeOcrSelectionGeometry.fitCenter(500, 1000, 0f, 0f, 400f, 400f)
        assertEquals(100f, tall.left, .01f)
        assertEquals(0f, tall.top, .01f)
        assertEquals(200f, tall.width(), .01f)
        assertEquals(400f, tall.height(), .01f)

        val blocks = blocks()
        val pixel = ImeOcrSelectionGeometry.resolvedBoxes(blocks, 100, 100)
        assertEquals(3, pixel.size)
        val viewBoxes = ImeOcrSelectionGeometry.viewBoxes(pixel, wide.apply {
            set(0f, 0f, 400f, 400f)
        }, 100, 100)
        assertEquals(400f, viewBoxes[0].right, .01f)
        assertEquals(80f, viewBoxes[0].bottom, .01f)
        // Tap/hit and rubber-band selection use the same mapped boxes.
        assertEquals(1, ImeOcrSelectionGeometry.blockAt(viewBoxes, 10f, 140f))
        val hits = ImeOcrSelectionGeometry.blocksInRect(viewBoxes, RectF(0f, 60f, 400f, 150f))
        assertEquals(setOf(0, 1), hits)
    }

    @Test fun degenerateBoundsGetSelectableSyntheticBoxes() {
        val blocks = listOf(ImeOcrBlock("甲"), ImeOcrBlock("乙"), ImeOcrBlock("丙"))
        val boxes = ImeOcrSelectionGeometry.resolvedBoxes(blocks, 100, 100)
        assertEquals(3, boxes.size)
        boxes.forEach { assertTrue(it.width() > 0f && it.height() > 0f) }
        assertEquals(3, boxes.map { "${it.left},${it.top},${it.right},${it.bottom}" }.distinct().size)
    }

    @Test fun rubberBandDragSelectsOnlyTouchedBlocks() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = ImeOcrImageSelectionView(activity, ImePalette.resolve(false))
        val bitmap = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888)
        val blocks = blocks()
        val selection = ImeOcrSelection(blocks, initiallySelected = false)
        view.setContent(bitmap, blocks, selection)
        layout(view, 200, 200)
        // 100x100 image into 200x200 -> every box doubles.
        assertEquals(0f, view.imageRect().left, .01f)
        assertEquals(200f, view.imageRect().width(), .01f)
        assertEquals(40f, view.blockRect(0)!!.bottom, .01f)
        assertEquals(180f, view.blockRect(2)!!.bottom, .01f)

        val down = SystemClock.uptimeMillis()
        touch(view, MotionEvent.ACTION_DOWN, 10f, 10f, down)
        touch(view, MotionEvent.ACTION_MOVE, 150f, 90f, down)
        touch(view, MotionEvent.ACTION_UP, 150f, 90f, down)
        assertTrue(selection.isSelected(0))
        assertTrue(selection.isSelected(1))
        assertFalse(selection.isSelected(2))
        assertEquals("第一行\n第二行", selection.text())
    }

    @Test fun tapOnBlockTogglesAndNotifiesHost() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = ImeOcrImageSelectionView(activity, ImePalette.resolve(false))
        val bitmap = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888)
        val blocks = blocks()
        val selection = ImeOcrSelection(blocks, initiallySelected = false)
        var changes = 0
        view.onSelectionChanged = { changes++ }
        view.setContent(bitmap, blocks, selection)
        layout(view, 200, 200)

        val down = SystemClock.uptimeMillis()
        touch(view, MotionEvent.ACTION_DOWN, 100f, 80f, down)
        touch(view, MotionEvent.ACTION_UP, 100f, 80f, down)
        assertTrue(selection.isSelected(1))
        assertEquals(1, changes)
    }

    @Test fun resultPanelShowsPreviewAndButtonsAndInsertsSelectedText() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        var inserted: Pair<String, Boolean>? = null
        var retakes = 0
        val panel = ImeOcrResultPanel(
            activity, ImePalette.resolve(false), false,
            onRetake = { retakes++ },
            onInsert = { text, polished -> inserted = text to polished },
        )
        val bitmap = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888)
        panel.show(bitmap, blocks())
        layout(panel, 900, 1600)

        assertNotNull(panel.findViewWithTag<View>("ime-ocr-image-selector"))
        assertNotNull(panel.findViewWithTag<View>("ime-ocr-summary"))
        assertNotNull(panel.findViewWithTag<View>("ime-ocr-selection-preview"))
        assertNotNull(panel.findViewWithTag<View>("ime-ocr-retake"))
        assertNotNull(panel.findViewWithTag<View>("ime-ocr-insert"))
        assertNotNull(panel.findViewWithTag<View>("ime-ocr-polish"))
        val preview = panel.findViewWithTag<TextView>("ime-ocr-selection-preview")
        assertTrue(preview.text.contains("第二行"))
        val summary = panel.findViewWithTag<TextView>("ime-ocr-summary")
        assertTrue(summary.text.contains("3"))

        panel.selector.toggleBlock(1)
        assertFalse(preview.text.contains("第二行"))
        assertTrue(preview.text.contains("第一行"))
        assertTrue(preview.text.contains("第三行"))

        panel.findViewWithTag<View>("ime-ocr-insert").performClick()
        assertEquals("第一行\n第三行" to false, inserted)

        panel.selector.toggleBlock(1)
        panel.findViewWithTag<View>("ime-ocr-polish").performClick()
        assertEquals("第一行\n第二行\n第三行" to true, inserted)

        panel.findViewWithTag<View>("ime-ocr-retake").performClick()
        assertEquals(1, retakes)
    }

    @Test fun resultPanelSelectAllTogglesAndEmptySelectionIsRejected() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        var inserted: Pair<String, Boolean>? = null
        val notices = mutableListOf<String>()
        val panel = ImeOcrResultPanel(
            activity, ImePalette.resolve(false), false,
            onRetake = {},
            onInsert = { text, polished -> inserted = text to polished },
            onNotice = { notices.add(it) },
        )
        val bitmap = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888)
        panel.show(bitmap, blocks())
        layout(panel, 900, 1600)
        val selectAll = panel.findViewWithTag<View>("ime-ocr-select-all")
        val insert = panel.findViewWithTag<TextView>("ime-ocr-insert")

        selectAll.performClick() // clear all
        assertFalse(insert.isEnabled)
        insert.performClick()
        assertEquals(null, inserted)
        assertTrue(notices.isNotEmpty())

        selectAll.performClick() // select all
        assertTrue(insert.isEnabled)
        insert.performClick()
        assertEquals("第一行\n第二行\n第三行" to false, inserted)
    }

    @Test fun captureActivityResultStaysInCardAndCommitsSelection() {
        ImePhotoCaptureBus.resetForTest()
        ImePhotoCapture.onOutcomeConsumed()
        val outcomes = mutableListOf<ImePhotoCaptureBus.Outcome>()
        ImePhotoCaptureBus.setListener { outcomes.add(it) }
        val controller = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val activity = controller.get()
        val content = activity.findViewById<View>(android.R.id.content)
        layout(content, 1080, 1920)

        val bitmap = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888)
        activity.showResult(bitmap, blocks())
        layout(content, 1080, 1920)
        // Still in the same card: selector visible, capture frame hidden.
        val selector = activity.window.decorView.findViewWithTag<ImeOcrImageSelectionView>("ime-ocr-image-selector")
        assertNotNull(selector)
        assertEquals(View.VISIBLE, selector!!.rootView.findViewWithTag<View>("ime-ocr-result-panel")?.visibility)
        assertEquals(View.GONE, activity.window.decorView.findViewWithTag<View>("ime-camera-frame")?.visibility)

        selector.toggleBlock(1)
        activity.window.decorView.findViewWithTag<View>("ime-ocr-insert")?.performClick()
        assertEquals(1, outcomes.size)
        val commit = outcomes.single() as ImePhotoCaptureBus.Outcome.Commit
        assertEquals("第一行\n第三行", commit.text)
        assertFalse(commit.polished)
        assertTrue(activity.isFinishing)
        controller.destroy()
        ImePhotoCaptureBus.resetForTest()
    }

    @Test fun captureActivityPolishCommitsPolishedFlagAndCancelDeliversCancel() {
        ImePhotoCaptureBus.resetForTest()
        ImePhotoCapture.onOutcomeConsumed()
        val outcomes = mutableListOf<ImePhotoCaptureBus.Outcome>()
        ImePhotoCaptureBus.setListener { outcomes.add(it) }

        val controller = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val activity = controller.get()
        val content = activity.findViewById<View>(android.R.id.content)
        layout(content, 1080, 1920)
        activity.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(content, 1080, 1920)
        activity.window.decorView.findViewWithTag<View>("ime-ocr-polish")?.performClick()
        val commit = outcomes.single() as ImePhotoCaptureBus.Outcome.Commit
        assertEquals("第一行\n第二行\n第三行", commit.text)
        assertTrue(commit.polished)
        assertTrue(activity.isFinishing)
        controller.destroy()

        val cancelController = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val cancelActivity = cancelController.get()
        cancelActivity.cancel()
        assertTrue(cancelActivity.isFinishing)
        assertTrue(outcomes.last() is ImePhotoCaptureBus.Outcome.Cancelled)
        cancelController.destroy()
        ImePhotoCaptureBus.resetForTest()
    }
}
