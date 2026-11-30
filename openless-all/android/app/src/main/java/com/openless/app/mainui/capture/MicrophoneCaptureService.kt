package com.openless.app.mainui.capture

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import java.util.concurrent.atomic.AtomicLong

/** Platform microphone-FGS admission only: never starts a recorder or Core.
 * Manifest owner must declare exported=false, microphone type, and FGS permissions.
 * https://developer.android.com/develop/background-work/services/fgs/service-types#microphone
 * https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start
 */
class MicrophoneCaptureService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private val serviceGeneration = nextGeneration()
    private var gateway: CaptureGateway? = null
    private var state: CaptureServiceState? = null
    private var subscription: AutoCloseable? = null
    private var platformPromoted = false
    private var alive = false
    private val notificationActions = mutableSetOf<PendingIntent>()

    override fun onCreate() {
        super.onCreate()
        alive = true
        gateway = (application as? CaptureGatewayOwner)?.captureGateway
    }
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            CaptureServiceIntents.PROMOTE -> promote(intent, startId)
            CaptureServiceIntents.STOP, CaptureServiceIntents.CANCEL -> endRequest(intent, startId)
            else -> stopIfIdle(startId) // null/sticky/SHOW can never authorize capture.
        }
        return START_NOT_STICKY
    }

    private fun promote(intent: Intent, startId: Int) {
        val request = CaptureServiceIntents.request(intent) ?: run { stopIfIdle(startId); return }
        val bridge = gateway ?: run { stopIfIdle(startId); return }
        val current = state
        if (current != null) {
            if (current.lease.request != request) {
                runCatching { bridge.promotionFailed(CaptureServiceLease(request, serviceGeneration), CapturePromotionFailure.SERVICE_BUSY) }
            }
            return // Duplicate start must not re-promote or re-admit.
        }
        val lease = CaptureServiceLease(request, serviceGeneration)
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            runCatching { bridge.promotionFailed(lease, CapturePromotionFailure.PERMISSION_MISSING) }
            stopIfIdle(startId)
            return
        }
        if (!runCatching { bridge.claimService(lease) }.getOrDefault(false)) {
            runCatching { bridge.promotionFailed(lease, CapturePromotionFailure.ADMISSION_REJECTED) }
            stopIfIdle(startId)
            return
        }
        val accepted = CaptureServiceState(lease)
        state = accepted
        try {
            val notification = notification(accepted)
            // Three-argument startForeground exists at API29, but microphone
            // type itself is API30+. Android10 must use the supported 2-arg API.
            // https://developer.android.com/reference/android/content/pm/ServiceInfo#FOREGROUND_SERVICE_TYPE_MICROPHONE
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
            platformPromoted = true
        } catch (_: RuntimeException) {
            // No promotion acknowledgement, thus no Core/audio start was admitted.
            failBeforeAdmission(lease, CapturePromotionFailure.PLATFORM_PROMOTION_REJECTED, startId)
            return
        }
        try {
            subscription = bridge.observe(lease) { event ->
                main.post {
                    val live = state
                    if (!alive || live !== accepted || live.lease != event.lease) return@post
                    when (live.apply(event)) {
                        CaptureServiceState.Effect.IGNORED -> Unit
                        CaptureServiceState.Effect.UPDATE -> updateNotification(live)
                        CaptureServiceState.Effect.RELEASE -> retireReleased(live)
                    }
                }
            }
        } catch (_: RuntimeException) {
            // promoted() has not been called; callback contract cannot yet admit audio.
            failBeforeAdmission(lease, CapturePromotionFailure.OBSERVER_UNAVAILABLE, startId)
            return
        }
        try {
            if (!bridge.promoted(lease)) {
                failBeforeAdmission(lease, CapturePromotionFailure.ADMISSION_REJECTED, startId)
                return
            }
            accepted.admitPromotion()
            updateNotification(accepted)
        } catch (_: RuntimeException) {
            // The gateway might have accepted the platform receipt before throwing.
            // Never equate that error/timeout with recorder release.
            accepted.quarantineUncertainPromotion()
            updateNotification(accepted)
        }
    }

    private fun failBeforeAdmission(lease: CaptureServiceLease, failure: CapturePromotionFailure, startId: Int) {
        runCatching { gateway?.promotionFailed(lease, failure) }
        runCatching { gateway?.revokeService(lease) }
        runCatching { subscription?.close() }
        subscription = null
        state = null
        // Safe because no successful gateway admission was acknowledged.
        if (platformPromoted) stopForeground(STOP_FOREGROUND_REMOVE)
        platformPromoted = false
        notificationActions.forEach { it.cancel() }
        notificationActions.clear()
        stopSelfResult(startId)
    }

    private fun endRequest(intent: Intent, startId: Int) {
        val current = state ?: run { stopIfIdle(startId); return }
        val request = CaptureServiceIntents.request(intent) ?: return
        val generation = intent.getLongExtra(CaptureServiceIntents.SERVICE_GENERATION, 0)
        val session = intent.getStringExtra(CaptureServiceIntents.SESSION) ?: return
        if (!current.acceptsAction(CaptureServiceLease(request, generation), session)) return
        current.markEndRequested()
        val action = if (intent.action == CaptureServiceIntents.STOP) CaptureEndAction.STOP else CaptureEndAction.CANCEL
        // Returning true only means the identity-bound stop/cancel was enqueued.
        // Notification and microphone lease remain until typed release confirmation.
        val enqueued = runCatching { gateway?.requestEnd(current.lease, session, action) == true }.getOrDefault(false)
        if (!enqueued) current.quarantineUncertainPromotion()
        updateNotification(current)
    }

    private fun retireReleased(current: CaptureServiceState) {
        if (state !== current || !current.released) return
        runCatching { subscription?.close() }
        subscription = null
        runCatching { gateway?.revokeService(current.lease) }
        state = null
        notificationActions.forEach { it.cancel() }
        notificationActions.clear()
        if (platformPromoted) stopForeground(STOP_FOREGROUND_REMOVE)
        platformPromoted = false
        stopSelf()
    }

    private fun stopIfIdle(startId: Int) { if (state == null && !platformPromoted) stopSelfResult(startId) }

    private fun notification(current: CaptureServiceState): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(NotificationChannel(CHANNEL, "OpenLess microphone", NotificationManager.IMPORTANCE_LOW))
        }
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) Notification.Builder(this, CHANNEL) else Notification.Builder(this)
        builder.setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setContentTitle("OpenLess")
            .setContentText(when {
                current.quarantined || current.endRequested -> "Waiting for microphone release confirmation"
                current.sessionId == null -> "Preparing voice input"
                else -> "Microphone session active"
            })
            .setOngoing(true).setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_SERVICE)
        val session = current.sessionId
        if (session != null && !current.quarantined && !current.released && !current.endRequested) {
            builder.addAction(Notification.Action.Builder(null, "Stop", actionIntent(current.lease, session, CaptureEndAction.STOP)).build())
            builder.addAction(Notification.Action.Builder(null, "Cancel", actionIntent(current.lease, session, CaptureEndAction.CANCEL)).build())
        }
        return builder.build()
    }

    private fun actionIntent(lease: CaptureServiceLease, session: String, action: CaptureEndAction): PendingIntent {
        val request = lease.request
        val intent = CaptureServiceIntents.putRequest(Intent(this, MicrophoneCaptureService::class.java), request)
            .setAction(if (action == CaptureEndAction.STOP) CaptureServiceIntents.STOP else CaptureServiceIntents.CANCEL)
            .putExtra(CaptureServiceIntents.SERVICE_GENERATION, lease.serviceGeneration)
            .putExtra(CaptureServiceIntents.SESSION, session)
            .setData(Uri.Builder().scheme("openless-capture").authority("end")
                .appendPath(request.admissionId.toString()).appendPath(request.origin.name)
                .appendPath(request.requestId.toString()).appendPath(request.ownerGeneration.toString())
                .appendPath(request.targetEpoch.toString()).appendPath(request.permissionEpoch.toString())
                .appendPath(lease.serviceGeneration.toString()).appendPath(session).appendPath(action.name).build())
        return PendingIntent.getService(this, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
            .also { notificationActions.add(it) }
    }

    private fun updateNotification(current: CaptureServiceState) {
        if (alive && state === current && platformPromoted) {
            runCatching { getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(current)) }
        }
    }

    override fun onDestroy() {
        alive = false
        val current = state
        state = null
        runCatching { subscription?.close() }
        subscription = null
        if (current != null) runCatching { gateway?.revokeService(current.lease) }
        notificationActions.forEach { it.cancel() }
        notificationActions.clear()
        // Forced system destruction is NOT a release permit. Gateway revocation
        // must arrange same-session native teardown/quarantine; never assume release.
        main.removeCallbacksAndMessages(null)
        super.onDestroy()
    }

    companion object {
        private const val CHANNEL = "openless_capture_v1"
        private const val NOTIFICATION_ID = 7311
        private val generations = AtomicLong(0)
        private fun nextGeneration(): Long {
            while (true) {
                val previous = generations.get()
                check(previous < Long.MAX_VALUE) { "Capture service generation exhausted" }
                if (generations.compareAndSet(previous, previous + 1)) return previous + 1
            }
        }
    }
}
