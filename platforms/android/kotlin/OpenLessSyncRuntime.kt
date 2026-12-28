package com.openless.app

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.Handler
import android.os.Looper
import com.openless.app.mainui.core.NativeRuntime
import org.json.JSONObject

/** Installed only after the main activity becomes visible. IME startup never schedules a sync. */
internal object OpenLessSyncRuntime {
    private val handler = Handler(Looper.getMainLooper())
    private val scope = NativeRuntime.openScreenScope()
    private var started = false
    private var running = false
    private var dirty = false
    private val work = Runnable { checkStatus() }

    fun activate(context: Context) {
        if (!started) {
            started = true
            val manager = context.getSystemService(ConnectivityManager::class.java)
            runCatching {
                manager?.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                    override fun onAvailable(network: Network) { handler.post { schedule() } }
                })
            }
        }
        schedule()
    }

    fun event(kind: String, payload: String) {
        if (!started || kind != "backend:event") return
        when (syncEventType(payload)) {
            "preferences_changed", "history_changed", "style_packs_changed",
            "vocabulary_changed", "credentials_changed" -> schedule()
        }
    }

    private fun schedule(delay: Long = 1800L) {
        handler.removeCallbacks(work)
        handler.postDelayed(work, delay)
    }

    private fun checkStatus() {
        if (running) { dirty = true; return }
        if (!NativeRuntime.status().dataReady) return
        NativeRuntime.invoke(scope, "syncStatus", decode = { it as JSONObject }) { reply ->
            val status = reply.getOrNull() ?: return@invoke
            if (status.isNull("deviceId") || status.optString("mode") == "Disabled") return@invoke
            if (status.optString("state") == "Syncing") { schedule(5000); return@invoke }
            if (status.optString("state") !in listOf("Ready", "Conflict") &&
                status.optString("errorCode") !in listOf("busy", "runtime_busy", "transport_failed")) return@invoke
            running = true
            NativeRuntime.invoke(scope, "syncNow", decode = { Unit }) { result ->
                running = false
                if (dirty || result.exceptionOrNull()?.message in listOf("busy", "runtime_busy")) schedule(5000)
                dirty = false
            }
        }
    }
}

internal fun syncEventType(payload: String): String? =
    runCatching { JSONObject(payload).getJSONObject("kind").getString("type") }.getOrNull()
