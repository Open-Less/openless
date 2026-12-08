package com.openless.app

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.content.Context
import android.content.Intent

/** Single-task Tauri/Rust host Activity used for launcher open and background warmup. */
class OpenLessBackendWarmupActivity : MainActivity() {
    private val warmupHandler = Handler(Looper.getMainLooper())
    private var webViewReadyWaitElapsedMs = 0L
    private lateinit var sendToBackground: Runnable

    init {
        sendToBackground = Runnable {
            if (settingsRequested || qaRequested || isFinishing || isDestroyed) return@Runnable
            val webView = webViewRef
            val webViewReady = webView != null && webView.progress >= 100
            if (!webViewReady && webViewReadyWaitElapsedMs < WEBVIEW_READY_MAX_WAIT_MS) {
                webViewReadyWaitElapsedMs += WEBVIEW_READY_POLL_INTERVAL_MS
                warmupHandler.postDelayed(sendToBackground, WEBVIEW_READY_POLL_INTERVAL_MS)
                return@Runnable
            }
            android.util.Log.i(
                "OpenLessBackendWarmupActivity",
                "sendToBackground firing waitedMs=$webViewReadyWaitElapsedMs webViewReady=$webViewReady",
            )
            overridePendingTransition(0, 0)
            moveTaskToBack(true)
            if (restoreInputPanelAfterWarmup) {
                restoreInputPanelAfterWarmup = false
                OpenLessImeService.requestInputPanelAfterWarmup(260L)
            }
        }
    }

    private var settingsRequested = false
    private var qaRequested = false
    private var webViewRef: android.webkit.WebView? = null

    private val webViewCreationWatchdog = Runnable {
        if (webViewRef != null || isFinishing || isDestroyed) return@Runnable
        android.util.Log.w(
            "OpenLessBackendWarmupActivity",
            "webView never created within ${WEBVIEW_CREATION_WATCHDOG_MS}ms; restarting stuck instance " +
                "activityHash=${System.identityHashCode(this)}",
        )
        if (!restartProcessAsLastResort(applicationContext)) {
            finishAndRemoveTask()
        }
    }

    private var settingsOpenRequestId = 0L
    private var pendingSettingsReattach = false
    private var reattachedForRequestId = -1L
    private var activityResumed = false

    override fun onWebViewCreate(webView: android.webkit.WebView) {
        super.onWebViewCreate(webView)
        webViewRef = webView
        warmupHandler.removeCallbacks(webViewCreationWatchdog)
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "onWebViewCreate webView=${System.identityHashCode(webView)} activityHash=${System.identityHashCode(this)} " +
                "isAttachedToWindow=${webView.isAttachedToWindow}",
        )
        webView.addOnAttachStateChangeListener(object : android.view.View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: android.view.View) {
                android.util.Log.i(
                    "OpenLessBackendWarmupActivity",
                    "webView attached requestId=$settingsOpenRequestId webView=${System.identityHashCode(v)} " +
                        "windowVisibility=${v.windowVisibility} hasWindowFocus=${hasWindowFocus()} " +
                        "parent=${System.identityHashCode(v.parent)}",
                )
                maybePerformPendingSettingsReattach("onViewAttachedToWindow")
            }

