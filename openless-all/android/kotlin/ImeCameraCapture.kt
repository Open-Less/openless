package com.openless.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.ExifInterface
import android.os.Build
import android.provider.MediaStore
import android.util.Log
import android.view.TextureView
import androidx.core.content.FileProvider
import java.io.File

/**
 * Geometry for the floating camera card.
 *
 * The preview container must match the camera's real output ratio instead of
 * a fixed height. PreviewView.FILL_CENTER over a fixed-height box crops the
 * live image, so what the user framed was not what got captured. CameraX
 * reports the preview buffer in sensor coordinates plus the rotation needed
 * to reach the display; rotating by 90/270 swaps width and height, so
 * [displayAspect] returns the ratio the floating card must adopt.
 */
internal object ImeCameraCardGeometry {
    const val RATIO_4_3_PORTRAIT = 3f / 4f
    const val RATIO_4_3_LANDSCAPE = 4f / 3f
    const val RATIO_16_9_PORTRAIT = 9f / 16f
    const val RATIO_16_9_LANDSCAPE = 16f / 9f

    /** Width/height ratio in display orientation for a sensor preview buffer. */
    fun displayAspect(resolutionWidth: Int, resolutionHeight: Int, rotationDegrees: Int): Float {
        if (resolutionWidth <= 0 || resolutionHeight <= 0) return 0f
        val normalized = ((rotationDegrees % 360) + 360) % 360
        val quarterTurn = normalized == 90 || normalized == 270
        val width = if (quarterTurn) resolutionHeight else resolutionWidth
        val height = if (quarterTurn) resolutionWidth else resolutionHeight
        if (height <= 0) return 0f
        return width.toFloat() / height.toFloat()
    }

    /** Initial ratio used until CameraX publishes the bound resolution (4:3 sensor). */
    fun defaultDisplayAspect(portrait: Boolean): Float =
        if (portrait) RATIO_4_3_PORTRAIT else RATIO_4_3_LANDSCAPE

    /** Keeps the ratio sane across unusual camera HALs and test fakes. */
    fun sanitizeAspect(aspect: Float): Float? {
        if (!aspect.isFinite() || aspect <= 0f) return null
        return aspect.coerceIn(.25f, 4f)
    }

    /**
     * Largest width x height inside maxWidth x maxHeight that keeps [aspect]
     * (width / height) exactly. Both sides come from the same scale so the
     * preview is never stretched or letterboxed inside its rounded frame.
     */
    fun fitPreviewBox(maxWidth: Int, maxHeight: Int, aspect: Float): Pair<Int, Int> {
        if (maxWidth <= 0 || maxHeight <= 0) return 1 to 1
        val safe = sanitizeAspect(aspect) ?: 1f
        var width = maxWidth
        var height = kotlin.math.round(width / safe).toInt().coerceAtLeast(1)
        if (height > maxHeight) {
            height = maxHeight
            width = kotlin.math.round(height * safe).toInt().coerceAtLeast(1)
        }
        return width.coerceAtMost(maxWidth) to height.coerceAtMost(maxHeight)
    }
}

/**
 * Camera surface used by unit tests. The production capture path no longer
 * runs a preview inside the IME window: [ImeCameraCaptureActivity] owns the
 * foreground camera lifecycle and this seam only remains for fakes.
 */
internal interface ImeCameraPreview {
    fun start(view: TextureView, onError: (String) -> Unit)
    fun capture(onPicture: (Bitmap) -> Unit, onError: (String) -> Unit)
    fun release()
}

