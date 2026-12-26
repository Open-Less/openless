package com.openless.app.mainui.navigation

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.util.Log
import com.openless.app.MainActivity
import java.lang.ref.WeakReference

object NativeEntryPoints {
    const val EXTRA_DESTINATION = "com.openless.app.native.DESTINATION"
    const val EXTRA_PANEL = "com.openless.app.native.PANEL"
    private val destinations = setOf("overview", "history", "vocabulary", "settings", "style")
    private val panels = setOf("voice-edit")
    private val main = Handler(Looper.getMainLooper())
    private val lock = Any()
    private var active: WeakReference<Activity>? = null
    private var epoch = 0L

    fun attach(activity: Activity) { synchronized(lock) { epoch++; active = WeakReference(activity) } }
    fun detach(activity: Activity) {
        synchronized(lock) {
            if (active?.get() === activity) { epoch++; active = null }
        }
    }
    fun isPresent(): Boolean = synchronized(lock) { active?.get() != null }

    fun intent(context: Context, destination: String = "overview", panel: String? = null): Intent {
        require(destination in destinations) { "Unsupported native destination" }
        require(panel == null || panel in panels) { "Unsupported native panel" }
        return Intent(context, MainActivity::class.java).apply {
            putExtra(EXTRA_DESTINATION, destination)
            if (panel != null) putExtra(EXTRA_PANEL, panel)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        }
    }

    fun open(context: Context, destination: String = "overview", panel: String? = null): Boolean {
        val application = requireNotNull(context.applicationContext)
        val request = intent(application, destination, panel)
        return main.post {
            runCatching { application.startActivity(request) }.onFailure {
                Log.w("OpenLessNativeUi", "Native activity launch was rejected")
            }
        }
    }

    /** Backgrounds the active main Activity for Voice Edit target restoration. */
    fun backgroundMain(): Boolean {
        val captured = synchronized(lock) { if (active?.get() == null) null else epoch } ?: return false
        return main.post {
            val activity = synchronized(lock) { if (epoch == captured) active?.get() else null }
            if (activity != null && !activity.isFinishing && !activity.isDestroyed) activity.moveTaskToBack(true)
        }
    }
}
