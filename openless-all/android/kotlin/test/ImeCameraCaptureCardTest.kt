package com.openless.app

import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.RectF
import android.os.SystemClock
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import android.widget.TextView
import androidx.camera.view.PreviewView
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
        assertTrue(block.contains("exported=\"false\""))
        assertTrue(block.contains("launchMode=\"singleTask\""))
        assertTrue(block.contains("stateUnchanged"))
        assertTrue(block.contains("adjustNothing"))
        assertTrue(block.contains("configChanges"))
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
        assertTrue(flags and Intent.FLAG_ACTIVITY_MULTIPLE_TASK != 0)
        assertTrue(flags and Intent.FLAG_ACTIVITY_CLEAR_TOP != 0)
        assertTrue(flags and Intent.FLAG_ACTIVITY_NO_ANIMATION != 0)
        assertTrue(flags and Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS != 0)
    }

    @Test fun captureCardGeometryFollowsReal16x9And4x3CameraRatios() {
        // Portrait display of a 16:9 sensor buffer, and landscape 16:9.
        assertEquals(9f / 16f, ImeCameraCardGeometry.displayAspect(1920, 1080, 90), .0001f)
        assertEquals(16f / 9f, ImeCameraCardGeometry.displayAspect(1920, 1080, 0), .0001f)
        // Sensor-native 4:3 buffer in portrait / landscape.
        assertEquals(3f / 4f, ImeCameraCardGeometry.displayAspect(1440, 1080, 90), .0001f)
        assertEquals(4f / 3f, ImeCameraCardGeometry.displayAspect(1440, 1080, 0), .0001f)

        // 16:9 in portrait is height-limited; 4:3 uses the full width.
        val wide = ImeCameraCardGeometry.fitPreviewBox(900, 1200, 9f / 16f)
        assertEquals(675, wide.first)
        assertEquals(1200, wide.second)
        assertEquals(9f / 16f, wide.first.toFloat() / wide.second, .0001f)

        val native = ImeCameraCardGeometry.fitPreviewBox(900, 1400, 3f / 4f)
        assertEquals(900, native.first)
        assertEquals(1200, native.second)
        assertEquals(3f / 4f, native.first.toFloat() / native.second, .0001f)
    }

    @Test fun cameraCardIsCentredRoundedAndPreviewUsesCameraAspect() {
        val controller = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val activity = controller.get()
        val content = activity.findViewById<View>(android.R.id.content)
        layout(content, 1080, 1920)

        val card = activity.window.decorView.findViewWithTag<View>("ime-camera-capture-card")
        assertNotNull(card)
        assertEquals(Gravity.CENTER, (card!!.layoutParams as FrameLayout.LayoutParams).gravity)
        assertTrue(card.clipToOutline)

        val frame = activity.window.decorView.findViewWithTag<View>("ime-camera-frame")
        assertNotNull(frame)
        assertTrue(frame!!.clipToOutline)
        val preview = activity.window.decorView.findViewWithTag<PreviewView>("ime-camera-preview")
        assertNotNull(preview)
        assertEquals(PreviewView.ScaleType.FIT_CENTER, preview!!.scaleType)
        assertEquals(PreviewView.ImplementationMode.COMPATIBLE, preview.implementationMode)

        activity.applyPreviewAspect(9f / 16f)
        layout(content, 1080, 1920)
        val tall = activity.window.decorView.findViewWithTag<View>("ime-camera-frame")!!
        assertEquals(9f / 16f, tall.width.toFloat() / tall.height, .02f)

        activity.applyPreviewAspect(3f / 4f)
        layout(content, 1080, 1920)
        val native = activity.window.decorView.findViewWithTag<View>("ime-camera-frame")!!
        assertEquals(3f / 4f, native.width.toFloat() / native.height, .02f)
        controller.destroy()
        ImePhotoCaptureBus.resetForTest()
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

    @Test fun resultPanelOffersPolishInsertAndCancelInOneScreen() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        var cancelled = 0
        val panel = ImeOcrResultPanel(
            activity, ImePalette.resolve(false), false,
            onRetake = {}, onInsert = { _, _ -> }, onCancel = { cancelled++ },
        )
        panel.show(Bitmap.createBitmap(100, 200, Bitmap.Config.ARGB_8888), blocks())
        layout(panel, 900, 1600)
        val polish = panel.findViewWithTag<TextView>("ime-ocr-polish")
        val insert = panel.findViewWithTag<TextView>("ime-ocr-insert")
        val cancel = panel.findViewWithTag<TextView>("ime-ocr-cancel")
        assertNotNull(polish)
        assertNotNull(insert)
        assertNotNull(cancel)
        assertEquals("润色", polish.text.toString())
        assertEquals("直接上屏", insert.text.toString())
        assertEquals("取消", cancel.text.toString())
        assertNotNull(panel.findViewWithTag<View>("ime-ocr-retake"))
        assertTrue(panel.selector.layoutParams.height > 0)
        cancel.performClick()
        assertEquals(1, cancelled)
    }

    @Test fun selectorHeightFollowsPhotoAspectWithinBounds() {
        assertEquals(1200, ImeOcrSelectionGeometry.selectorHeight(300, 400, 900, 1500))
        assertEquals(1000, ImeOcrSelectionGeometry.selectorHeight(900, 1600, 900, 1000))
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
        assertFalse(activity.isFinishing)
        requireNotNull(commit.completion).invoke(ImePhotoCaptureBus.CommitResult.INSERTED)
        assertTrue(activity.isFinishing)
        controller.destroy()
        ImePhotoCaptureBus.resetForTest()
    }

    @Test fun captureActivityPolishRunsWithLayoutContextAndCancelDeliversCancel() {
        ImePhotoCaptureBus.resetForTest()
        ImePhotoCapture.onOutcomeConsumed()
        val outcomes = mutableListOf<ImePhotoCaptureBus.Outcome>()
        ImePhotoCaptureBus.setListener { outcomes.add(it) }
        var seenPrompt = ""
        ImeOcrPolish.runnerForTest = { _, prompt, done ->
            seenPrompt = prompt
            done("润色后的文字")
        }

        val controller = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val activity = controller.get()
        val content = activity.findViewById<View>(android.R.id.content)
        layout(content, 1080, 1920)
        activity.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(content, 1080, 1920)
        activity.window.decorView.findViewWithTag<View>("ime-ocr-polish")?.performClick()
        ShadowLooper.idleMainLooper()
        val commit = outcomes.single() as ImePhotoCaptureBus.Outcome.Commit
        assertEquals("润色后的文字", commit.text)
        assertFalse(commit.polished)
        assertTrue(commit.layoutContext.isBlank())
        assertTrue(seenPrompt.contains("【版面坐标】"))
        assertTrue(seenPrompt.contains("[0.000,0.000,1.000,0.200] 第一行"))
        assertFalse(activity.isFinishing)
        requireNotNull(commit.completion).invoke(ImePhotoCaptureBus.CommitResult.INSERTED)
        assertTrue(activity.isFinishing)
        controller.destroy()

        val cancelController = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val cancelActivity = cancelController.get()
        cancelActivity.cancel()
        assertTrue(cancelActivity.isFinishing)
        assertTrue(outcomes.last() is ImePhotoCaptureBus.Outcome.Cancelled)
        cancelController.destroy()
        ImeOcrPolish.runnerForTest = null
        ImeOcrKeyboardGate.resetForTest()
        ImePhotoCaptureBus.resetForTest()
    }

    @Test fun explicitSystemCameraCancelWinsOverResidualOutputAndLateSuccess() {
        ImePhotoCaptureBus.resetForTest()
        val outcomes = mutableListOf<ImePhotoCaptureBus.Outcome>()
        ImePhotoCaptureBus.setListener { outcomes.add(it) }
        val controller = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val activity = controller.get()
        try {
            val file = ImePhotoCapture.captureFile(activity)
            file.writeBytes(byteArrayOf(1, 2, 3))
            ImePhotoCapture.storePendingOutput(file)
            val cls = ImeCameraCaptureActivity::class.java
            cls.getDeclaredField("usingSystemCamera").apply { isAccessible = true }.setBoolean(activity, true)
            val callback = cls.getDeclaredMethod("onActivityResult", Integer.TYPE, Integer.TYPE,
                android.content.Intent::class.java).apply { isAccessible = true }
            callback.invoke(activity, 9105, android.app.Activity.RESULT_CANCELED, null)
            assertTrue(activity.isFinishing)
            callback.invoke(activity, 9105, android.app.Activity.RESULT_OK, null)
            ShadowLooper.idleMainLooper()
            assertTrue(outcomes.single() is ImePhotoCaptureBus.Outcome.Cancelled)
        } finally {
            controller.destroy()
            ImePhotoCaptureBus.resetForTest()
        }
    }

    @Test fun polishCallbackAfterRetakeOrCancelCannotCommitOldPhoto() {
        ImePhotoCaptureBus.resetForTest()
        ImePhotoCapture.onOutcomeConsumed()
        val outcomes = mutableListOf<ImePhotoCaptureBus.Outcome>()
        ImePhotoCaptureBus.setListener { outcomes.add(it) }
        val callbacks = mutableListOf<(String?) -> Unit>()
        ImeOcrPolish.runnerForTest = { _, _, done -> callbacks.add(done) }

        val controller = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val activity = controller.get()
        val content = activity.findViewById<View>(android.R.id.content)
        layout(content, 1080, 1920)
        activity.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        activity.commitSelection("旧照片", true, ImeOcrLayout.Empty)
        activity.retakeFromResult()
        callbacks.single().invoke("过期润色")
        ShadowLooper.idleMainLooper()
        assertTrue(outcomes.isEmpty())

        activity.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        activity.commitSelection("待取消", true, ImeOcrLayout.Empty)
        activity.cancel()
        callbacks.last().invoke("取消后的润色")
        ShadowLooper.idleMainLooper()
        assertEquals(1, outcomes.size)
        assertTrue(outcomes.single() is ImePhotoCaptureBus.Outcome.Cancelled)

        controller.destroy()
        ImeOcrPolish.runnerForTest = null
        ImePhotoCaptureBus.resetForTest()
    }

    @Test fun polishFailureKeepsCardOpenWithoutCommit() {
        ImePhotoCaptureBus.resetForTest()
        ImePhotoCapture.onOutcomeConsumed()
        val outcomes = mutableListOf<ImePhotoCaptureBus.Outcome>()
        ImePhotoCaptureBus.setListener { outcomes.add(it) }
        ImeOcrPolish.runnerForTest = { _, _, done -> done(null) }

        val controller = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val activity = controller.get()
        val content = activity.findViewById<View>(android.R.id.content)
        layout(content, 1080, 1920)
        activity.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(content, 1080, 1920)
        activity.window.decorView.findViewWithTag<View>("ime-ocr-polish")?.performClick()
        ShadowLooper.idleMainLooper()
        assertTrue(outcomes.isEmpty())
        assertFalse(activity.isFinishing)
        assertTrue(activity.window.decorView.findViewWithTag<View>("ime-ocr-insert")!!.isEnabled)
        controller.destroy()
        ImeOcrPolish.runnerForTest = null
        ImeOcrKeyboardGate.resetForTest()
        ImePhotoCaptureBus.resetForTest()
    }

    @Test fun accumulatedDragSelectionKeepsPreviousPicksAndTapCancelsOne() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = ImeOcrImageSelectionView(activity, ImePalette.resolve(false))
        val bitmap = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888)
        val blocks = blocks()
        val selection = ImeOcrSelection(blocks, initiallySelected = false)
        view.setContent(bitmap, blocks, selection)
        layout(view, 200, 200)

        val down = SystemClock.uptimeMillis()
        // First drag picks only the first block.
        touch(view, MotionEvent.ACTION_DOWN, 10f, 10f, down)
        touch(view, MotionEvent.ACTION_MOVE, 150f, 50f, down)
        touch(view, MotionEvent.ACTION_UP, 150f, 50f, down)
        assertTrue(selection.isSelected(0))
        assertFalse(selection.isSelected(1))
        assertFalse(selection.isSelected(2))

        // Second drag over the third block accumulates instead of clearing.
        touch(view, MotionEvent.ACTION_DOWN, 10f, 150f, down)
        touch(view, MotionEvent.ACTION_MOVE, 150f, 190f, down)
        touch(view, MotionEvent.ACTION_UP, 150f, 190f, down)
        assertTrue(selection.isSelected(0))
        assertFalse(selection.isSelected(1))
        assertTrue(selection.isSelected(2))
        assertEquals("第一行\n第三行", selection.text())

        // Tapping an already-selected block removes just that block.
        view.toggleBlock(0)
        assertFalse(selection.isSelected(0))
        assertTrue(selection.isSelected(2))
        assertEquals("第三行", selection.text())
    }

    @Test fun tiltedQuadUsesPolygonHitTestingAndSelection() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val view = ImeOcrImageSelectionView(activity, ImePalette.resolve(false))
        val bitmap = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888)
        // Diamond line: corners are its top/right/bottom/left extremes.
        val quad = ImeOcrQuad(
            ImeOcrPoint(50f, 0f), ImeOcrPoint(100f, 50f),
            ImeOcrPoint(50f, 100f), ImeOcrPoint(0f, 50f),
        )
        val blocks = listOf(ImeOcrBlock("dl", 0f, 0f, 100f, 100f, quad))
        val selection = ImeOcrSelection(blocks, initiallySelected = false)
        view.setContent(bitmap, blocks, selection)
        layout(view, 200, 200)

        // (20,20) is inside the axis-aligned bounds but outside the diamond.
        assertEquals(null, view.blockAt(20f, 20f))
        assertEquals(0, view.blockAt(100f, 100f))
        assertTrue(view.selectByRect(80f, 80f, 120f, 120f))
        assertTrue(selection.isSelected(0))
        selection.setSelected(0, false)
        assertFalse(view.selectByRect(0f, 0f, 30f, 30f))
        assertFalse(selection.isSelected(0))
    }

    @Test fun smartLayoutKeepsColumnsSeparateAndJoinsSameLineWords() {
        val columns = listOf(
            ImeOcrBlock("左栏第一行", 0f, 0f, 100f, 20f),
            ImeOcrBlock("左栏第二行", 0f, 30f, 100f, 50f),
            ImeOcrBlock("右栏第一行", 300f, 0f, 400f, 20f),
            ImeOcrBlock("右栏第二行", 300f, 30f, 400f, 50f),
        )
        val selection = ImeOcrSelection(columns, imageWidth = 400, imageHeight = 100)
        val layout = selection.layout()
        assertEquals(2, layout.columns)
        assertEquals("左栏第一行\n左栏第二行\n\n右栏第一行\n右栏第二行", selection.text())
        assertEquals("左栏第一行", layout.boxes.first().text)
        assertEquals(0f, layout.boxes.first().x, .001f)
        assertEquals(.25f, layout.boxes.first().w, .001f)
        assertEquals(.75f, layout.boxes[2].x, .001f)
        assertTrue(layout.polishContext().contains("[0.750,0.000,0.250,0.200] 右栏第一行"))

        val words = listOf(
            ImeOcrBlock("Hello", 0f, 0f, 40f, 20f),
            ImeOcrBlock("world", 60f, 0f, 110f, 20f),
        )
        assertEquals("Hello world", ImeOcrSelection(words, imageWidth = 200, imageHeight = 50).text())

        val cjk = listOf(
            ImeOcrBlock("你", 0f, 0f, 10f, 10f),
            ImeOcrBlock("好", 12f, 0f, 22f, 10f),
        )
        assertEquals("你好", ImeOcrSelection(cjk, imageWidth = 50, imageHeight = 50).text())
    }

    @Test fun keyboardHidesBeforeCaptureAndRestoresOnActivityDestroy() {
        ImeOcrKeyboardGate.resetForTest()
        val events = mutableListOf<String>()
        ImeOcrKeyboardGate.attachForTest(object : ImeOcrKeyboardHost {
            override fun hideKeyboard() { events.add("hide") }
            override fun showKeyboard() { events.add("show") }
        })
        val controller = Robolectric.buildActivity(ImeCameraCaptureActivity::class.java).setup()
        val activity = controller.get()
        ImeOcrKeyboardGate.hideForCapture(activity)
        assertTrue(ImeOcrKeyboardGate.hiddenForTest)
        assertEquals(listOf("hide"), events)
        controller.destroy()
        assertFalse(ImeOcrKeyboardGate.hiddenForTest)
        assertEquals(listOf("hide", "show"), events)
        ImeOcrKeyboardGate.resetForTest()
    }
}
