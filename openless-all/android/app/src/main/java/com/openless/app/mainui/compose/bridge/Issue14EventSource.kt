package com.openless.app.mainui.compose.bridge

import com.openless.app.mainui.core.NativeCoreEvents
import org.json.JSONObject

sealed interface Issue14CoreEvent {
    data class Bootstrap(
        val dataReady: Boolean,
        val attemptInFlight: Boolean?,
        val error: String?,
    ) : Issue14CoreEvent

    data object BackendChanged : Issue14CoreEvent
    data object Resync : Issue14CoreEvent
}

fun interface Issue14EventSubscription {
    fun close()
}

fun interface Issue14EventListener {
    fun onEvent(event: Issue14CoreEvent)
}

fun interface Issue14EventSource {
    fun observe(listener: Issue14EventListener): Issue14EventSubscription
}

object NativeIssue14EventSource : Issue14EventSource {
    override fun observe(listener: Issue14EventListener): Issue14EventSubscription {
        val nativeListener = object : NativeCoreEvents.Listener {
            override fun onCoreEvent(kind: String, payloadJson: String) {
                decodeIssue14CoreEvent(kind, payloadJson)?.let(listener::onEvent)
            }
        }
        val subscription = NativeCoreEvents.observe(nativeListener)
        return Issue14EventSubscription { subscription.close() }
    }
}

/** Decode the bounded native wire event before it crosses the presentation seam. */
internal fun decodeIssue14CoreEvent(kind: String, payloadJson: String): Issue14CoreEvent? {
    if (payloadJson.length > 1_048_576) return null
    return runCatching {
        val payload = JSONObject(payloadJson)
        when (kind) {
            "backend:bootstrap" -> Issue14CoreEvent.Bootstrap(
                dataReady = payload.getBoolean("dataReady"),
                attemptInFlight = if (payload.has("attemptInFlight")) {
                    payload.getBoolean("attemptInFlight")
                } else {
                    null
                },
                error = if (payload.has("error") && !payload.isNull("error")) {
                    payload.getString("error").take(400)
                } else {
                    null
                },
            )
            "backend:event" -> Issue14CoreEvent.BackendChanged
            "backend:resync" -> Issue14CoreEvent.Resync
            else -> null
        }
    }.getOrNull()
}
