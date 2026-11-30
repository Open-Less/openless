package com.openless.app.mainui.capture

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build

/** User-facing adapters may call this only for an already registered admission.
 * Permission completion never calls it implicitly and no Activity is opened.
 */
object CapturePromotionLauncher {
    sealed class Result {
        /** Android accepted scheduling, NOT foreground promotion/audio success. */
        object Scheduled : Result()
        data class Rejected(val failure: CapturePromotionFailure) : Result()
    }

    fun request(context: Context, request: CapturePromotionRequest): Result {
        val app = context.applicationContext ?: return Result.Rejected(CapturePromotionFailure.GATEWAY_UNAVAILABLE)
        val gateway = (app as? CaptureGatewayOwner)?.captureGateway
            ?: return Result.Rejected(CapturePromotionFailure.GATEWAY_UNAVAILABLE)
        fun reject(reason: CapturePromotionFailure): Result {
            runCatching { gateway.launchFailed(request, reason) }
            return Result.Rejected(reason)
        }
        if (!request.isWellFormed()) return reject(CapturePromotionFailure.ADMISSION_REJECTED)
        if (app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            return reject(CapturePromotionFailure.PERMISSION_MISSING)
        }
        if (!runCatching { gateway.validateLaunch(request) }.getOrDefault(false)) {
            return reject(CapturePromotionFailure.ADMISSION_REJECTED)
        }
        val intent = CaptureServiceIntents.promotion(app, request)
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) app.startForegroundService(intent)
            else app.startService(intent)
            Result.Scheduled
        } catch (_: RuntimeException) {
            // Includes SecurityException and API31+ ForegroundServiceStartNotAllowedException.
            // Both must become explicit rejection; scheduling is never guessed.
            reject(CapturePromotionFailure.BACKGROUND_START_REJECTED)
        }
    }
}

internal object CaptureServiceIntents {
    const val PROMOTE = "com.openless.app.capture.PROMOTE"
    const val STOP = "com.openless.app.capture.STOP"
    const val CANCEL = "com.openless.app.capture.CANCEL"
    private const val ADMISSION = "capture.admission"
    private const val ORIGIN = "capture.origin"
    private const val REQUEST = "capture.request"
    private const val OWNER = "capture.owner"
    private const val TARGET = "capture.target"
    private const val PERMISSION = "capture.permission"
    const val SERVICE_GENERATION = "capture.serviceGeneration"
    const val SESSION = "capture.session"

    fun promotion(context: Context, request: CapturePromotionRequest): Intent =
        putRequest(Intent(context, MicrophoneCaptureService::class.java).setAction(PROMOTE), request)

    fun putRequest(intent: Intent, request: CapturePromotionRequest): Intent = intent.apply {
        putExtra(ADMISSION, request.admissionId)
        putExtra(ORIGIN, request.origin.name)
        putExtra(REQUEST, request.requestId)
        putExtra(OWNER, request.ownerGeneration)
        putExtra(TARGET, request.targetEpoch)
        putExtra(PERMISSION, request.permissionEpoch)
    }

    fun request(intent: Intent): CapturePromotionRequest? = runCatching {
        CapturePromotionRequest(
            intent.getLongExtra(ADMISSION, 0),
            CaptureOrigin.valueOf(intent.getStringExtra(ORIGIN) ?: error("missing capture origin")),
            intent.getLongExtra(REQUEST, 0), intent.getLongExtra(OWNER, 0),
            intent.getLongExtra(TARGET, -1), intent.getLongExtra(PERMISSION, -1),
        ).takeIf { it.isWellFormed() }
    }.getOrNull()
}
