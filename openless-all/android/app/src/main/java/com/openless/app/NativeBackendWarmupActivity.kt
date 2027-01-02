package com.openless.app

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.annotation.Keep
import com.openless.app.mainui.core.NativeRuntime
import com.openless.app.mainui.navigation.NativeEntryPoints

/** Keeps legacy component/API identities while replacing activity-based cold
 * boot with process-owned background Core initialization. This compatibility
 * Activity is never needed by ensureBackendReady and never hosts embedded content. */
class OpenLessBackendWarmupActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        routeCompatibilityIntent(intent)
        finish()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        routeCompatibilityIntent(intent)
        finish()
    }

    private fun routeCompatibilityIntent(request: Intent?) {
        NativeRuntime.ensureStarted(applicationContext)
        when {
            request?.getBooleanExtra(EXTRA_SHOW_SETTINGS, false) == true -> openSettings(this)
            request?.getBooleanExtra(EXTRA_SHOW_QA, false) == true -> openForQa(this)
            request?.hasCategory(Intent.CATEGORY_LAUNCHER) == true -> NativeEntryPoints.open(this)
        }
    }

    companion object {
        private const val EXTRA_SHOW_SETTINGS = "com.openless.app.extra.SHOW_SETTINGS"
        private const val EXTRA_SHOW_QA = "com.openless.app.extra.SHOW_QA"

        fun ensureBackendReady(context: Context) { NativeRuntime.ensureStarted(context) }
        fun isRunning(): Boolean = NativeEntryPoints.isPresent()
        fun openSettings(context: Context) { NativeEntryPoints.open(context, "settings") }
        fun openSettingsIfRunning(context: Context): Boolean =
            isRunning() && NativeEntryPoints.open(context, "settings")
        @JvmStatic fun openForQa(context: Context) { NativeEntryPoints.open(context, panel = "voice-edit") }
        fun openForQaIfRunning(context: Context): Boolean =
            isRunning() && NativeEntryPoints.open(context, panel = "voice-edit")

        @Keep @JvmStatic
        fun backgroundForVoiceEdit(@Suppress("UNUSED_PARAMETER") context: Context): Boolean =
            NativeEntryPoints.backgroundMain()

        fun debugSnapshot(): String {
            val state = NativeRuntime.status()
            return "host=native ui=${isRunning()} dataReady=${state.dataReady} starting=${state.attemptInFlight}"
        }
    }
}
