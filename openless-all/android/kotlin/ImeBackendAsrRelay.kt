package com.openless.app

/** Only trusted Core ASR grants may enter this relay. Audio is the COMPLETE sealed PCM,
 * not a suffix/ring buffer. Provider work stays in an independent execution domain.
 */
data class ImeBackendAsrTicket(val scope: ImeBackendScope, val recording: String,
    val attempt: String, val backend: String, val sampleRate: Int = 16000)
interface ImeBackendAsrPort {
    fun enqueue(ticket: ImeBackendAsrTicket, pcm: ShortArray, stillAuthorized: () -> Boolean,
        complete: (String?) -> Unit)
    fun result(ticket: ImeBackendAsrTicket, finalText: String?) // queues Core asr_result, NEVER writes editor
    fun cancel(ticket: ImeBackendAsrTicket) // signal only, never wait/join
}
class ImeBackendAsrRelay(private val signals: ImeBackendSignals, private val port: ImeBackendAsrPort) {
    private var active: ImeBackendAsrTicket? = null
    private val seen = mutableSetOf<ImeBackendAsrTicket>()
    @Synchronized fun dispatch(ticket: ImeBackendAsrTicket, completePcm: ShortArray): Boolean {
        if (ticket.backend !in listOf("cloud", "local") || ticket.sampleRate !in 8000..48000 ||
            completePcm.isEmpty() || completePcm.size > ticket.sampleRate * 60) return false
        val operation = "${ticket.backend}_asr"
        if (!signals.authorize(ticket.scope, operation)) return false
        if (active != null || ticket in seen || seen.size >= 4096) return false
        seen.add(ticket)
        active = ticket
        try {
            port.enqueue(ticket, completePcm, { current(ticket, operation) }) { text -> finish(ticket, operation, text) }
        } catch (_: Exception) { active = null; port.cancel(ticket); return false }
        return true
    }
    @Synchronized private fun current(ticket: ImeBackendAsrTicket, operation: String): Boolean =
        active == ticket && signals.authorize(ticket.scope, operation)
    @Synchronized private fun finish(ticket: ImeBackendAsrTicket, operation: String, text: String?) {
        if (!current(ticket, operation)) { if (active == ticket) { active = null; port.cancel(ticket) }; return }
        active = null
        if (text != null && text.codePointCount(0, text.length) > 4096) { port.cancel(ticket); return }
        port.result(ticket, text) // no retry here; Core alone decides cloud -> local attempt 2
    }
    @Synchronized fun cancel() { active?.let { active = null; port.cancel(it) } }
}