/** Permission helper mirroring the microphone flow: launch an activity when needed. */
internal object ImeCameraPermission {
    fun granted(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.M ||
            context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    /**
     * Returns true only when permission is already held. When it is not, this
     * launches the translucent permission activity and returns false — the
     * caller must NOT treat "launch succeeded" as "granted" (the old code
     * did `launched && granted(context)`, which raced the async grant and
     * immediately re-entered `begin()` as if permission had been denied).
     * Resume happens through [OpenLessPermissionBridge]'s one-shot listener.
     */
    fun ensure(context: Context): Boolean {
        if (granted(context)) return true
        runCatching {
            context.startActivity(Intent(context, CameraPermissionActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            })
        }.onFailure {
            Log.w("ImeCameraPermission", "failed to launch camera permission activity", it)
        }
        // Permission grant is asynchronous (translucent activity + system
        // dialog); report "not granted yet" and let the bridge resume us.
        return false
    }

    /**
     * Whether the IME-side capture handshake is still awaiting its outcome.
     * The [ImePhotoCaptureBus] listener is the single source of truth: it is
     * cleared only when the overlay is dismissed, so a non-null listener
     * means a launch is in flight or a result is pending delivery.
     */
    internal fun captureInFlight(): Boolean = ImePhotoCaptureBus.hasListener()
}

/**
 * Host seam for hiding the keyboard while the floating capture card is up and
 * restoring it once the card finishes. The production IME is an
 * InputMethodService, so [hideForCapture] resolves it directly and calls
 * requestHideSelf/requestShowSelf; tests can attach a fake host.
 */
internal interface ImeOcrKeyboardHost {
    fun hideKeyboard()
    fun showKeyboard()
}

internal object ImeOcrKeyboardGate {
    private var testHost: ImeOcrKeyboardHost? = null
    private var activeHost: ImeOcrKeyboardHost? = null
    private var hidden = false

    internal val hiddenForTest: Boolean get() = hidden

    /** Hides the keyboard once before launching the capture card. */
    fun hideForCapture(context: Context) {
        if (hidden) return
        val host = testHost ?: (context as? android.inputmethodservice.InputMethodService)?.let { service ->
            object : ImeOcrKeyboardHost {
                override fun hideKeyboard() {
                    runCatching { service.requestHideSelf(0) }
                }

                override fun showKeyboard() {
                    runCatching { service.requestShowSelf(0) }
                }
            }
        } ?: return
        activeHost = host
        hidden = true
        runCatching { host.hideKeyboard() }
    }

    /** Restores the keyboard after the capture card closes/delivers. */
    fun restoreAfterCapture() {
        if (!hidden) return
        hidden = false
        val host = activeHost ?: return
        activeHost = null
        runCatching { host.showKeyboard() }
    }

    internal fun attachForTest(host: ImeOcrKeyboardHost?) {
        testHost = host
        activeHost = null
        hidden = false
    }

    internal fun resetForTest() {
        testHost = null
        activeHost = null
        hidden = false
    }
}

/**
 * One-way result channel from the foreground capture activity back to the IME
 * overlay. The IME window loses focus while the activity is on top, so an
 * activity-result callback cannot be used; the activity publishes here and
 * the overlay consumes. If no listener is registered, delivery returns false
 * and the capture card retains the result.
 */
internal object ImePhotoCaptureBus {
    sealed interface Outcome {
        /** A photo was captured and OCR already ran; [bitmap] is downscaled for the preview. */
        data class Recognized(val bitmap: Bitmap, val blocks: List<ImeOcrBlock>) : Outcome
        /**
         * The user finished selecting text inside the floating capture card.
         * The activity owns the camera/photo surface, so the IME service keeps
         * owning the InputConnection: it inserts [text] directly, or runs the
         * existing local polish pipeline first when [polished] is true.
         * [layoutContext] carries the selected boxes' normalized `[x,y,w,h]`
         * layout notes so a polish model can understand columns/paragraphs.
         */
        data class Commit(
            val text: String,
            val polished: Boolean = false,
            val layoutContext: String = "",
            val completion: ((CommitResult) -> Unit)? = null,
        ) : Outcome
        /** The user backed out of the camera without taking a photo. */
        data object Cancelled : Outcome
        /** Capturing or recognising failed with a user-readable reason. */
        data class Failed(val message: String) : Outcome
    }

    enum class CommitResult { INSERTED, RETRY, UNCONFIRMED }

    @Volatile private var listener: ((Outcome) -> Unit)? = null

    fun setListener(value: ((Outcome) -> Unit)?) {
        listener = value
    }

    fun hasListener(): Boolean = listener != null

    /** Returns false when nobody is listening (the IME panel is gone). */
    fun deliver(outcome: Outcome): Boolean {
        val target = listener ?: return false
        target(outcome)
        return true
    }

    /** Test seam: drop any registered listener. */
    internal fun resetForTest() {
        listener = null
    }
}

/** Bitmap helpers for captured photos: EXIF orientation and size bounds for OCR. */
internal object ImePhotoImages {
    const val MAX_OCR_DIMENSION = 1600
    const val MAX_THUMBNAIL_DIMENSION = 480

