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

    /** Returns true when already granted; otherwise opens the translucent activity. */
    fun ensure(context: Context): Boolean {
        if (granted(context)) return true
        val launched = runCatching {
            context.startActivity(Intent(context, CameraPermissionActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            })
            true
        }.getOrElse {
            Log.w("ImeCameraPermission", "failed to launch camera permission activity", it)
            false
        }
        return launched && granted(context)
    }
}

/**
 * One-way result channel from the foreground capture activity back to the IME
 * overlay. The IME window loses focus while the activity is on top, so an
 * activity-result callback cannot be used; the activity publishes here and
 * the overlay consumes. If no listener is registered (IME was restarted or
 * the panel was dismissed meanwhile) [deliver] returns false and the caller
 * falls back to putting the recognised text on the clipboard.
 */
internal object ImePhotoCaptureBus {
    sealed interface Outcome {
        /** A photo was captured and OCR already ran; [bitmap] is downscaled for the preview. */
        data class Recognized(val bitmap: Bitmap, val blocks: List<ImeOcrBlock>) : Outcome
        /** The user backed out of the camera without taking a photo. */
        data object Cancelled : Outcome
        /** Capturing or recognising failed with a user-readable reason. */
        data class Failed(val message: String) : Outcome
    }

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

    fun loadBound(path: String, maxDimension: Int = MAX_OCR_DIMENSION): Bitmap? {
        val decoded = runCatching { BitmapFactory.decodeFile(path) }.getOrNull() ?: return null
        return bound(rotateByExif(decoded, File(path)), maxDimension)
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
    fun launch(context: Context): Boolean {
        if (ImeCameraPermission.granted(context)) {
            if (launchActivity(context)) return true
            Log.w(TAG, "capture activity unavailable, falling back to system camera")
            return launchSystemCamera(context)
        }
        // No permission yet: the dedicated activity requests it itself and
        // continues straight into the preview once granted.
        if (launchActivity(context)) return true
        Log.w(TAG, "capture activity unavailable without permission, opening system camera")
        return launchSystemCamera(context)
    }

    internal fun launchActivity(context: Context): Boolean = runCatching {
        context.startActivity(Intent(context, ImeCameraCaptureActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        })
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

    internal fun captureFile(context: Context): File {
        val directory = File(context.cacheDir, "ocr-captures").apply { mkdirs() }
        return File(directory, "ocr-${System.currentTimeMillis()}.jpg")
    }

    @Volatile private var pendingOutput: File? = null

    internal fun storePendingOutput(file: File?) {
        pendingOutput = file
    }

    internal fun pendingOutput(): File? = pendingOutput

    private const val TAG = "OpenLessPhotoCapture"
}
