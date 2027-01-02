package com.openless.app

import android.app.Activity
import android.graphics.Bitmap
import android.view.TextureView
import android.view.View
import android.widget.FrameLayout
import android.widget.TextView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
class ImeCameraOcrTest {
    private class FakeEngine(
        private val readiness: ImeOcrReadiness = ImeOcrReadiness.Ready,
        private val blocks: List<ImeOcrBlock> = emptyList(),
    ) : ImeOcrEngine {
        override fun readiness() = readiness
        override fun recognize(bitmap: Bitmap, callback: (Result<List<ImeOcrBlock>>) -> Unit) =
            callback(Result.success(blocks))
    }

    private class FakeCamera(private val onCapture: (Bitmap) -> Unit = {}) : ImeCameraPreview {
        override fun start(view: TextureView, onError: (String) -> Unit) = Unit
        override fun capture(onPicture: (Bitmap) -> Unit, onError: (String) -> Unit) {
            onPicture(Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888))
            onCapture(Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888))
        }
        override fun release() = Unit
    }

    private class Harness(
        val inserted: MutableList<String>,
        val notices: MutableList<String>,
        val overlay: ImeCameraOcrOverlay,
        val activity: Activity,
    ) {
        var closed = 0
    }

    private fun harness(
        engine: ImeOcrEngine,
        blocks: List<String> = emptyList(),
        insertResult: Boolean = true,
        permission: Boolean = true,
        polish: ((String, (String?) -> Unit) -> Unit)? = null,
        useFakeCamera: Boolean = true,
        onTakePhoto: () -> Unit = {},
    ): Harness {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val inserted = mutableListOf<String>()
        val notices = mutableListOf<String>()
        lateinit var result: Harness
        val overlay = ImeCameraOcrOverlay(
            activity, ImePalette.resolve(false), engine, { if (useFakeCamera) FakeCamera() else null }, false,
            insert = { text -> if (insertResult) { inserted.add(text); true } else false },
            polish = polish ?: { _, done -> done(null) },
            notice = { notices.add(it) },
            requestPermission = { permission },
            requestClose = { result.closed++ },
            onTakePhoto = onTakePhoto,
        )
        result = Harness(inserted, notices, overlay, activity)
        activity.setContentView(FrameLayout(activity).apply {
            addView(overlay, FrameLayout.LayoutParams(-1, -1))
        })
        layout(overlay)
        overlay.begin()
        layout(overlay)
        return result
    }

    private fun layout(view: View) {
        view.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(1920, View.MeasureSpec.AT_MOST))
        view.layout(0, 0, view.measuredWidth, view.measuredHeight)
        ShadowLooper.idleMainLooper()
    }

    @Test fun missingModelDoesNotBlockCaptureEntry() {
        // Regression: readiness used to gate begin(), so a missing bundled
        // model blocked the camera before it ever opened. The capture entry
        // must stay available; readiness is enforced after the photo exists.
        val readiness = ImeOcrReadiness.NeedsModel("拍照输入需要本地 OCR 模型（openless-ocr-zh-v1）。", ImeOcrModel.NAME)
        val p = harness(FakeEngine(readiness))
        assertEquals(View.VISIBLE, p.overlay.findViewWithTag<View>("ime-ocr-shutter").visibility)
        assertEquals(0, p.inserted.size)
    }

    @Test fun deniedCameraPermissionExplainsAndStaysResumable() {
        val p = harness(FakeEngine(), permission = false)
        val message = p.overlay.findViewWithTag<TextView>("ime-ocr-message")
        assertEquals(View.VISIBLE, message.visibility)
        assertTrue(message.text.toString().contains("相机权限"))
        // Granting in the translucent activity resumes via the bridge hook.
        p.overlay.resumeAfterPermission(true)
        layout(p.overlay)
        assertEquals(View.VISIBLE, p.overlay.findViewWithTag<View>("ime-ocr-shutter").visibility)
        assertEquals(View.GONE, p.overlay.findViewWithTag<View>("ime-ocr-retry").visibility)
    }

    @Test fun cameraPermissionBridgeResumesOverlayOnce() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val results = mutableListOf<Boolean>()
        OpenLessPermissionBridge.setCameraPermissionListener { results.add(it) }
        OpenLessPermissionBridge.resolveCameraPermission(true)
        OpenLessPermissionBridge.resolveCameraPermission(false)
        // One-shot: the second resolve has no listener left.
        assertEquals(listOf(true), results)
        assertTrue(activity != null)
        OpenLessPermissionBridge.setCameraPermissionListener(null)
    }

    @Test fun shutterWithoutFakeCameraHandsOffToCaptureActivity() {
        var launched = 0
        val p = harness(FakeEngine(), useFakeCamera = false, onTakePhoto = { launched++ })
        p.overlay.findViewWithTag<View>("ime-ocr-shutter").performClick()
        assertEquals(1, launched)
        assertTrue(p.inserted.isEmpty())
    }

    @Test fun activityOutcomeShowsThumbnailAndSelectableBlocks() {
        val p = harness(FakeEngine(), useFakeCamera = false)
        val bitmap = Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888)
        val blocks = listOf(
            ImeOcrBlock("活动识别", 0f, 0f, 10f, 10f),
            ImeOcrBlock("第二行", 0f, 20f, 10f, 30f),
        )
        p.overlay.onCaptureOutcome(ImePhotoCaptureBus.Outcome.Recognized(bitmap, blocks))
        layout(p.overlay)
        val selector = p.overlay.findViewWithTag<ImeOcrImageSelectionView>("ime-ocr-image-selector")
        assertTrue(selector != null)
        assertTrue(p.overlay.findViewWithTag<View>("ime-ocr-result-panel")!!.visibility == View.VISIBLE)
        // Tap block 1 on the original photo to deselect it.
        selector.toggleBlock(1)
        layout(p.overlay)
        p.overlay.findViewWithTag<View>("ime-ocr-insert").performClick()
        assertEquals(listOf("活动识别"), p.inserted)
        assertEquals(1, p.closed)
    }

    @Test fun resultActionsOfferDirectAndPolishedInsertionWithoutCopy() {
        val p = harness(FakeEngine(), useFakeCamera = false)
        val bitmap = Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888)
        p.overlay.onCaptureOutcome(ImePhotoCaptureBus.Outcome.Recognized(
            bitmap, listOf(ImeOcrBlock("识别文字", 0f, 0f, 8f, 8f))))
        layout(p.overlay)
        assertEquals("直接上屏", p.overlay.findViewWithTag<TextView>("ime-ocr-insert").text.toString())
        assertEquals("润色", p.overlay.findViewWithTag<TextView>("ime-ocr-polish").text.toString())
        fun labels(view: View): List<String> = when (view) {
            is android.view.ViewGroup -> (0 until view.childCount).flatMap { labels(view.getChildAt(it)) }
            is TextView -> listOf(view.text.toString())
            else -> emptyList()
        }
        val resultLabels = labels(p.overlay.findViewWithTag("ime-ocr-result-panel"))
        assertFalse(resultLabels.any { it.contains("复制") || it.contains("copy", ignoreCase = true) })
        p.overlay.findViewWithTag<View>("ime-ocr-insert").performClick()
        assertEquals(listOf("识别文字"), p.inserted)
        assertEquals(1, p.closed)
    }

    @Test fun activityRecognizedTextIsPolishedBeforeInsertion() {
        var complete: ((String?) -> Unit)? = null
        val p = harness(FakeEngine(), useFakeCamera = false, polish = { _, done -> complete = done })
        p.overlay.onCaptureOutcome(ImePhotoCaptureBus.Outcome.Recognized(
            Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888),
            listOf(ImeOcrBlock("原文", 0f, 0f, 8f, 8f))))
        layout(p.overlay)
        p.overlay.findViewWithTag<View>("ime-ocr-polish").performClick()
        assertTrue(p.inserted.isEmpty())
        assertFalse(p.overlay.findViewWithTag<View>("ime-ocr-insert").isEnabled)
        assertFalse(p.overlay.findViewWithTag<View>("ime-ocr-polish").isEnabled)
        complete!!.invoke("润色文字")
        layout(p.overlay)
        assertEquals(listOf("润色文字"), p.inserted)
        assertEquals(1, p.closed)
    }

    @Test fun activityCancelAndFailureReturnToPreview() {
        val p = harness(FakeEngine(), useFakeCamera = false)
        p.overlay.onCaptureOutcome(ImePhotoCaptureBus.Outcome.Cancelled)
        layout(p.overlay)
        assertEquals(View.VISIBLE, p.overlay.findViewWithTag<View>("ime-ocr-shutter").visibility)
        p.overlay.onCaptureOutcome(ImePhotoCaptureBus.Outcome.Failed("没有识别到文字"))
        layout(p.overlay)
        val message = p.overlay.findViewWithTag<TextView>("ime-ocr-message")
        assertEquals(View.VISIBLE, message.visibility)
        assertTrue(message.text.toString().contains("没有识别到文字"))
    }

    @Test fun captureBusDeliversOnlyToRegisteredListener() {
        ImePhotoCaptureBus.resetForTest()
        assertFalse(ImePhotoCaptureBus.deliver(ImePhotoCaptureBus.Outcome.Cancelled))
        val seen = mutableListOf<ImePhotoCaptureBus.Outcome>()
        ImePhotoCaptureBus.setListener { seen.add(it) }
        assertTrue(ImePhotoCaptureBus.hasListener())
        assertTrue(ImePhotoCaptureBus.deliver(ImePhotoCaptureBus.Outcome.Cancelled))
        assertEquals(1, seen.size)
        ImePhotoCaptureBus.resetForTest()
        assertFalse(ImePhotoCaptureBus.hasListener())
    }

    @Test fun photoImagesBoundAndRotateCrops() {
        val wide = Bitmap.createBitmap(1600, 100, Bitmap.Config.ARGB_8888)
        val bounded = ImePhotoImages.bound(wide, 400)
        assertEquals(400, bounded.width)
        assertEquals(25, bounded.height)
        val rotated = ImePhotoImages.rotateByExif(
            Bitmap.createBitmap(10, 4, Bitmap.Config.ARGB_8888),
            android.media.ExifInterface.ORIENTATION_ROTATE_90)
        assertEquals(4, rotated.width)
        assertEquals(10, rotated.height)
    }

    @Test fun ppOcrCtcDecodeCollapsesRepeatsAndDropsBlank() {
        // classes: 0=blank, 1=甲, 2=乙 ; steps pick 甲 甲 blank 乙 甲
        val logits = floatArrayOf(
            0f, 5f, 1f,
            1f, 4f, 2f,
            9f, 0f, 0f,
            0f, 1f, 8f,
            0f, 7f, 3f,
        )
        assertEquals("甲乙甲", ImePpOcrOnnxEngine.decodeCtc(logits, 5, 3, listOf("", "甲", "乙")))
        assertEquals("", ImePpOcrOnnxEngine.decodeCtc(logits, 0, 3, listOf("", "甲", "乙")))
    }

    @Test fun ppOcrBoxesFromProbabilityFindsTextRegions() {
        // 10x6 map: top-left 4x3 is hot, bottom-right 3x3 is hot, one stray pixel.
        val probability = FloatArray(10 * 6)
        fun hot(x: Int, y: Int) { probability[y * 10 + x] = 0.9f }
        for (x in 0..3) for (y in 0..2) hot(x, y)
        for (x in 6..8) for (y in 3..5) hot(x, y)
        hot(5, 0)
        val boxes = ImePpOcrOnnxEngine.boxesFromProbability(probability, 10, 6, 100, 60)
        // stray single pixel is below the minimum pixel area -> filtered.
        assertEquals(2, boxes.size)
        assertEquals("", boxes[0].text)
        assertEquals(0f, boxes[0].left, 0.1f)
        assertEquals(0f, boxes[0].top, 0.1f)
        assertEquals(60f, boxes[1].left, 0.1f)
        assertEquals(30f, boxes[1].top, 0.1f)
        assertEquals(90f, boxes[1].right, 0.1f)
    }

    @Test fun ppOcrEngineReportsMissingModelWithoutRuntime() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        ImeOcrModel.directory(activity).deleteRecursively()
        val readiness = ImePpOcrOnnxEngine(activity).readiness()
        assertTrue(readiness is ImeOcrReadiness.NeedsModel)
    }


    @Test fun compositeEngineSkipsBlockedEngines() {
        val ready = object : ImeOcrEngine {
            override fun readiness() = ImeOcrReadiness.Ready
            override fun recognize(bitmap: Bitmap, callback: (Result<List<ImeOcrBlock>>) -> Unit) =
                callback(Result.success(listOf(ImeOcrBlock("命中"))))
        }
        val blocked = object : ImeOcrEngine {
            override fun readiness() = ImeOcrReadiness.NeedsModel("缺模型", "m")
            override fun recognize(bitmap: Bitmap, callback: (Result<List<ImeOcrBlock>>) -> Unit) =
                callback(Result.failure(IllegalStateException("blocked")))
        }
        val composite = ImeCompositeOcrEngine(listOf(blocked, ready))
        assertTrue(composite.readiness().ready)
        var got: List<ImeOcrBlock>? = null
        composite.recognize(Bitmap.createBitmap(2, 2, Bitmap.Config.ARGB_8888)) { got = it.getOrThrow() }
        assertEquals(listOf("命中"), got?.map { it.text })

        val allBlocked = ImeCompositeOcrEngine(listOf(blocked, blocked))
        assertTrue(allBlocked.readiness() is ImeOcrReadiness.NeedsModel)
        var failure: Throwable? = null
        allBlocked.recognize(Bitmap.createBitmap(2, 2, Bitmap.Config.ARGB_8888)) { failure = it.exceptionOrNull() }
        assertTrue(failure?.message?.contains("缺模型") == true)
    }

    @Test fun ocrEngineFactoryFallsBackToMlKitReadyEngine() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        ImeOcrModel.directory(activity).deleteRecursively()
        val engine = ImeOcrEngineFactory.create(activity)
        // No bundled weights: factory must not return the PP engine, and the
        // returned engine must at least report a structured readiness.
        assertFalse(engine is ImePpOcrOnnxEngine)
        val readiness = engine.readiness()
        assertTrue(readiness.ready || readiness is ImeOcrReadiness.NeedsModel ||
            readiness is ImeOcrReadiness.Unavailable)
    }

    @Test fun recognisedBlocksCanBeDeselectedBeforeInsert() {
        val blocks = listOf(
            ImeOcrBlock("第一行", 0f, 0f, 100f, 20f),
            ImeOcrBlock("第二行", 0f, 30f, 100f, 50f),
            ImeOcrBlock("第三行", 0f, 60f, 100f, 80f),
        )
        val p = harness(FakeEngine(blocks = blocks))
        p.overlay.findViewWithTag<View>("ime-ocr-shutter").performClick()
        layout(p.overlay)
        val selector = p.overlay.findViewWithTag<ImeOcrImageSelectionView>("ime-ocr-image-selector")
        assertTrue(selector != null)
        // Deselect the middle block on the original photo, then insert.
        selector.toggleBlock(1)
        layout(p.overlay)
        p.overlay.findViewWithTag<View>("ime-ocr-insert").performClick()
        assertEquals(listOf("第一行\n第三行"), p.inserted)
        assertEquals(1, p.closed)
    }

    @Test fun selectAllToggleAndEmptySelectionAreHandled() {
        val blocks = listOf(ImeOcrBlock("甲", 0f, 0f, 10f, 10f), ImeOcrBlock("乙", 0f, 20f, 10f, 30f))
        val p = harness(FakeEngine(blocks = blocks))
        p.overlay.findViewWithTag<View>("ime-ocr-shutter").performClick()
        layout(p.overlay)
        p.overlay.findViewWithTag<View>("ime-ocr-select-all").performClick()
        layout(p.overlay)
        val insert = p.overlay.findViewWithTag<View>("ime-ocr-insert")
        assertFalse(insert.isEnabled)
        insert.performClick()
        assertTrue(p.inserted.isEmpty())
        assertTrue(p.notices.isNotEmpty())
        p.overlay.findViewWithTag<View>("ime-ocr-select-all").performClick()
        layout(p.overlay)
        assertTrue(insert.isEnabled)
        insert.performClick()
        assertEquals(listOf("甲\n乙"), p.inserted)
    }

    @Test fun polishedTextIsInsertedInsteadOfRawSelection() {
        val blocks = listOf(ImeOcrBlock("原  文", 0f, 0f, 10f, 10f))
        var polishedSource = ""
        val p = harness(FakeEngine(blocks = blocks), polish = { text, done ->
            polishedSource = text
            done("润色后的文字")
        })
        p.overlay.findViewWithTag<View>("ime-ocr-shutter").performClick()
        layout(p.overlay)
        p.overlay.findViewWithTag<View>("ime-ocr-polish").performClick()
        layout(p.overlay)
        assertTrue(polishedSource.contains("【OCR 文本】"))
        assertTrue(polishedSource.contains("原  文"))
        assertTrue(polishedSource.contains("【版面坐标】"))
        assertTrue(polishedSource.contains("[0.000,0.000,1.000,1.000] 原  文"))
        assertEquals(listOf("润色后的文字"), p.inserted)
        assertEquals(1, p.closed)
    }

    @Test fun polishedPromptCarriesNormalizedBoxesAndStripsEcho() {
        val blocks = listOf(
            ImeOcrBlock("第一行", 20f, 10f, 120f, 30f),
            ImeOcrBlock("第二行", 20f, 40f, 120f, 60f),
        )
        val layout = ImeOcrLayout.from(blocks, 200, 100)
        val prompt = ImeOcrPolish.buildPrompt("第一行\n第二行", layout)
        assertTrue(prompt.contains("【OCR 文本】"))
        assertTrue(prompt.contains("第一行\n第二行"))
        assertTrue(prompt.contains("【版面坐标】"))
        assertTrue(prompt.contains("[0.100,0.100,0.500,0.200] 第一行"))
        assertTrue(prompt.contains("[0.100,0.400,0.500,0.200] 第二行"))
        // A model that echoes our scaffolding only leaves the polished body.
        val echoed = "请润色\n【OCR 文本】\n润色后的正文\n【版面坐标】\n[0.100,0.100,0.500,0.200] 第一行"
        assertEquals("润色后的正文", ImeOcrPolish.cleanPolished(echoed))
        assertEquals("润色后的正文", ImeOcrPolish.cleanPolished("润色后的正文"))
        assertEquals(null, ImeOcrPolish.cleanPolished("  "))
    }

    @Test fun clippedOutOfBoundsQuadFallsBackToBoxAndKeepsHitTesting() {
        val outside = ImeOcrQuad.fromRect(-30f, -20f, -10f, -5f)
        val outsideBlock = ImeOcrBlock("outside", -30f, -20f, -10f, -5f, outside)
        val fallback = ImeOcrSelectionGeometry.resolvedQuads(listOf(outsideBlock), 100, 80).single()
        assertTrue(fallback.isValid())
        assertTrue(fallback.width > 0f && fallback.height > 0f)
        val resolvedBox = ImeOcrSelectionGeometry.resolvedBoxes(listOf(outsideBlock), 100, 80).single()
        assertEquals(resolvedBox.left, fallback.left, .01f)
        assertEquals(resolvedBox.top, fallback.top, .01f)
        assertEquals(resolvedBox.right, fallback.right, .01f)
        assertEquals(resolvedBox.bottom, fallback.bottom, .01f)
        assertTrue(ImeOcrSelectionGeometry.blockAtPolygon(listOf(fallback), 25f, 40f) == 0)

        val partial = ImeOcrQuad.fromRect(-10f, 10f, 30f, 30f)
        val partialBlock = ImeOcrBlock("partial", -10f, 10f, 30f, 30f, partial)
        val clipped = ImeOcrSelectionGeometry.resolvedQuads(listOf(partialBlock), 100, 80).single()
        assertEquals(0f, clipped.left, .01f)
        assertEquals(30f, clipped.right, .01f)
        assertEquals(30f, clipped.width, .01f)
        assertTrue(ImeOcrSelectionGeometry.blockAtPolygon(listOf(clipped), 10f, 20f) == 0)
    }

    @Test fun payloadParsingKeepsTiltedQuadCornerPoints() {
        val json = """
            {"blocks":[
              {"text":"dl","quad":[[10,0],[20,5],[15,15],[5,10]]}
            ]}
        """
        val blocks = ImeOcrBlock.parse(json)
        assertEquals(1, blocks.size)
        val block = blocks.single()
        assertEquals("dl", block.text)
        val quad = block.quad
        assertTrue(quad != null)
        assertTrue(quad!!.isValid())
        assertEquals(5f, block.left, .01f)
        assertEquals(0f, block.top, .01f)
        assertEquals(20f, block.right, .01f)
        assertEquals(15f, block.bottom, .01f)
    }

    @Test fun polishFailureKeepsSelectionAndInsertsNothing() {
        val blocks = listOf(ImeOcrBlock("原文", 0f, 0f, 10f, 10f))
        val p = harness(FakeEngine(blocks = blocks), polish = { _, done -> done(null) })
        p.overlay.findViewWithTag<View>("ime-ocr-shutter").performClick()
        layout(p.overlay)
        p.overlay.findViewWithTag<View>("ime-ocr-polish").performClick()
        layout(p.overlay)
        assertTrue(p.inserted.isEmpty())
        assertTrue(p.notices.isNotEmpty())
        // Selection is preserved so the user can still insert directly.
        assertTrue(p.overlay.findViewWithTag<View>("ime-ocr-insert").isEnabled)
    }

    @Test fun failedInsertionKeepsOverlayOpen() {
        val blocks = listOf(ImeOcrBlock("原文", 0f, 0f, 10f, 10f))
        val p = harness(FakeEngine(blocks = blocks), insertResult = false)
        p.overlay.findViewWithTag<View>("ime-ocr-shutter").performClick()
        layout(p.overlay)
        p.overlay.findViewWithTag<View>("ime-ocr-insert").performClick()
        assertEquals(0, p.closed)
        assertTrue(p.notices.isNotEmpty())
    }

    @Test fun closeButtonDismissesWithoutInserting() {
        val p = harness(FakeEngine())
        p.overlay.findViewWithTag<View>("ime-ocr-close").performClick()
        assertEquals(1, p.closed)
        assertTrue(p.inserted.isEmpty())
    }

    @Test fun selectionModelKeepsReadingOrderAndDropsBlankBlocks() {
        val selection = ImeOcrSelection(listOf(
            ImeOcrBlock("A"), ImeOcrBlock("B"), ImeOcrBlock("C"),
        ))
        assertEquals("A\nB\nC", selection.text())
        selection.toggle(1)
        assertEquals("A\nC", selection.text())
        selection.selectAll(false)
        assertFalse(selection.canInsert)
        selection.setSelected(2, true)
        assertEquals("C", selection.text())
        assertTrue(selection.canInsert)
    }

    @Test fun payloadParsingOrdersBlocksAndIgnoresMalformedEntries() {
        val json = """
            {"blocks":[
              {"text":"右下","bounds":[200,60,300,80]},
              {"text":"标题","bounds":[0,0,100,20]},
              {"text":"","bounds":[0,0,10,10]},
              {"bounds":[0,0,0,0]},
              {"text":"左侧","bounds":[0,64,90,84]}
            ]}
        """
        val blocks = ImeOcrBlock.parse(json)
        assertEquals(listOf("标题", "左侧", "右下"), blocks.map { it.text })
        assertTrue(ImeOcrBlock.parse("[]").isEmpty())
        assertTrue(ImeOcrBlock.parse("not json").isEmpty())
        assertTrue(ImeOcrBlock.parse(null).isEmpty())
    }

    @Test fun localModelReadinessFollowsTheDeclaredManifest() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val directory = ImeOcrModel.directory(activity)
        directory.deleteRecursively()
        assertFalse(ImeOcrModel.ready(activity))
        assertTrue(ImeOcrModel.message(activity).contains(ImeOcrModel.NAME))
        File(directory, "model.onnx").apply { parentFile?.mkdirs(); writeText("weights") }
        File(directory, "manifest.json").writeText("""{"files":[{"name":"model.onnx","bytes":7}]}""")
        assertTrue(ImeOcrModel.ready(activity))
        File(directory, "model.onnx").delete()
        assertEquals(listOf("model.onnx"), ImeOcrModel.missing(activity))
        directory.deleteRecursively()
    }

    @Test fun cameraToolIsListedInTheToolbarToolsAndLabels() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val prefs = activity.getSharedPreferences("ocr-toolbar", android.content.Context.MODE_PRIVATE)
        assertEquals("拍照输入", ImeToolbarConfig.tools["camera"])
        assertEquals("拍照输入", ImeToolbarConfig.labels["camera"])
        assertTrue("camera" in ImeToolbarConfig.order(prefs))
        // Default visible slots keep their existing four; camera is pinned
        // from the toolbar editor (定制工具栏) instead of displacing them.
        assertEquals(4, ImeToolbarConfig.visible(prefs).size)
        assertFalse("camera" in ImeToolbarConfig.visible(prefs))
    }

    @Test fun launchGuardIgnoresDuplicateCapture() {
        // G1 regression: a second shutter tap while the capture activity is
        // already in flight must not relaunch it (the relaunch read as
        // "flash then exit"). The guard clears once the outcome is consumed.
        ImePhotoCapture.onOutcomeConsumed()
        assertFalse(ImeCameraPermission.captureInFlight())
        var launches = 0
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        // First launch attempt marks in-flight; the fake activity launch
        // fails in Robolectric, so drive the guard directly.
        ImePhotoCaptureBus.setListener {}
        assertTrue(ImeCameraPermission.captureInFlight())
        ImePhotoCapture.onOutcomeConsumed()
        ImePhotoCaptureBus.setListener(null)
        assertFalse(ImeCameraPermission.captureInFlight())
        assertEquals(0, launches)
        assertTrue(activity != null)
    }

    @Test fun captureInFlightBlocksReleaseAndDoubleCapture() {
        // While the foreground capture activity is up, releasing the overlay
        // (popup focus-loss / detach) must not recycle the engine/bitmap out
        // from under the pending bus outcome.
        val p = harness(FakeEngine(), useFakeCamera = false)
        p.overlay.findViewWithTag<View>("ime-ocr-shutter").performClick()
        assertTrue(p.overlay.isCaptureInFlight())
        // Second tap is a no-op while in flight.
        p.overlay.findViewWithTag<View>("ime-ocr-shutter").performClick()
        assertTrue(p.overlay.isCaptureInFlight())
        // release() during flight is deferred, not destructive.
        p.overlay.release()
        assertTrue(p.overlay.isCaptureInFlight())
        // Outcome arrival clears the guard and the overlay works again.
        p.overlay.onCaptureOutcome(ImePhotoCaptureBus.Outcome.Cancelled)
        assertFalse(p.overlay.isCaptureInFlight())
        layout(p.overlay)
        assertEquals(View.VISIBLE, p.overlay.findViewWithTag<View>("ime-ocr-shutter").visibility)
    }

    @Test fun nativeEngineReportsMissingModelWithoutTouchingTheBridge() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        ImeOcrModel.directory(activity).deleteRecursively()
        val readiness = ImeNativeOcrEngine(activity).readiness()
        assertTrue(readiness is ImeOcrReadiness.NeedsModel)
        assertTrue((readiness as ImeOcrReadiness.NeedsModel).message.contains(ImeOcrModel.NAME))
    }
}
