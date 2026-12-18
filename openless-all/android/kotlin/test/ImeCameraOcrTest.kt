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
    ): Harness {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val inserted = mutableListOf<String>()
        val notices = mutableListOf<String>()
        lateinit var result: Harness
        val overlay = ImeCameraOcrOverlay(
            activity, ImePalette.resolve(false), engine, { FakeCamera() }, false,
            insert = { text -> if (insertResult) { inserted.add(text); true } else false },
            polish = polish ?: { _, done -> done(null) },
            notice = { notices.add(it) },
            requestPermission = { permission },
            requestClose = { result.closed++ },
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

    @Test fun missingModelShowsReadinessPromptWithoutCrashing() {
        val readiness = ImeOcrReadiness.NeedsModel("拍照输入需要本地 OCR 模型（openless-ocr-zh-v1）。", ImeOcrModel.NAME)
        val p = harness(FakeEngine(readiness))
        val message = p.overlay.findViewWithTag<TextView>("ime-ocr-message")
        assertEquals(View.VISIBLE, message.visibility)
        assertTrue(message.text.toString().contains("OCR"))
        assertEquals(View.VISIBLE, p.overlay.findViewWithTag<View>("ime-ocr-retry").visibility)
        assertEquals(View.GONE, p.overlay.findViewWithTag<View>("ime-ocr-shutter").visibility)
        assertEquals(0, p.inserted.size)
    }

    @Test fun deniedCameraPermissionExplainsAndOffersRetry() {
        val p = harness(FakeEngine(), permission = false)
        val message = p.overlay.findViewWithTag<TextView>("ime-ocr-message")
        assertEquals(View.VISIBLE, message.visibility)
        assertTrue(message.text.toString().contains("相机权限"))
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
        assertTrue(p.overlay.findViewWithTag<View>("ime-ocr-block-0") != null)
        // Deselect the middle block, then insert.
        p.overlay.findViewWithTag<View>("ime-ocr-block-1").performClick()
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
        assertEquals("原  文", polishedSource)
        assertEquals(listOf("润色后的文字"), p.inserted)
        assertEquals(1, p.closed)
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

    @Test fun nativeEngineReportsMissingModelWithoutTouchingTheBridge() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        ImeOcrModel.directory(activity).deleteRecursively()
        val readiness = ImeNativeOcrEngine(activity).readiness()
        assertTrue(readiness is ImeOcrReadiness.NeedsModel)
        assertTrue((readiness as ImeOcrReadiness.NeedsModel).message.contains(ImeOcrModel.NAME))
    }
}