    fun rotateByExif(bitmap: Bitmap, orientation: Int): Bitmap {
        val degrees = when (orientation) {
            ExifInterface.ORIENTATION_ROTATE_90 -> 90f
            ExifInterface.ORIENTATION_ROTATE_180 -> 180f
            ExifInterface.ORIENTATION_ROTATE_270 -> 270f
            else -> return bitmap
        }
        val rotated = Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height,
            Matrix().apply { postRotate(degrees) }, true)
        if (rotated !== bitmap) bitmap.recycle()
        return rotated
    }

    fun rotateByExif(bitmap: Bitmap, file: File): Bitmap =
        rotateByExif(bitmap, runCatching { ExifInterface(file.path).getAttributeInt(
            ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL) }
            .getOrDefault(ExifInterface.ORIENTATION_NORMAL))

    /** Scales so the longest side fits [maxDimension]; never upscales. */
    fun bound(bitmap: Bitmap, maxDimension: Int = MAX_OCR_DIMENSION): Bitmap {
        val longest = maxOf(bitmap.width, bitmap.height)
        if (longest <= maxDimension || longest == 0) return bitmap
        val scale = maxDimension.toFloat() / longest
        val scaled = Bitmap.createScaledBitmap(bitmap,
            (bitmap.width * scale).toInt().coerceAtLeast(1),
            (bitmap.height * scale).toInt().coerceAtLeast(1), true)
        if (scaled !== bitmap) bitmap.recycle()
        return scaled
    }

    fun thumbnail(bitmap: Bitmap): Bitmap = bound(bitmap, MAX_THUMBNAIL_DIMENSION)

    internal fun sampleSize(width: Int, height: Int, maxDimension: Int): Int {
        require(maxDimension > 0)
        return Integer.highestOneBit((maxOf(width, height) / maxDimension).coerceAtLeast(1))
    }

    /** Consumes temporary camera outputs, never deletes an ordinary image. */
    fun loadBound(path: String, maxDimension: Int = MAX_OCR_DIMENSION): Bitmap? {
        val file = File(path)
        try {
            val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(path, options)
            if (options.outWidth <= 0 || options.outHeight <= 0 || maxDimension <= 0) return null
            options.inSampleSize = sampleSize(options.outWidth, options.outHeight, maxDimension)
            options.inJustDecodeBounds = false
            var bitmap = BitmapFactory.decodeFile(path, options) ?: return null
            try {
                bitmap = rotateByExif(bitmap, file)
                return bound(bitmap, maxDimension)
            } catch (error: Throwable) {
                bitmap.recycle()
                throw error
            }
        } catch (_: Exception) {
            return null
        } catch (_: OutOfMemoryError) {
            return null
        } finally {
            if (ImePhotoCapture.isCaptureFile(file)) {
                file.delete()
            }
        }
    }
}

/**
 * Launches photo capture for the OCR overlay.
 *
 * The IME service cannot request the camera permission or own a camera
 * lifecycle, so the primary path is the dedicated foreground
 * [ImeCameraCaptureActivity] (permission + CameraX preview/capture in one
 * activity, started with NEW_TASK). If that activity cannot be started, the
 * system camera app is the fallback; if that fails too, the overlay shows a
 * readable blocked message instead of silently doing nothing.
 */
internal object ImePhotoCapture {
    /**
     * Launches the foreground capture activity exactly once. A second tap
     * while the first capture is still in flight (preview showing, or the
     * system-camera fallback covering us) must be a no-op: re-launching a
     * `singleTask` activity with CLEAR_TOP on top of itself, or opening a
     * second system-camera intent, restarted the capture and read as the
     * "flash then exit" symptom.
     *
     * `NEW_TASK` is required because the caller is the IME service (a
     * non-Activity context) — Android 10+ background-activity-start
     * restrictions exempt IME-launched activities only via NEW_TASK from a
     * service context in practice, and CLEAR_TOP keeps a single instance.
     */
    @Volatile private var launchInFlight = false

