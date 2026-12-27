package com.openless.app

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Telephony

private const val CODE_TTL = 120_000L

/** Manifest requires BROADCAST_SMS from the sender. No inbox access or raw text extras. */
class ImeSmsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val receivedAtMs = SystemClock.elapsedRealtime()
        val receivedWallMs = System.currentTimeMillis()
        if (intent.action != Telephony.Sms.Intents.SMS_RECEIVED_ACTION ||
            context.checkSelfPermission(Manifest.permission.RECEIVE_SMS) != PackageManager.PERMISSION_GRANTED) return
        runCatching {
            val parts = Telephony.Sms.Intents.getMessagesFromIntent(intent) ?: return
            val sender = parts.firstOrNull()?.originatingAddress?.takeIf { it.isNotBlank() } ?: return
            if (parts.any { it.originatingAddress != sender || it.messageBody == null }) return
            // SMS centre time bounds freshness only; it is not local delivery time.
            val age = receivedWallMs - parts.minOf { it.timestampMillis }
            if (age !in -30_000L until CODE_TTL) return
            ImeSystemCode.publish(parts.joinToString("") { it.messageBody }, CODE_TTL - age.coerceAtLeast(0), receivedAtMs)
        }
    }
}

/** Main-thread, memory-only. Identity binds clicks to the exact offer, even for repeated digits. */
internal object ImeSystemCode {
    class Offer(val digits: String, val expires: Long, val receivedAtMs: Long)
    private var current: Offer? = null
    private val handler by lazy { Handler(Looper.getMainLooper()) }
    private val expiry = Runnable { clear() }
    var changed: (() -> Unit)? = null

    fun extract(message: String) = ImeStructuredClipboard.parse(message).singleOrNull()
        ?.takeIf { it.kind == ImeStructuredClipboard.Kind.OTP }?.value

    fun clear() {
        if (current == null) return
        current = null
        handler.removeCallbacks(expiry)
        changed?.invoke()
    }

    fun publish(message: String, lifetime: Long = CODE_TTL, receivedAtMs: Long = SystemClock.elapsedRealtime()) {
        val digits = extract(message) ?: return
        val expires = receivedAtMs + lifetime
        val remaining = expires - SystemClock.elapsedRealtime()
        if (remaining <= 0) return
        current = Offer(digits, expires, receivedAtMs)
        handler.removeCallbacks(expiry)
        handler.postDelayed(expiry, remaining)
        changed?.invoke()
    }

    fun peek() = current?.takeIf { SystemClock.elapsedRealtime() < it.expires }
    fun take(expected: Offer? = current): String? {
        if (expected !== current) return null
        val value = peek()?.digits
        clear()
        return value
    }
}

internal class ImeCodePaste(private val handler: Handler) {
    private var pending: Runnable? = null
    fun cancel() {
        pending?.let { handler.removeCallbacks(it) }
        pending = null
    }

    fun startOffer(offer: ImeSystemCode.Offer, commit: (String) -> Boolean): Boolean {
        if (ImeSystemCode.peek() !== offer) return false
        if (!start(offer.digits, commit)) return false
        ImeSystemCode.take(offer)
        return true
    }

    // The first write is synchronous. Never replay a partially accepted code.
    fun start(digits: String, commit: (String) -> Boolean): Boolean {
        if (digits.isEmpty()) return false
        cancel()
        var index = 0
        var firstAccepted = false
        val step = object : Runnable {
            override fun run() {
                if (pending !== this) return
                val accepted = runCatching { commit(digits[index++].toString()) }.getOrDefault(false)
                if (index == 1) firstAccepted = accepted
                if (pending !== this) return
                if (accepted && index < digits.length) handler.postDelayed(this, 65L) else pending = null
            }
        }
        pending = step
        step.run()
        return firstAccepted
    }
}
