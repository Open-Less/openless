package com.openless.app

import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.util.Log
import com.openless.app.mainui.core.NativeCoreEvents
import com.openless.app.mainui.core.NativeRuntime
import com.openless.app.mainui.core.NativeOverlayPolicy
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.core.NativeUiGatewayOwner
import com.openless.app.mainui.core.NativeRuntimeGateway
import com.openless.app.mainui.navigation.NativeEntryPoints

/** Native process owner. IME/overlay keep Core alive independently of screens.
 * No UI is created to warm the backend and no permission is silently granted.
 * https://developer.android.com/guide/components/activities/activity-lifecycle
 */
class OpenLessApplication : Application(), Application.ActivityLifecycleCallbacks, NativeCoreEvents.Listener, NativeUiGatewayOwner, com.openless.app.mainui.capture.CaptureGatewayOwner, com.openless.app.mainui.capture.MainRecordingOwner, OpenLessProducerCaptureOwner, OpenLessOverlayAuthority,
    ShizukuPermissionDialogOwner by NativePermissionDialogs {
    override fun allowsNativeOverlay(): Boolean = NativeRuntime.canRunOverlay()
    override fun nativeOverlayStateChanged() {
        NativeCoreEvents.onCoreEvent("android:overlay-state", "{}")
    }
    override val nativeUiGateway: NativeUiGateway get() = NativeRuntimeGateway
    override val captureGateway: com.openless.app.mainui.capture.CaptureGateway by lazy(LazyThreadSafetyMode.NONE) {
        com.openless.app.mainui.capture.NativeCaptureGateway.create()
    }
    override val mainRecording: com.openless.app.mainui.capture.MainRecordingPort by lazy(LazyThreadSafetyMode.NONE) {
        com.openless.app.mainui.capture.NativeMainRecording(this,nativeUiGateway,
            captureGateway as com.openless.app.mainui.capture.NativeCaptureGateway)
    }
    override val producerCaptureBridge: OpenLessProducerCaptureBridge by lazy(LazyThreadSafetyMode.NONE) {
        val capture=captureGateway as com.openless.app.mainui.capture.NativeCaptureGateway
        com.openless.app.mainui.capture.NativeProducerCaptureRouter(
            com.openless.app.mainui.capture.NativeImeProducerBridge(this,nativeUiGateway,capture),
            com.openless.app.mainui.capture.NativeImeProducerBridge(this,nativeUiGateway,capture,source=CaptureProducerSource.OVERLAY))
    }
    private var mainVisible = 0
    private var configurationHandoff = false
    private var migrationVisible = false
    private var events: NativeCoreEvents.Subscription? = null

    override fun onCreate() {
        super.onCreate()
        OpenLessAppContext.initialize(this)
        OpenLessMigrationState.attach(this)
        recordProcessRestart()
        registerActivityLifecycleCallbacks(this)
        if (currentProcessName() == packageName) {
            OpenLessShizukuBridge.initialize()
            events = NativeCoreEvents.observe(this)
            NativeRuntime.ensureStarted(this)
        }
    }

    override fun onActivityCreated(activity: Activity, state: Bundle?) {
        if (activity is MainActivity) NativeEntryPoints.attach(activity)
    }
    override fun onActivityStarted(activity: Activity) {
        when (activity) {
            is MainActivity -> { mainVisible++; configurationHandoff = false; reconcileOverlay() }
            is OpenLessLocalMigrationActivity -> { migrationVisible = true; reconcileOverlay() }
        }
    }
    override fun onActivityStopped(activity: Activity) {
        when (activity) {
            is MainActivity -> {
                mainVisible = (mainVisible - 1).coerceAtLeast(0)
                if (activity.isChangingConfigurations) configurationHandoff = true
                else { configurationHandoff = false; reconcileOverlay() }
            }
            is OpenLessLocalMigrationActivity -> { migrationVisible = false }
        }
    }
    override fun onActivityDestroyed(activity: Activity) {
        if (activity is MainActivity) NativeEntryPoints.detach(activity)
    }
    override fun onActivityResumed(activity: Activity) = Unit
    override fun onActivityPaused(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit

    override fun onCoreEvent(kind: String, payloadJson: String) {
        if (kind == "backend:bootstrap" || kind == "android:overlay-preference" || kind == "android:restore-target") reconcileOverlay()
        if (kind == "backend:event") {
            com.openless.app.mainui.core.NativeCapsuleFrames.decode(payloadJson)?.let { frame ->
                OpenLessOverlayBridge.onCapsuleStateChangedWithSession(frame.state,frame.message,frame.level,frame.sessionId)
            }
        }
    }

    internal fun reconcileOverlay() {
        val mode = OpenLessAndroidPreferences.overlayTriggerMode(this)
        when (NativeOverlayPolicy.action(
            hostAllowsOverlay = NativeRuntime.canRunOverlay(),
            triggerMode = mode,
            mainVisible = mainVisible > 0,
            configurationHandoff = configurationHandoff,
            migrationVisible = migrationVisible,
            permissionGranted = OpenLessPermissionBridge.canDrawOverlaysSafely(this),
            servicePresent = OpenLessOverlayService.instance != null,
        )) {
            NativeOverlayPolicy.Action.SHOW -> sendOverlayAction(OpenLessOverlayService.ACTION_SHOW)
            NativeOverlayPolicy.Action.HIDE -> sendOverlayAction(OpenLessOverlayService.ACTION_HIDE)
            NativeOverlayPolicy.Action.NONE -> Unit
        }
    }

    private fun sendOverlayAction(action: String) {
        runCatching {
            startService(Intent(this, OpenLessOverlayService::class.java).setAction(action))
        }.onFailure { Log.w("OpenLessNativeApp", "Overlay lifecycle action was rejected") }
    }

    private fun recordProcessRestart() {
        val process = when (currentProcessName()) {
            packageName -> OpenLessProcessRestartStats.MAIN
            "$packageName:accessibility" -> OpenLessProcessRestartStats.ACCESSIBILITY
            else -> return
        }
        if (process == OpenLessProcessRestartStats.MAIN) {
            val prefs = getSharedPreferences("openless_runtime", MODE_PRIVATE)
            if (prefs.getString("last_seen_build_version", null) != OpenLessBuildInfo.VERSION) {
                for (category in RESTART_CATEGORIES) OpenLessProcessRestartStats(this, category).resetToday()
                prefs.edit().putString("last_seen_build_version", OpenLessBuildInfo.VERSION)
                    .putLong("build_first_seen_wall_time", System.currentTimeMillis()).apply()
            }
            OpenLessProcessRestartStats(this, process).recordStart()
            if (prefs.getBoolean("session_alive", false)) OpenLessProcessRestartStats(this, "unclean").recordStart()
            prefs.edit().putBoolean("session_alive", true).apply()
        } else OpenLessProcessRestartStats(this, process).recordStart()
    }

    private fun currentProcessName(): String? {
        if (Build.VERSION.SDK_INT >= 28) return Application.getProcessName()
        val manager = getSystemService(ACTIVITY_SERVICE) as? ActivityManager ?: return null
        return manager.runningAppProcesses?.firstOrNull { it.pid == android.os.Process.myPid() }?.processName
    }

    companion object {
        private val RESTART_CATEGORIES = listOf(
            OpenLessProcessRestartStats.MAIN, OpenLessProcessRestartStats.ACCESSIBILITY,
            "sticky", "warmup", "mictap", "actkill", "actkill_config", "actkill_finishing",
            "actkill_os", "rtexit", "unclean", "heartbeat", "stuckwindow",
        )
    }
}