    fun launch(context: Context): Boolean {
        if (launchInFlight) {
            Log.i(TAG, "photo capture already in flight; ignoring duplicate launch")
            return true
        }
        launchInFlight = true
        // Preserve the host IME visibility throughout the capture.
        if (launchActivity(context)) return true
        Log.w(TAG, "capture activity unavailable, falling back to system camera")
        val launched = launchSystemCamera(context)
        // The service-triggered system camera has no IME-owned activity to
        // report an outcome, so don't hold the duplicate-launch guard open
        // forever if that fallback is ever taken.
        if (launched) onOutcomeConsumed()
        if (!launched) launchInFlight = false
        return launched
    }

    /** Clears the in-flight guard; called when the capture outcome is consumed. */
    internal fun onOutcomeConsumed() {
        launchInFlight = false
    }

    internal fun isLaunchInFlight(): Boolean = launchInFlight

    /**
     * Marks a capture in flight for the in-IME overlay path (cam295), which
     * hosts the camera inside the IME window instead of launching
     * [ImeCameraCaptureActivity]; the duplicate-launch guard and the
     * terminal cleanup read the same flag.
     */
    internal fun launchInFlightMark() {
        launchInFlight = true
    }

    internal fun launchOnce(context: Context): Boolean {
        // Whether or not permission is already granted, the dedicated
        // activity owns the permission dialog and the preview.
        if (launchActivity(context)) return true
        Log.w(TAG, "capture activity unavailable, falling back to system camera")
        val launched = launchSystemCamera(context)
        // The service-triggered system camera has no IME-owned activity to
        // report an outcome, so don't hold the duplicate-launch guard open
        // forever if that fallback is ever taken.
        if (launched) onOutcomeConsumed()
        return launched
    }

    /**
     * Floating-card launch intent for [ImeCameraCaptureActivity].
     *
     * The activity has `taskAffinity=""` in the manifest and this intent adds
     * NEW_TASK | MULTIPLE_TASK, so the translucent card always lands in its
     * own task above the app the user is typing in. It never matches the
     * OpenLess main task (MainActivity is singleTask with the package
     * affinity), so the main app is never pulled to the foreground. Closing
     * the card finishes only this task and returns to the host editor with
     * its InputConnection/IME intact. NO_ANIMATION avoids flashing another
     * app behind the card and EXCLUDE_FROM_RECENTS keeps the transient card
     * out of the recents stack.
     */
    internal fun captureActivityIntent(context: Context): Intent =
        Intent(context, ImeCameraCaptureActivity::class.java).apply {
            addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_MULTIPLE_TASK or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_NO_ANIMATION or
                    Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS,
            )
        }

    internal fun launchActivity(context: Context): Boolean = runCatching {
        context.startActivity(captureActivityIntent(context))
        true
    }.getOrElse {
        Log.w(TAG, "failed to start capture activity", it)
        false
    }

    /**
     * Opens the device camera app writing into a FileProvider file.
     * Returns the created file (the caller that owns the activity result
     * watches it), or null when no camera app answered.
     */
    internal fun systemCameraIntent(context: Context, output: File): Intent? {
        val uri = runCatching { FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", output) }
            .getOrNull() ?: return null
        return Intent(MediaStore.ACTION_IMAGE_CAPTURE).apply {
            putExtra(MediaStore.EXTRA_OUTPUT, uri)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }

    internal fun launchSystemCamera(context: Context): Boolean {
        val output = captureFile(context)
        val intent = systemCameraIntent(context, output) ?: return false
        return runCatching {
            context.startActivity(intent)
            storePendingOutput(output)
            true
        }.getOrElse {
            Log.w(TAG, "failed to start system camera", it)
            false
        }
    }

    @Volatile private var captureDirectory: File? = null

    internal fun isCaptureFile(file: File): Boolean =
        file.absoluteFile.parentFile == captureDirectory && file.name.startsWith("ocr-") && file.extension == "jpg"

    internal fun captureFile(context: Context): File {
        val directory = File(context.cacheDir, "ocr-captures").apply { mkdirs() }
        captureDirectory = directory.absoluteFile
        return File(directory, "ocr-${java.util.UUID.randomUUID()}.jpg")
    }

    @Volatile private var pendingOutput: File? = null

    internal fun storePendingOutput(file: File?) {
        pendingOutput = file
    }

    internal fun pendingOutput(): File? = pendingOutput

    private const val TAG = "OpenLessPhotoCapture"
}
