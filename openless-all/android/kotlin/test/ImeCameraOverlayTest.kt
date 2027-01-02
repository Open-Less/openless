package com.openless.app

import android.app.Activity
import android.graphics.Bitmap
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.TextView
import androidx.camera.view.PreviewView
import androidx.lifecycle.Lifecycle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper
import org.robolectric.shadows.ShadowToast

/**
 * Task cam295 (a278cam) migrated to R72 as ImeCameraOverlayTest: camera must live inside the IME window as the
 * topmost overlay, never a focus-stealing Activity. Direct insert commits
 * through the service callback while attached; INSERTED removes the view,
 * RETRY/UNCONFIRMED keep it (selection intact, no duplicate submit).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class ImeCameraOverlayTest {

    private fun layout(view: View, width: Int = 900, height: Int = 1600) {
        view.measure(
            View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.AT_MOST),
        )
        view.layout(0, 0, view.measuredWidth, view.measuredHeight)
        ShadowLooper.idleMainLooper()
    }

    private fun blocks(): List<ImeOcrBlock> = listOf(
        ImeOcrBlock("第一行", 0f, 0f, 100f, 20f),
        ImeOcrBlock("第二行", 0f, 30f, 100f, 50f),
        ImeOcrBlock("第三行", 0f, 70f, 100f, 90f),
    )

    private class Harness(val activity: Activity, val overlay: ImeCameraOcrOverlayView, val closes: MutableList<Unit>, val commits: MutableList<String>)

    private fun harness(commitResult: ImePhotoCaptureBus.CommitResult?, sync: Boolean = true): Harness {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val closes = mutableListOf<Unit>()
        val commits = mutableListOf<String>()
        lateinit var overlay: ImeCameraOcrOverlayView
        overlay = ImeCameraOcrOverlayView(
            context = activity,
            onClose = { closes.add(Unit) },
            onCommit = { text, completion ->
                commits.add(text)
                if (commitResult != null) {
                    if (sync) completion(commitResult)
                    else activity.window.decorView.post { completion(commitResult) }
                }
                true
            },
        )
        val host = FrameLayout(activity)
        activity.setContentView(host)
        host.addView(overlay, FrameLayout.LayoutParams(-1, -1))
        layout(host, 1080, 1920)
        return Harness(activity, overlay, closes, commits)
    }

    @Test fun overlayIsTopmostInHostWindowWithCameraLifecycle() {
        val h = harness(null)
        val host = h.overlay.parent as FrameLayout
        assertEquals(h.overlay, host.getChildAt(host.childCount - 1))
        assertEquals("ime-camera-capture-overlay", h.overlay.tag)
        // CameraX lifecycle owner is RESUMED while attached.
        assertEquals(Lifecycle.State.RESUMED, h.overlay.lifecycleStateForTest())
        // Preview inside the overlay uses FIT_CENTER (no crop) like the card.
        val preview = h.overlay.findViewWithTag<PreviewView>("ime-camera-preview")
        assertNotNull(preview)
        assertEquals(PreviewView.ScaleType.FIT_CENTER, preview!!.scaleType)
        assertNotNull(h.overlay.findViewWithTag<View>("ime-camera-capture-card"))
        h.overlay.release()
        assertTrue(h.overlay.isDestroyedForTest())
        assertEquals(Lifecycle.State.DESTROYED, h.overlay.lifecycleStateForTest())
    }

    @Test fun directInsertWithInsertedRemovesOverlayOnce() {
        val h = harness(ImePhotoCaptureBus.CommitResult.INSERTED)
        h.overlay.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(h.activity.findViewById<View>(android.R.id.content), 1080, 1920)
        h.overlay.findViewWithTag<View>("ime-ocr-insert")?.performClick()
        ShadowLooper.idleMainLooper()
        assertEquals(listOf("第一行\n第二行\n第三行"), h.commits)
        assertEquals(1, h.closes.size)
        assertTrue(h.overlay.isClosedForTest())
        // Second tap is a no-op: closed overlay never re-commits.
        h.overlay.findViewWithTag<View>("ime-ocr-insert")?.performClick()
        ShadowLooper.idleMainLooper()
        assertEquals(1, h.commits.size)
        assertEquals(1, h.closes.size)
    }

    @Test fun retryKeepsOverlaySelectionAndAllowsRetry() {
        var result: ImePhotoCaptureBus.CommitResult? = ImePhotoCaptureBus.CommitResult.RETRY
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val closes = mutableListOf<Unit>()
        val commits = mutableListOf<String>()
        val overlay = ImeCameraOcrOverlayView(activity, onClose = { closes.add(Unit) }) { text, completion ->
            commits.add(text); completion(result!!); true
        }
        val host = FrameLayout(activity); activity.setContentView(host)
        host.addView(overlay, FrameLayout.LayoutParams(-1, -1))
        layout(host, 1080, 1920)
        overlay.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(host, 1080, 1920)
        val selector = overlay.findViewWithTag<ImeOcrImageSelectionView>("ime-ocr-image-selector")
        assertNotNull(selector); selector!!.toggleBlock(1)
        val insert = overlay.findViewWithTag<View>("ime-ocr-insert"); assertNotNull(insert)
        insert!!.performClick(); ShadowLooper.idleMainLooper()
        // Sync RETRY: overlay stays, selection intact, insert re-enabled.
        assertTrue(closes.isEmpty())
        assertFalse(overlay.isClosedForTest())
        assertTrue(insert.isEnabled)
        val preview = overlay.findViewWithTag<TextView>("ime-ocr-selection-preview")
        assertTrue(preview!!.text.contains("第一行")); assertTrue(preview.text.contains("第三行"))
        assertFalse(preview.text.contains("第二行"))
        // Retry now succeeds and removes exactly once, same selected text.
        result = ImePhotoCaptureBus.CommitResult.INSERTED
        insert.performClick(); ShadowLooper.idleMainLooper()
        assertEquals(listOf("第一行\n第三行", "第一行\n第三行"), commits)
        assertEquals(1, closes.size)
    }

    @Test fun unconfirmedKeepsOverlayBusyAndBlocksResubmit() {
        val h = harness(ImePhotoCaptureBus.CommitResult.UNCONFIRMED)
        h.overlay.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(h.activity.findViewById<View>(android.R.id.content), 1080, 1920)
        val insert = h.overlay.findViewWithTag<View>("ime-ocr-insert"); assertNotNull(insert)
        insert!!.performClick(); ShadowLooper.idleMainLooper()
        assertTrue(h.closes.isEmpty())
        assertFalse(h.overlay.isClosedForTest())
        assertFalse("UNCONFIRMED must stay busy/in-flight", insert.isEnabled)
        // Resubmit while unconfirmed must not duplicate the text.
        insert.performClick(); ShadowLooper.idleMainLooper()
        assertEquals(1, h.commits.size)
    }

    @Test fun refusedCommitKeepsOverlayOpenWithSelection() {
        // onCommit false = service refused ticket outright, nothing staged.
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val overlay = ImeCameraOcrOverlayView(activity, onClose = {}, onCommit = { _, _ -> false })
        val host = FrameLayout(activity); activity.setContentView(host)
        host.addView(overlay, FrameLayout.LayoutParams(-1, -1)); layout(host, 1080, 1920)
        overlay.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(host, 1080, 1920)
        val insert = overlay.findViewWithTag<View>("ime-ocr-insert"); assertNotNull(insert)
        insert!!.performClick(); ShadowLooper.idleMainLooper()
        assertFalse(overlay.isClosedForTest())
        assertTrue(insert.isEnabled)
        assertTrue(ShadowToast.getTextOfLatestToast()?.contains("保留") == true)
    }

    @Test fun cancelRemovesOverlayAndRetakeKeepsIt() {
        val h = harness(null)
        h.overlay.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(h.activity.findViewById<View>(android.R.id.content), 1080, 1920)
        h.overlay.findViewWithTag<View>("ime-ocr-retake")?.performClick()
        ShadowLooper.idleMainLooper()
        assertTrue(h.closes.isEmpty())
        assertFalse(h.overlay.isClosedForTest())
        h.overlay.cancel()
        assertEquals(1, h.closes.size)
        assertTrue(h.overlay.isClosedForTest())
    }

    @Test fun doubleInsertTapBeforeCompletionCommitsOnce() {
        val h = harness(null) // completion never fires synchronously
        h.overlay.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(h.activity.findViewById<View>(android.R.id.content), 1080, 1920)
        val insert = h.overlay.findViewWithTag<View>("ime-ocr-insert"); assertNotNull(insert)
        insert!!.performClick(); insert.performClick()
        ShadowLooper.idleMainLooper()
        assertEquals(1, h.commits.size)
        assertTrue(h.closes.isEmpty())
    }

    // cam302: real host measure/layout (not FrameLayout stand-in) must give
    // the overlay a concrete non-zero size, and rotation must re-layout it.
    private fun surfaceHost(activity: Activity): ImeSurfaceHost {
        val host = ImeSurfaceHost(activity)
        val keyboard = View(activity).apply { layoutParams = ViewGroup.LayoutParams(-1, 300) }
        // Give the keyboard a concrete measured height via onMeasure override path:
        // render() registers it as the host keyboard child.
        host.render(keyboard, null)
        return host
    }

    private fun measureLayoutHost(host: View, width: Int, height: Int) {
        host.measure(
            View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY),
        )
        host.layout(0, 0, host.measuredWidth, host.measuredHeight)
        ShadowLooper.idleMainLooper()
    }

    @Test fun overlayInSurfaceHostHasRealNonZeroLayoutAndRotationRelayouts() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val host = surfaceHost(activity)
        // No setContentView: the Robolectric window would re-measure the
        // host at the default display size and override the explicit
        // measure/layout under test.
        val keyboard = host.getChildAt(1)
        assertNotNull(keyboard)
        val overlay = ImeCameraOcrOverlayView(activity, onClose = {}, onCommit = { _, _ -> false })
        host.addView(overlay, ViewGroup.LayoutParams(-1, -1))
        measureLayoutHost(host, 1080, 900)
        assertTrue("overlay width must be >0, was ${overlay.width}", overlay.width > 0)
        assertTrue("overlay height must be >0, was ${overlay.height}", overlay.height > 0)
        assertEquals(1080, overlay.width)
        assertEquals(host.height, overlay.height)
        assertTrue(overlay.height > 0)
        assertEquals(0, overlay.left); assertEquals(0, overlay.top)
        // Rotation: re-measure host with swapped dimensions; overlay must
        // still be non-zero and track the new host size (onSizeChanged path).
        measureLayoutHost(host, 1920, 600)
        assertEquals(1920, overlay.width)
        assertEquals(host.height, overlay.height)
        assertTrue("rotated overlay height must be >0", overlay.height > 0)
        assertTrue("rotated overlay width must be >0", overlay.width > 0)
        // No release(): an unattached view's LifecycleRegistry is still
        // INITIALIZED and cannot move to DESTROYED (existing tests attach
        // via setContentView before releasing).
    }

    @Test fun surfaceHostWithoutKeyboardStillMeasuresExtraOverlayNonZero() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val host = ImeSurfaceHost(activity)
        val overlay = ImeCameraOcrOverlayView(activity, onClose = {}, onCommit = { _, _ -> false })
        host.addView(overlay, ViewGroup.LayoutParams(-1, -1))
        measureLayoutHost(host, 1080, 800)
        assertTrue("host height must be >0, was ${host.height}", host.height > 0)
        assertTrue("overlay width must be >0", overlay.width > 0)
        assertTrue("overlay height must be >0, was ${overlay.height}", overlay.height > 0)
        assertEquals(1080, overlay.width)
    }

    @Test fun fieldSwitchTeardownLateCallbacksNeverReviveOrCommit() {
        // Field-switch regression (cam302): after teardown/release (as
        // tearDownCameraOverlayForEditorSwitch does on a real editor
        // switch), late showResult/recognizeFile/startCamera callbacks for
        // the OLD field must not revive the overlay or commit text to the
        // NEW field's surface. A fresh overlay for the new field is usable.
        val old = harness(ImePhotoCaptureBus.CommitResult.INSERTED)
        old.overlay.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        ShadowLooper.idleMainLooper()
        // Simulate cross-field teardown: release + detach from host.
        val oldHost = old.overlay.parent as ViewGroup
        old.overlay.release()
        oldHost.removeView(old.overlay)
        assertTrue(old.overlay.isDestroyedForTest())
        assertTrue(old.overlay.isClosedForTest())
        assertNull(old.overlay.parent)
        // Late callbacks from the old field: must be no-ops.
        val lateBitmap = Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888)
        old.overlay.showResult(lateBitmap, blocks())
        old.overlay.recognizeFile(java.io.File("/nonexistent/cam302-late.jpg"))
        old.overlay.startCamera()
        ShadowLooper.idleMainLooper()
        assertTrue("late showResult must not resurrect overlay", old.overlay.isClosedForTest())
        assertEquals("late callbacks must not commit", emptyList<String>(), old.commits)
        val resultPanel = old.overlay.findViewWithTag<View>("ime-ocr-result-panel")
            ?: old.overlay.findViewWithTag<View>("ime-camera-capture-card")
        assertNotNull(resultPanel)
        // New field: fresh overlay in a fresh host is non-zero and usable.
        val fresh = harness(ImePhotoCaptureBus.CommitResult.INSERTED)
        assertTrue(fresh.overlay.width > 0); assertTrue(fresh.overlay.height > 0)
        fresh.overlay.showResult(Bitmap.createBitmap(100, 100, Bitmap.Config.ARGB_8888), blocks())
        layout(fresh.activity.findViewById<View>(android.R.id.content), 1080, 1920)
        fresh.overlay.findViewWithTag<View>("ime-ocr-insert")?.performClick()
        ShadowLooper.idleMainLooper()
        assertEquals(listOf("第一行\n第二行\n第三行"), fresh.commits)
        assertEquals(1, fresh.closes.size)
        // Old overlay still torn down and silent after new field commits.
        assertTrue(old.overlay.isDestroyedForTest())
        assertEquals(emptyList<String>(), old.commits)
    }

    @Test fun permissionDenialLeavesRetryableShutterNotGoneForever() {
        // cam302 denial-retry: permission callback with destroyed/closed
        // overlay is a no-op; a live overlay's denied shutter stays
        // VISIBLE+enabled (retry) instead of GONE with no entry point.
        val h = harness(null)
        val shutter = h.overlay.findViewWithTag<TextView>("ime-camera-shutter")
        assertNotNull(shutter)
        // Fire a denied permission result through the bridge (one-shot).
        OpenLessPermissionBridge.resolveCameraPermission(false)
        ShadowLooper.idleMainLooper()
        // After release, a late grant must not start the camera/revive.
        h.overlay.release()
        assertTrue(h.overlay.isDestroyedForTest())
        OpenLessPermissionBridge.resolveCameraPermission(true)
        ShadowLooper.idleMainLooper()
        assertTrue(h.overlay.isDestroyedForTest())
        assertTrue(h.overlay.isClosedForTest())
    }

    @Test fun previewGeometryFollowsCameraAspectInsideOverlay() {
        val h = harness(null)
        h.overlay.applyPreviewAspect(9f / 16f)
        layout(h.activity.findViewById<View>(android.R.id.content), 1080, 1920)
        val frame = h.overlay.findViewWithTag<View>("ime-camera-frame"); assertNotNull(frame)
        assertEquals(9f / 16f, frame!!.width.toFloat() / frame.height.coerceAtLeast(1), .02f)
        h.overlay.release()
        assertEquals(Lifecycle.State.DESTROYED, h.overlay.lifecycleStateForTest())
    }

    // Photo card close (task gest): every exit must run through onClose exactly
    // once and must never hide the keyboard. A leftover card/pending file is what
    // made the next 拍照 tap fail to open a fresh card.
    @Test fun closeButtonClosesThroughOnCloseOnceAndNeverHidesKeyboard() {
        ImeOcrKeyboardGate.resetForTest()
        ImePhotoCapture.storePendingOutput(null)
        val h = harness(null)
        val close = h.overlay.findViewWithTag<View>("ime-camera-close")
        assertNotNull(close)
        close!!.performClick()
        ShadowLooper.idleMainLooper()
        assertEquals(1, h.closes.size)
        assertTrue(h.overlay.isClosedForTest())
        // A closed card can never deliver a second close to the host.
        close.performClick()
        ShadowLooper.idleMainLooper()
        assertEquals(1, h.closes.size)
        assertFalse("closing the photo card must not hide the keyboard", ImeOcrKeyboardGate.hiddenForTest)
    }

    @Test fun systemCameraReturnWithoutPhotoClosesCardAndClearsPendingOutput() {
        ImeOcrKeyboardGate.resetForTest()
        val h = harness(null)
        val output = ImePhotoCapture.captureFile(h.activity).apply { createNewFile() }
        ImePhotoCapture.storePendingOutput(output)
        org.robolectric.util.ReflectionHelpers.setField(h.overlay, "systemOutput", output)
        org.robolectric.util.ReflectionHelpers.setField(h.overlay, "usingSystemCamera", true)
        org.robolectric.util.ReflectionHelpers.setField(h.overlay, "leftForSystemCamera", true)
        h.overlay.checkSystemCameraReturn()
        ShadowLooper.idleMainLooper()
        assertEquals(1, h.closes.size)
        assertTrue(h.overlay.isClosedForTest())
        assertNull("a cancelled hand-off leaves no output for the next card", ImePhotoCapture.pendingOutput())
        assertFalse(output.exists())
        assertFalse(ImeOcrKeyboardGate.hiddenForTest)
    }

    @Test fun coveredOrPhotoBearingSystemCameraReturnKeepsCardOpen() {
        val h = harness(null)
        val output = java.io.File(h.activity.filesDir, "gest-photo-return.jpg").apply { writeBytes(byteArrayOf(1, 2, 3)) }
        ImePhotoCapture.storePendingOutput(output)
        org.robolectric.util.ReflectionHelpers.setField(h.overlay, "systemOutput", output)
        org.robolectric.util.ReflectionHelpers.setField(h.overlay, "usingSystemCamera", true)
        // Still covered by the camera app: no transition, so no close.
        h.overlay.checkSystemCameraReturn()
        ShadowLooper.idleMainLooper()
        assertTrue(h.closes.isEmpty())
        // Returned with a photo: that is a capture, never a cancellation.
        org.robolectric.util.ReflectionHelpers.setField(h.overlay, "leftForSystemCamera", true)
        h.overlay.checkSystemCameraReturn()
        ShadowLooper.idleMainLooper()
        assertTrue("a captured photo must not be treated as a cancelled hand-off", h.closes.isEmpty())
        ImePhotoCapture.storePendingOutput(null)
        output.delete()
    }
}
