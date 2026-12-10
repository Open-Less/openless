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
        if (JsonKeyScanner(payloadJson).hasDuplicateKeys()) return@runCatching null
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

private class JsonKeyScanner(private val text: String) {
    private var position = 0

    fun hasDuplicateKeys(): Boolean {
        skipWhitespace()
        val duplicate = parseValue()
        skipWhitespace()
        check(position == text.length) { "Trailing JSON input" }
        return duplicate
    }

    private fun parseValue(): Boolean {
        skipWhitespace()
        return when (text.getOrNull(position)) {
            '{' -> parseObject()
            '[' -> parseArray()
            '"' -> { parseString(); false }
            null -> error("Missing JSON value")
            else -> { parsePrimitive(); false }
        }
    }

    private fun parseObject(): Boolean {
        position++
        skipWhitespace()
        if (consume('}')) return false
        val keys = HashSet<String>()
        while (true) {
            skipWhitespace()
            val key = parseString()
            if (!keys.add(key)) return true
            skipWhitespace()
            expect(':')
            if (parseValue()) return true
            skipWhitespace()
            if (consume('}')) return false
            expect(',')
        }
    }

    private fun parseArray(): Boolean {
        position++
        skipWhitespace()
        if (consume(']')) return false
        while (true) {
            if (parseValue()) return true
            skipWhitespace()
            if (consume(']')) return false
            expect(',')
        }
    }

    private fun parseString(): String {
        expect('"')
        val value = StringBuilder()
        while (position < text.length) {
            when (val character = text[position++]) {
                '"' -> return value.toString()
                '\\' -> value.append(parseEscape())
                else -> {
                    check(character >= ' ') { "Control character in JSON string" }
                    value.append(character)
                }
            }
        }
        error("Unterminated JSON string")
    }

    private fun parseEscape(): Char = when (val escaped = text.getOrNull(position++)) {
        '"', '\\', '/' -> escaped
        'b' -> '\b'
        'f' -> '\u000c'
        'n' -> '\n'
        'r' -> '\r'
        't' -> '\t'
        'u' -> text.substring(position, position + 4).also { position += 4 }
            .toInt(16).toChar()
        else -> error("Invalid JSON escape")
    }

    private fun parsePrimitive() {
        while (position < text.length && text[position] !in ",]} \t\r\n") position++
        check(position > 0) { "Missing JSON primitive" }
    }

    private fun skipWhitespace() {
        while (text.getOrNull(position)?.let { it == ' ' || it == '\t' || it == '\r' || it == '\n' } == true) {
            position++
        }
    }

    private fun consume(character: Char): Boolean = if (text.getOrNull(position) == character) {
        position++
        true
    } else {
        false
    }

    private fun expect(character: Char) { check(consume(character)) { "Expected JSON '$character'" } }
}