            override fun onViewDetachedFromWindow(v: android.view.View) {
                android.util.Log.i(
                    "OpenLessBackendWarmupActivity",
                    "webView detached requestId=$settingsOpenRequestId webView=${System.identityHashCode(v)}",
                )
            }
        })
    }

    /** Detaches and re-adds the alive WebView onto its parent on the next frame. */
    private fun performWebViewReattach(webView: android.webkit.WebView, requestId: Long) {
        val parent = webView.parent as? android.view.ViewGroup
        if (parent == null) {
            android.util.Log.w(
                "OpenLessBackendWarmupActivity",
                "reattach skipped requestId=$requestId: webView has no ViewGroup parent",
            )
            return
        }
        val index = parent.indexOfChild(webView)
        if (index < 0) {
            android.util.Log.w(
                "OpenLessBackendWarmupActivity",
                "reattach skipped requestId=$requestId: webView not found among its own parent's children",
            )
            return
        }
        val layoutParams = webView.layoutParams
        val hadFocus = webView.hasFocus()
        val scrollX = webView.scrollX
        val scrollY = webView.scrollY
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "reattach removeView requestId=$requestId webView=${System.identityHashCode(webView)} " +
                "parent=${System.identityHashCode(parent)} index=$index hadFocus=$hadFocus",
        )
        parent.removeView(webView)
        parent.postOnAnimation {
            if (isFinishing || isDestroyed) {
                android.util.Log.w(
                    "OpenLessBackendWarmupActivity",
                    "reattach addView skipped requestId=$requestId: activity finishing/destroyed",
                )
                return@postOnAnimation
            }
            parent.addView(webView, index, layoutParams)
            webView.scrollTo(scrollX, scrollY)
            if (hadFocus) webView.requestFocus()
            webView.onResume()
            webView.requestLayout()
            webView.invalidate()
            parent.requestLayout()
            parent.invalidate()
            android.util.Log.i(
                "OpenLessBackendWarmupActivity",
                "reattach addView complete requestId=$requestId webView=${System.identityHashCode(webView)}",
            )
        }
    }

    private fun requestSettingsReattach() {
        settingsOpenRequestId += 1
        pendingSettingsReattach = true
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "requestSettingsReattach requestId=$settingsOpenRequestId",
        )
        maybePerformPendingSettingsReattach("requestSettingsReattach")
    }

    /** Executes pending WebView reattach once resumed, focused, attached, and visible. */
    private fun maybePerformPendingSettingsReattach(trigger: String) {
        if (!pendingSettingsReattach) return
        val requestId = settingsOpenRequestId
        val webView = webViewRef
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "maybePerformPendingSettingsReattach trigger=$trigger requestId=$requestId " +
                "reattachedForRequestId=$reattachedForRequestId isFinishing=$isFinishing isDestroyed=$isDestroyed " +
                "activityResumed=$activityResumed hasWindowFocus=${hasWindowFocus()} " +
                "webView=${webView?.let { System.identityHashCode(it) }} " +
                "webViewAttached=${webView?.isAttachedToWindow} webViewWindowVisibility=${webView?.windowVisibility}",
        )
        if (reattachedForRequestId == requestId) return
        if (isFinishing || isDestroyed) return
        if (!activityResumed || !hasWindowFocus()) return
        if (webView == null) return
        if (!webView.isAttachedToWindow || webView.windowVisibility != android.view.View.VISIBLE) return
        reattachedForRequestId = requestId
        pendingSettingsReattach = false
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "reattach conditions met trigger=$trigger requestId=$requestId webView=${System.identityHashCode(webView)}",
        )
        performWebViewReattach(webView, requestId)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        runCatching { OpenLessNative.nativeEnsureMainWebviewWindow() }
            .onSuccess { ok -> android.util.Log.i("OpenLessBackendWarmupActivity", "ensureMainWebviewWindow ok=$ok") }
            .onFailure { error -> android.util.Log.w("OpenLessBackendWarmupActivity", "ensure main webview window failed", error) }
        activeInstance = java.lang.ref.WeakReference(this)
        val launchedFromLauncher = intent.action == Intent.ACTION_MAIN &&
            intent.hasCategory(Intent.CATEGORY_LAUNCHER)
        settingsRequested = launchedFromLauncher || intent.getBooleanExtra(EXTRA_SHOW_SETTINGS, false) || settingsOpenPending
        qaRequested = intent.getBooleanExtra(EXTRA_SHOW_QA, false) || qaOpenPending
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "onCreate settingsRequested=$settingsRequested qaRequested=$qaRequested launchedFromLauncher=$launchedFromLauncher " +
                "hasExtra=${intent.getBooleanExtra(EXTRA_SHOW_SETTINGS, false)} settingsOpenPending=$settingsOpenPending " +
                "qaOpenPending=$qaOpenPending activityHash=${System.identityHashCode(this)}",
        )
        settingsOpenPending = false
        qaOpenPending = false
        if (settingsRequested || qaRequested) {
            if (settingsRequested) {
                requestNotificationPermissionIfNeeded()
            }
            settingsOpenRequestId += 1
            android.util.Log.i(
                "OpenLessBackendWarmupActivity",
                "foreground open via cold onCreate settings=$settingsRequested qa=$qaRequested " +
                    "requestId=$settingsOpenRequestId — no reattach needed",
            )
            warmupHandler.postDelayed(webViewCreationWatchdog, WEBVIEW_CREATION_WATCHDOG_MS)
        }

        overridePendingTransition(0, 0)
        warmupHandler.postDelayed(sendToBackground, 180L)
    }

    @Suppress("DEPRECATION", "MissingSuperCall")
    override fun onBackPressed() {
        overridePendingTransition(0, 0)
        if (settingsRequested) {
            finishAndRemoveTask()
            return
        }
        if (qaRequested) {
            qaRequested = false
        }
        moveTaskToBack(true)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        val launchedFromLauncher = intent.action == Intent.ACTION_MAIN &&
            intent.hasCategory(Intent.CATEGORY_LAUNCHER)
        val showSettings = launchedFromLauncher || intent.getBooleanExtra(EXTRA_SHOW_SETTINGS, false) || settingsOpenPending
        val showQa = intent.getBooleanExtra(EXTRA_SHOW_QA, false) || qaOpenPending
        if (showSettings || showQa) {
            if (showSettings) {
                settingsRequested = true
                settingsOpenPending = false
            }
            if (showQa) {
                qaRequested = true
                qaOpenPending = false
            }
            android.util.Log.i(
                "OpenLessBackendWarmupActivity",
                "onNewIntent settingsRequested=$settingsRequested qaRequested=$qaRequested " +
                    "launchedFromLauncher=$launchedFromLauncher " +
                    "hasSettingsExtra=${intent.getBooleanExtra(EXTRA_SHOW_SETTINGS, false)} " +
                    "hasQaExtra=${intent.getBooleanExtra(EXTRA_SHOW_QA, false)}",
            )
            warmupHandler.removeCallbacks(sendToBackground)
            if (showSettings) {
                requestNotificationPermissionIfNeeded()
            }
            requestSettingsReattach()
        }
    }

    private fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQUEST_POST_NOTIFICATIONS)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_POST_NOTIFICATIONS) return
        val granted = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
        android.util.Log.i("OpenLessBackendWarmupActivity", "POST_NOTIFICATIONS result granted=$granted")
    }

    override fun onResume() {
        super.onResume()
        activityResumed = true
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "onResume requestId=$settingsOpenRequestId settingsRequested=$settingsRequested " +
                "webView=${webViewRef?.let { System.identityHashCode(it) }}",
        )
        maybePerformPendingSettingsReattach("onResume")
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "onWindowFocusChanged hasFocus=$hasFocus requestId=$settingsOpenRequestId",
        )
        if (hasFocus) maybePerformPendingSettingsReattach("onWindowFocusChanged")
    }

    override fun onPause() {
        super.onPause()
        activityResumed = false
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "onPause settingsRequested=$settingsRequested isChangingConfigurations=$isChangingConfigurations",
        )
    }

    override fun onStop() {
        super.onStop()
        android.util.Log.i(
            "OpenLessBackendWarmupActivity",
            "onStop settingsRequested=$settingsRequested isChangingConfigurations=$isChangingConfigurations isFinishing=$isFinishing",
        )
    }

    override fun onDestroy() {
        warmupHandler.removeCallbacks(sendToBackground)
        warmupHandler.removeCallbacks(webViewCreationWatchdog)
        if (activeInstance?.get() === this) {
            activeInstance = null
        }
        val reason = when {
            isChangingConfigurations -> "config"
            isFinishing -> "finishing"
            else -> "os"
        }
        android.util.Log.w(
            "OpenLessBackendWarmupActivity",
            "onDestroy reason=$reason settingsRequested=$settingsRequested",
        )
        OpenLessRuntimeService.notifyRuntimeActivityDestroyed(applicationContext, reason)
        super.onDestroy()
    }

    companion object {
        @Volatile
        private var activeInstance: java.lang.ref.WeakReference<OpenLessBackendWarmupActivity>? = null

        private const val EXTRA_SHOW_SETTINGS = "com.openless.app.extra.SHOW_SETTINGS"
        private const val EXTRA_SHOW_QA = "com.openless.app.extra.SHOW_QA"
        private const val WRY_ACTIVITY_ID_KEY = "__wryActivityId"
        private const val REQUEST_POST_NOTIFICATIONS = 9102
        private const val WEBVIEW_READY_POLL_INTERVAL_MS = 60L
        private const val WEBVIEW_READY_MAX_WAIT_MS = 4000L
        private const val WEBVIEW_CREATION_WATCHDOG_MS = 4000L

        private const val LAST_PROCESS_RESTART_KEY = "last_stuck_process_restart_wall_time"
        private const val PROCESS_RESTART_COOLDOWN_MS = 60_000L

        @Volatile
        private var settingsOpenPending = false
        @Volatile
        private var qaOpenPending = false

        fun isRunning(): Boolean {
            val activity = activeInstance?.get() ?: return false
            return !activity.isFinishing && !activity.isDestroyed && activity.webViewRef != null
        }

        @androidx.annotation.Keep
        @JvmStatic
        fun backgroundForVoiceEdit(context: Context): Boolean {
            val activity = activeInstance?.get() ?: return false
            if (activity.isFinishing || activity.isDestroyed) return false
            activity.runOnUiThread {
                activity.settingsRequested = false
                activity.qaRequested = false
                settingsOpenPending = false
                qaOpenPending = false
                activity.warmupHandler.removeCallbacks(activity.sendToBackground)
                activity.overridePendingTransition(0, 0)
                activity.moveTaskToBack(true)
            }
            return true
        }

        fun openSettingsIfRunning(context: Context): Boolean {
            val activity = activeInstance?.get() ?: return false
            if (activity.isFinishing || activity.isDestroyed || activity.webViewRef == null) return false
            android.util.Log.i("OpenLessBackendWarmupActivity", "openSettingsIfRunning: reusing live instance")
            settingsOpenPending = true
            activity.settingsRequested = true
            activity.warmupHandler.removeCallbacks(activity.sendToBackground)
            context.startActivity(Intent(context, OpenLessBackendWarmupActivity::class.java).apply {
                putExtra(EXTRA_SHOW_SETTINGS, true)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION)
            })
            return true
        }

        /** Opens settings on the single tracked Tauri host, starting one if needed. */
        fun openSettings(context: Context) {
            settingsOpenPending = true
            if (openSettingsIfRunning(context)) return
            android.util.Log.i("OpenLessBackendWarmupActivity", "openSettings: no live instance, starting fresh")
            context.startActivity(Intent(context, OpenLessBackendWarmupActivity::class.java).apply {
                putExtra(EXTRA_SHOW_SETTINGS, true)
                putExtra(WRY_ACTIVITY_ID_KEY, kotlin.random.Random.nextInt())
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION)
            })
        }

        fun openForQaIfRunning(context: Context): Boolean {
            val activity = activeInstance?.get() ?: return false
            if (activity.isFinishing || activity.isDestroyed || activity.webViewRef == null) return false
            android.util.Log.i("OpenLessBackendWarmupActivity", "openForQaIfRunning: reusing live instance")
            qaOpenPending = true
            activity.qaRequested = true
            activity.warmupHandler.removeCallbacks(activity.sendToBackground)
            context.startActivity(Intent(context, OpenLessBackendWarmupActivity::class.java).apply {
                putExtra(EXTRA_SHOW_QA, true)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT)
                addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION)
            })
            return true
        }

        /** Opens the embedded QA UI on the single tracked Tauri host. */
        @JvmStatic
        fun openForQa(context: Context) {
            qaOpenPending = true
            if (openForQaIfRunning(context)) return
            android.util.Log.i("OpenLessBackendWarmupActivity", "openForQa: no live instance, starting fresh")
            context.startActivity(Intent(context, OpenLessBackendWarmupActivity::class.java).apply {
                putExtra(EXTRA_SHOW_QA, true)
                putExtra(WRY_ACTIVITY_ID_KEY, kotlin.random.Random.nextInt())
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION)
            })
        }

        fun debugSnapshot(): String {
            val activity = activeInstance?.get()
                ?: return "host=none activityContext=${nativeActivityContextState()}"
            val webView = activity.webViewRef
            return "host=present resumed=${activity.activityResumed} focus=${activity.hasWindowFocus()} " +
                "finishing=${activity.isFinishing} destroyed=${activity.isDestroyed} " +
                "webview=${webView != null} attached=${webView?.isAttachedToWindow ?: false} " +
                "visible=${webView?.windowVisibility == android.view.View.VISIBLE} " +
                "progress=${webView?.progress ?: -1} activityContext=${nativeActivityContextState()}"
        }

        private fun nativeActivityContextState(): String =
            runCatching { OpenLessNative.nativeHasRegisteredActivityContext().toString() }
                .getOrElse { "error" }

        private const val BACKEND_WARMUP_ATTEMPT_KEY = "backend_warmup_attempt_wall_time"
        private const val BACKEND_WARMUP_RETRY_DELAY_MS = 30_000L
        @Volatile
        private var lastWarmupAttemptElapsed = 0L

        @Volatile
        private var restoreInputPanelAfterWarmup = false

        /** Warms the Tauri/Rust backend off-cooldown if not yet ready. */
        fun ensureBackendReady(context: Context) {
            val now = android.os.SystemClock.elapsedRealtime()
            if (now - lastWarmupAttemptElapsed < 5_000L) return
            if (isRunning()) return
            val backendError = try {
                OpenLessNative.requireBackendContract()
                null
            } catch (error: Throwable) {
                error
            }
            if (backendError != null) {
                launchWarmup(context, now, backendError)
                return
            }
            if (!OpenLessNative.nativeHasRegisteredActivityContext()) {
                android.util.Log.i(
                    "OpenLessBackendWarmupActivity",
                    "backend healthy but no Activity context; leaving UI closed",
                )
            }
        }

        private fun launchWarmup(context: Context, nowElapsed: Long, cause: Throwable) {
            val runtimePrefs = context.getSharedPreferences("openless_runtime", Context.MODE_PRIVATE)
            val wallNow = System.currentTimeMillis()
            val lastAttempt = runtimePrefs.getLong(BACKEND_WARMUP_ATTEMPT_KEY, 0L)
            if (wallNow >= lastAttempt && wallNow - lastAttempt < BACKEND_WARMUP_RETRY_DELAY_MS) return
            lastWarmupAttemptElapsed = nowElapsed
            runtimePrefs.edit().putLong(BACKEND_WARMUP_ATTEMPT_KEY, wallNow).apply()
            android.util.Log.i("OpenLessBackendWarmupActivity", "backend is not ready; launching warmup", cause)
            OpenLessProcessRestartStats(context, "warmup").recordStart()
            Handler(Looper.getMainLooper()).postDelayed({
                if (isRunning()) return@postDelayed
                restoreInputPanelAfterWarmup = OpenLessImeService.isInputPanelCurrentlyShown()
                runCatching {
                    context.startActivity(Intent(context, OpenLessBackendWarmupActivity::class.java).apply {
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        addFlags(Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS)
                        addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION)
                    })
                }.onFailure { launchError ->
                    restoreInputPanelAfterWarmup = false
                    android.util.Log.w("OpenLessBackendWarmupActivity", "failed to launch warmup", launchError)
                }
            }, 120L)
        }

        /** Schedules an alarm relaunch and kills the process to recover a stuck main window. */
        private fun restartProcessAsLastResort(context: Context): Boolean {
            val runtimePrefs = context.getSharedPreferences("openless_runtime", Context.MODE_PRIVATE)
            val wallNow = System.currentTimeMillis()
            val lastRestart = runtimePrefs.getLong(LAST_PROCESS_RESTART_KEY, 0L)
            if (wallNow >= lastRestart && wallNow - lastRestart < PROCESS_RESTART_COOLDOWN_MS) {
                android.util.Log.w(
                    "OpenLessBackendWarmupActivity",
                    "stuck main window label but process restart is on cooldown; finishing instance only",
                )
                return false
            }
            runtimePrefs.edit().putLong(LAST_PROCESS_RESTART_KEY, wallNow).apply()
            android.util.Log.e(
                "OpenLessBackendWarmupActivity",
                "main window label permanently stuck; restarting process",
            )
            OpenLessProcessRestartStats(context, "stuckwindow").recordStart()
            val launchIntent = context.packageManager.getLaunchIntentForPackage(context.packageName)
                ?.apply { addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP) }
            if (launchIntent != null) {
                val pendingIntent = android.app.PendingIntent.getActivity(
                    context,
                    0,
                    launchIntent,
                    android.app.PendingIntent.FLAG_IMMUTABLE or android.app.PendingIntent.FLAG_CANCEL_CURRENT,
                )
                val alarmManager = context.getSystemService(Context.ALARM_SERVICE) as android.app.AlarmManager
                alarmManager.set(
                    android.app.AlarmManager.ELAPSED_REALTIME,
                    android.os.SystemClock.elapsedRealtime() + 500L,
                    pendingIntent,
                )
            } else {
                android.util.Log.e("OpenLessBackendWarmupActivity", "no launch intent found; process will not auto-relaunch")
            }
            android.os.Process.killProcess(android.os.Process.myPid())
            return true
        }
    }
}
