package com.openless.app.mainui.screens

import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.lifecycle.ViewModel
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Activity-retained controller; never holds an Activity, device_code, or token.
 * Core owns encrypted persistence. Screen disposal must not discard OAuth results. */
class NativeAccountFlow : ViewModel() {
    data class Ticket(val id: String, val code: String, val verify: Uri, val seconds: Long,
                      val expiresAt: String = "", val expiresAtMillis: Long = Long.MAX_VALUE)
    var ticket: Ticket? = null
    var account: JSONObject? = null
    var accountRevision = 0L
        private set
    var nextPollAt = 0L
    var notice = ""
        private set
    var busy = false
        private set
    var foreground = false
        private set
    private var browserPending = false
    private var cancellationRequested = false
    private var gateway: NativeUiGateway? = null
    private var scope: NativeCommandQueue.Scope? = null
    private var commands: Set<String> = emptySet()
    private var restored = false
    private var epoch = 0L
    private val handler = Handler(Looper.getMainLooper())
    private val observers = linkedSetOf<() -> Unit>()
    private val poll = Runnable { pollNow() }
    fun observe(observer: () -> Unit): AutoCloseable { observers += observer; return AutoCloseable { observers -= observer } }
    private fun changed() { observers.toList().forEach { it() } }
    fun configure(gateway: NativeUiGateway, commands: Set<String>) {
        if (this.gateway !== gateway) { scope?.close(); scope = gateway.openScope(); this.gateway = gateway; restored = false }
        this.commands = commands
    }
    fun resume(gateway: NativeUiGateway, commands: Set<String>) {
        configure(gateway, commands); foreground = true
        if (!restored && ticket == null && "restore_native_sign_in" in commands && !busy) {
            busy = true; notice = "restoring"; changed()
            invoke("restore_native_sign_in") { value ->
                restored = true
                ticket = if (value is JSONObject) decode(value) else null
                if (ticket == null) browserPending = false
                nextPollAt = SystemClock.elapsedRealtime() + (ticket?.seconds ?: 0) * 1000
                notice = if (ticket == null) "" else "waiting"
                changed(); schedule()
            }
        } else { changed(); schedule() }
    }
    fun pause() { foreground = false; handler.removeCallbacks(poll) }
    fun start() {
        if (busy || ticket != null) return
        epoch++; cancellationRequested = false; busy = true; notice = "starting"; changed()
        invoke("cloud_sync_e2ee_begin_sign_in") { value ->
            ticket = decode(value as JSONObject)
            restored = true; browserPending = true
            nextPollAt = SystemClock.elapsedRealtime() + ticket!!.seconds * 1000
            notice = "waiting"; changed(); schedule()
        }
    }
    fun consumeBrowserLaunch(): Boolean {
        if (!foreground || !browserPending || ticket == null) return false
        browserPending = false; return true
    }
    fun browserFailed() { notice = "browser_failed"; changed() }
    fun clipboardFailed() { notice = "clipboard_failed"; changed() }
    fun cancel() {
        val current = ticket ?: return
        // Fence stale in-flight callbacks immediately; backend cancellation is
        // serialized with token commit and clears its durable record before ack.
        epoch++; cancellationRequested = true; handler.removeCallbacks(poll); browserPending = false; busy = true; notice = "cancelling"; changed()
        invoke("cloud_sync_e2ee_cancel_sign_in", JSONObject().put("authorizationSessionId", current.id)) {
            ticket = null; cancellationRequested = false; notice = "cancelled"; changed()
            // Cancellation can arrive after Core has already committed success.
            // Reconcile the credential authority rather than display signed-out
            // while a completed login remains valid.
            if ("get_native_account_status" in commands) {
                busy = true
                invoke("get_native_account_status") { value ->
                    val actual = value as JSONObject
                    if (actual.optBoolean("signedIn")) { accountRevision++; account = actual; notice = "signed_in" }
                    changed()
                }
            }
        }
    }
    fun pollNow() {
        val current = ticket ?: return
        if (!foreground || busy || cancellationRequested) return
        if (System.currentTimeMillis() >= current.expiresAtMillis) {
            busy = true; notice = "expired"; changed()
            invoke("cloud_sync_e2ee_cancel_sign_in", JSONObject().put("authorizationSessionId", current.id)) {
                ticket = null; notice = "expired"; changed()
            }
            return
        }
        if (SystemClock.elapsedRealtime() < nextPollAt) { schedule(); return }
        busy = true; notice = "polling"; changed()
        nextPollAt = SystemClock.elapsedRealtime() + current.seconds * 1000
        invoke("cloud_sync_e2ee_poll_sign_in", JSONObject().put("authorizationSessionId", current.id)) { raw ->
            val result = raw as JSONObject
            when (result.getString("status")) {
                "signed_in" -> {
                    accountRevision++
                    account = JSONObject().put("signedIn", true).put("login", result.getJSONObject("account").getString("login"))
                    ticket = null; notice = "signed_in"; browserPending = false
                }
                "pending" -> {
                    if (result.optBoolean("slowDown")) {
                        ticket = current.copy(seconds = (current.seconds + 5).coerceAtMost(300))
                        nextPollAt = SystemClock.elapsedRealtime() + ticket!!.seconds * 1000
                    }
                    notice = "waiting"
                }
                "expired" -> { ticket = null; notice = "expired" }
                "denied" -> { ticket = null; notice = "denied" }
                else -> { notice = "failed" }
            }
            changed(); schedule()
        }
    }
    private fun decode(o: JSONObject): Ticket {
        val url = Uri.parse(o.getString("verificationUri"))
        check(url.toString() == "https://github.com/login/device")
        val expiry = o.optLong("expiresAtEpochMillis", 0).takeIf { it > 0 }
            ?: o.optString("expiresAt").takeIf(String::isNotBlank)?.let { java.time.Instant.parse(it).toEpochMilli() }
            ?: error("Missing authorization expiry")
        check(expiry > System.currentTimeMillis())
        return Ticket(o.getString("authorizationSessionId"), o.getString("userCode"), url,
            o.getLong("intervalSeconds").coerceIn(1, 300), o.optString("expiresAt"), expiry)
    }
    private fun schedule() {
        handler.removeCallbacks(poll)
        if (foreground && ticket != null && !busy && !cancellationRequested) handler.postDelayed(poll, (nextPollAt - SystemClock.elapsedRealtime()).coerceAtLeast(200))
    }
    private fun invoke(command: String, args: JSONObject = JSONObject(), done: (Any) -> Unit) {
        val gateway = gateway; val scope = scope
        if (gateway == null || scope == null || command !in commands) { busy = false; notice = "unavailable"; changed(); return }
        val generation = epoch
        gateway.invoke(scope, command, args, { it }) { result ->
            if (generation != epoch) return@invoke
            busy = false
            try {
                result.fold(done) { failure ->
                    notice = when {
                        cancellationRequested -> "cancel_failed"
                        failure.message.orEmpty().let { it.contains("oauth_device_flow_disabled") || it.contains("oauth_client_configuration") || it.contains("oauth_provider_rejected") } -> "configuration_failed"
                        failure.message.orEmpty().contains("timeout") -> "network_timeout"
                        failure.message.orEmpty().contains("connect_or_tls") -> "network_connect"
                        failure.message.orEmpty().contains("Persistence", true) || failure.message.orEmpty().contains("persistence", true) -> "storage_failed"
                        else -> "network_failed"
                    }
                    nextPollAt = SystemClock.elapsedRealtime() + (ticket?.seconds ?: 5).coerceAtLeast(5) * 1000
                    changed(); schedule()
                }
            } catch (_: Exception) {
                notice = "invalid_response"
                nextPollAt = SystemClock.elapsedRealtime() + 5000
                changed(); schedule()
            }
        }
    }
    override fun onCleared() { handler.removeCallbacksAndMessages(null); scope?.close(); observers.clear() }
}
