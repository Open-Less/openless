package com.openless.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log

class OpenLessRuntimeService : Service() {
    private var lastStartId: Int? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        runCatching {
            OpenLessNative.nativeRegisterActivityContext(this)
            android.util.Log.i(
                "OpenLessDbg58c22b",
                """{"sessionId":"58c22b","hypothesisId":"A","location":"OpenLessRuntimeService.onCreate","message":"registered runtime service context","data":{"hasCtx":${OpenLessNative.nativeHasRegisteredActivityContext()}},"timestamp":${System.currentTimeMillis()}}""",
            )
        }
            .onFailure { error ->
                Log.w(TAG, "register runtime service context failed", error)
                android.util.Log.w(
                    "OpenLessDbg58c22b",
                    """{"sessionId":"58c22b","hypothesisId":"A","location":"OpenLessRuntimeService.onCreate","message":"register failed","data":{"error":"${error.message}"},"timestamp":${System.currentTimeMillis()}}""",
                )
            }
        runningService = this
    }

    override fun onDestroy() {
        if (runningService === this) runningService = null
        android.util.Log.i(
            "OpenLessDbg58c22b",
            """{"sessionId":"58c22b","hypothesisId":"A","location":"OpenLessRuntimeService.onDestroy","message":"unregistering runtime service context","data":{"hasCtxBefore":${runCatching { OpenLessNative.nativeHasRegisteredActivityContext() }.getOrDefault(false)}},"timestamp":${System.currentTimeMillis()}}""",
        )
        runCatching { OpenLessNative.nativeUnregisterActivityContext(this) }
        runCatching { OpenLessNative.nativeRegisterActivityContext(applicationContext) }
        super.onDestroy()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent == null) {
            OpenLessProcessRestartStats(this, "sticky").recordStart()
        }
        if (intent?.action == ACTION_RUNTIME_ACTIVITY_DESTROYED) {
            val reason = intent.getStringExtra(EXTRA_DESTROY_REASON) ?: "unknown"
            Log.w(TAG, "runtime host activity was destroyed (reason=$reason); re-checking backend")
            OpenLessProcessRestartStats(this, "actkill").recordStart()
            OpenLessProcessRestartStats(this, "actkill_$reason").recordStart()
        }
        if (intent?.action == ACTION_RUNTIME_EXITED) {
            Log.w(TAG, "Tauri RunEvent::Exit fired; recording and re-checking backend")
            OpenLessProcessRestartStats(this, "rtexit").recordStart()
        }
        return synchronized(demandLock) {
            if (runningService !== this) return@synchronized START_NOT_STICKY
            lastStartId = startId
            val requested = runtimeRequestedLocked()
            if (!requested && intent?.action != ACTION_START_FOREGROUND_RUNTIME) {
                stopRuntimeIfLatestStart()
                return@synchronized START_NOT_STICKY
            }
            try {
                val notification = buildNotification()
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    startForeground(
                        NOTIFICATION_ID,
                        notification,
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                            ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
                        } else {
                            0
                        },
                    )
                } else {
                    startForeground(NOTIFICATION_ID, notification)
                }
            } catch (error: Throwable) {
                Log.e(TAG, "failed to promote runtime service", error)
                stopRuntimeIfLatestStart()
                return@synchronized START_NOT_STICKY
            }
            if (!requested) stopRuntimeIfLatestStart()
            if (imeRequested) START_STICKY else START_NOT_STICKY
        }
    }

    private fun stopRuntimeIfLatestStart() {
        val startId = lastStartId ?: return
        if (stopSelfResult(startId)) runningService = null
    }

    private fun buildNotification(): Notification {
        val channelId = "openless_ime_runtime_v2"
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(
                    channelId,
                    "OpenLess 输入法服务",
                    NotificationManager.IMPORTANCE_MIN,
                )
            )
        }
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, channelId)
                .setContentTitle(if (imeRequested) "OpenLess 输入法" else "OpenLess")
                .setContentText(if (imeRequested) "输入法面板已就绪" else "后台运行服务已就绪")
                .setSmallIcon(R.mipmap.ic_launcher)
                .setOngoing(true)
                .build()
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
                .setContentTitle(if (imeRequested) "OpenLess 输入法" else "OpenLess")
                .setContentText(if (imeRequested) "输入法面板已就绪" else "后台运行服务已就绪")
                .setSmallIcon(R.mipmap.ic_launcher)
                .setOngoing(true)
                .build()
        }
    }

    companion object {
        @Volatile var imeRequested = false
            private set
        private val demandLock = Any()
        private var authorizationUsers = 0
        private val mainHandler = android.os.Handler(android.os.Looper.getMainLooper())
        private var runningService: OpenLessRuntimeService? = null

        fun authorizationActive(): Boolean = synchronized(demandLock) { authorizationUsers > 0 }
        private fun runtimeRequestedLocked(): Boolean = imeRequested || authorizationUsers > 0

        private fun startRuntimeLocked(context: android.content.Context) {
            val intent = Intent(context, OpenLessRuntimeService::class.java)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent.setAction(ACTION_START_FOREGROUND_RUNTIME))
            } else {
                context.startService(intent)
            }
        }

        fun setImeRequested(context: android.content.Context, requested: Boolean) {
            synchronized(demandLock) {
                val previous = imeRequested
                imeRequested = requested
                if (requested) {
                    try {
                        startRuntimeLocked(context)
                    } catch (error: Throwable) {
                        imeRequested = previous
                        Log.w(TAG, "failed to start foreground runtime for IME", error)
                    }
                } else {
                    reconcileDemand(context)
                }
            }
        }

        @androidx.annotation.Keep
        @JvmStatic fun acquireAuthorization(context: android.content.Context) {
            synchronized(demandLock) {
                authorizationUsers += 1
                try {
                    startRuntimeLocked(context)
                } catch (error: Throwable) {
                    authorizationUsers -= 1
                    throw error
                }
            }
        }

        @androidx.annotation.Keep
        @JvmStatic fun releaseAuthorization(context: android.content.Context) {
            synchronized(demandLock) {
                authorizationUsers = maxOf(0, authorizationUsers - 1)
            }
            reconcileDemand(context)
        }

        private fun reconcileDemand(context: android.content.Context) {
            val application = context.applicationContext
            mainHandler.post {
                synchronized(demandLock) {
                    if (!runtimeRequestedLocked()) {
                        runningService?.stopRuntimeIfLatestStart()
                    } else if (runningService?.lastStartId != null) {
                        runCatching { application.startService(Intent(application, OpenLessRuntimeService::class.java)) }
                            .onFailure { Log.w(TAG, "failed to reconcile runtime demand", it) }
                    }
                }
            }
        }

        private const val NOTIFICATION_ID = 42002
        private const val TAG = "OpenLessRuntimeService"
        private const val ACTION_START_FOREGROUND_RUNTIME = "com.openless.app.action.START_FOREGROUND_RUNTIME"
        private const val ACTION_RUNTIME_ACTIVITY_DESTROYED = "com.openless.app.action.RUNTIME_ACTIVITY_DESTROYED"
        private const val EXTRA_DESTROY_REASON = "reason"

        private const val ACTION_RUNTIME_EXITED = "com.openless.app.action.RUNTIME_EXITED"

        /** Reports warmup Activity destruction to reconcile demand and record restart stats. */
        fun notifyRuntimeActivityDestroyed(context: android.content.Context, reason: String) {
            runCatching {
                context.startService(
                    Intent(context, OpenLessRuntimeService::class.java)
                        .setAction(ACTION_RUNTIME_ACTIVITY_DESTROYED)
                        .putExtra(EXTRA_DESTROY_REASON, reason),
                )
            }.onFailure { error ->
                Log.w(TAG, "failed to report runtime activity destruction (reason=$reason)", error)
            }
        }
    }
}
