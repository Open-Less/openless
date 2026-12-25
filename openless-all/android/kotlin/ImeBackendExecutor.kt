package com.openless.app

import java.util.concurrent.atomic.AtomicBoolean

/** Trusted native-only grant contract; never reconstructed from UI events or ordinary JSON.
 * Offsets are Unicode scalars. Platform implementations must convert against the same revision.
 */
data class ImeBackendScope(val session: String, val generation: String, val revision: String)
data class ImeBackendToken(val session: String, val transaction: String, val attempt: String)
data class ImeBackendState(val editor: String, val documentRevision: String, val start: Long,
    val end: Long, val field: String, val composing: Boolean, val verified: Boolean)
data class ImeBackendWrite(val scope: ImeBackendScope, val token: ImeBackendToken,
    val expected: ImeBackendState, val text: String, val consumeEnd: Int,
    val kind: String = "commit", val replaceStart: Long? = null, val replaceEnd: Long? = null,
    val expectedInserted: String? = null, val selectionAfter: Long? = null, val selectionEndAfter: Long? = null)
enum class ImeBackendResult { APPLIED, NOT_APPLIED, OUTCOME_UNKNOWN, BUSY, DUPLICATE, DISABLED, LIMIT, INVALID_GRANT }

/** Core `daily_double_space` (English, pre-existing trailing space) authorizes a collapsed
 * caret at `expected.end` but replaces exactly the one scalar before it with ". ".
 * This is the sole widened daily range; every other field must match that shape exactly.
 * Document-content conditions (alphabetic stem token, no `. : / @ \` in token) are
 * rechecked by the Android port against its fresh verified snapshot before mutation. */
internal fun isEnglishDoubleSpaceWrite(w: ImeBackendWrite): Boolean =
    w.kind == "punctuation" && w.text == ". " && w.consumeEnd == 0 &&
    w.expected.start == w.expected.end && w.expected.end >= 1 &&
    w.replaceStart == w.expected.end - 1 && w.replaceEnd == w.expected.end &&
    w.expectedInserted == " " && w.selectionAfter == w.replaceStart!! + 2 &&
    (w.selectionEndAfter == null || w.selectionEndAfter == w.selectionAfter)

/** InputConnection abstraction. All edit methods run on the actual editor execution thread.
 * commitText MUST recompare expected against the real connection immediately before mutation.
 * APPLIED requires complete readback/receipt evidence, NOT a bare Android boolean.
 * NOT_APPLIED guarantees zero mutation. Timeout/partial/missing receipt is OUTCOME_UNKNOWN.
 */
interface ImeInputConnectionPort {
    fun onEditorThread(): Boolean
    fun inspect(): ImeBackendState
    fun beginBatchEdit(): Boolean
    fun commitText(expected: ImeBackendState, text: String, stillAuthorized: () -> Boolean): ImeBackendResult
    fun endBatchEdit(): Boolean
    /** Only a trusted Core Undo/Delete HostWrite may call this exact-region replacement. */
    fun undoCommit(expected: ImeBackendState, start: Long, end: Long, text: String,
        expectedInserted: String, stillAuthorized: () -> Boolean): ImeBackendResult = ImeBackendResult.NOT_APPLIED
    fun dailyEdit(write: ImeBackendWrite, stillAuthorized: () -> Boolean): ImeBackendResult = ImeBackendResult.NOT_APPLIED
    // Declared for capability parity, deliberately NOT authorized by local-composition grants.
    fun setComposingText(text: String): Boolean
    fun deleteSurroundingText(beforeUtf16: Int, afterUtf16: Int): Boolean
    fun recoveryReady(token: ImeBackendToken): Boolean
}

/** Default OFF. Single-flight and bounded replay ledger, private to a trusted native adapter.
 * Does not take keyboard input, render UI, or provide another Core commit API.
 */
class ImeBackendExecutor(private val port: ImeInputConnectionPort, private val enabled: Boolean = false) {
    private val running = AtomicBoolean(false)
    @Volatile private var bound: ImeBackendScope? = null
    private val seen = mutableSetOf<ImeBackendToken>() // protected by running
    private var unknown: ImeBackendToken? = null
    fun bindScope(scope: ImeBackendScope?) { bound = scope }

    /** expired is a nonblocking monotonic deadline probe, injected for deterministic tests.
     * The caller queues editor work; it must never wait on this from a UI/actor state lock.
     */
    fun execute(write: ImeBackendWrite, expired: () -> Boolean = { false }): ImeBackendResult {
        if (!enabled) return ImeBackendResult.DISABLED
        if (!running.compareAndSet(false, true)) return ImeBackendResult.BUSY
        try {
            if (unknown != null) return ImeBackendResult.BUSY
            if (!valid(write)) return ImeBackendResult.INVALID_GRANT
            if (seen.contains(write.token)) return ImeBackendResult.DUPLICATE
            if (seen.size >= 4096) return ImeBackendResult.LIMIT
            seen.add(write.token)
            var batchStarted = false
            var mutationIssued = false
            var outcome = ImeBackendResult.NOT_APPLIED
            try {
                if (!port.onEditorThread() || expired() || !current(write)) return outcome
                batchStarted = true // even a throwing begin may have opened a batch
                if (!port.beginBatchEdit()) return outcome
                if (expired() || !current(write)) return outcome
                mutationIssued = true
                val receipt = if (write.kind in listOf("punctuation", "cursor", "suggestion")) port.dailyEdit(write) { bound == write.scope && !expired() }
                else if (write.kind == "undo" || write.kind == "delete") {
                    port.undoCommit(write.expected, requireNotNull(write.replaceStart), requireNotNull(write.replaceEnd),
                        write.text, requireNotNull(write.expectedInserted)) { bound == write.scope && !expired() }
                } else port.commitText(write.expected, write.text) { bound == write.scope && !expired() }
                outcome = when (receipt) {
                    ImeBackendResult.APPLIED, ImeBackendResult.NOT_APPLIED, ImeBackendResult.OUTCOME_UNKNOWN -> receipt
                    else -> ImeBackendResult.OUTCOME_UNKNOWN
                }
                if (expired() && mutationIssued) outcome = ImeBackendResult.OUTCOME_UNKNOWN
            } catch (_: Exception) {
                outcome = if (mutationIssued) ImeBackendResult.OUTCOME_UNKNOWN else ImeBackendResult.NOT_APPLIED
            } finally {
                if (batchStarted) {
                    try { if (!port.endBatchEdit() && mutationIssued) outcome = ImeBackendResult.OUTCOME_UNKNOWN }
                    catch (_: Exception) { if (mutationIssued) outcome = ImeBackendResult.OUTCOME_UNKNOWN }
                }
            }
            try { if (mutationIssued && expired()) outcome = ImeBackendResult.OUTCOME_UNKNOWN }
            catch (_: Exception) { if (mutationIssued) outcome = ImeBackendResult.OUTCOME_UNKNOWN }
            if (outcome == ImeBackendResult.OUTCOME_UNKNOWN) unknown = write.token
            return outcome
        } finally { running.set(false) }
    }
    /** Stop/drain/readback must finish EXTERNALLY. No reverse delete/commit "rollback". */
    fun reconcile(token: ImeBackendToken): Boolean {
        if (!enabled || !running.compareAndSet(false, true)) return false
        try {
            if (unknown != token || !port.recoveryReady(token)) return false
            unknown = null; bound = null
            return true
        } catch (_: Exception) { return false }
        finally { running.set(false) }
    }
    private fun current(w: ImeBackendWrite): Boolean = bound == w.scope &&
        w.expected.verified && !w.expected.composing && port.inspect() == w.expected
    private fun valid(w: ImeBackendWrite): Boolean =
        listOf(w.scope.session, w.scope.generation, w.scope.revision, w.token.session,
            w.token.transaction, w.token.attempt, w.expected.editor, w.expected.documentRevision).all { id(it) } &&
        w.scope.session == w.token.session && w.expected.start >= 0 && w.expected.end >= w.expected.start &&
        w.expected.end <= 0xffffffffL && w.text.length <= 8192 &&
        w.text.codePointCount(0, w.text.length) <= 4096 && when (w.kind) {
            "punctuation", "cursor", "suggestion" -> w.consumeEnd == 0 && w.selectionAfter != null && w.selectionAfter in 0..4096 &&
                (w.selectionEndAfter == null || w.selectionEndAfter in w.selectionAfter..4096) &&
                (((w.replaceStart == w.expected.start && w.replaceEnd == w.expected.end) || isEnglishDoubleSpaceWrite(w)) && w.expectedInserted != null) &&
                w.expectedInserted.codePointCount(0,w.expectedInserted.length).toLong() == requireNotNull(w.replaceEnd) - requireNotNull(w.replaceStart) &&
                (if(w.kind=="cursor") w.text.isEmpty() && (w.selectionEndAfter == null || w.selectionEndAfter == w.selectionAfter) else w.text.isNotEmpty())
            "commit" -> w.selectionAfter == null && w.selectionEndAfter == null && w.consumeEnd in 1..4096 && w.text.isNotEmpty() && w.replaceStart == null && w.replaceEnd == null && w.expectedInserted == null
            "undo", "delete" -> (w.kind != "delete" || w.text.isEmpty()) && w.consumeEnd == 0 && w.replaceStart != null && w.replaceEnd != null && w.expectedInserted != null &&
                w.replaceStart >= 0 && w.replaceEnd > w.replaceStart && w.replaceEnd <= 0xffffffffL &&
                ((w.kind == "undo" && w.expected.start == w.expected.end && w.expected.end == w.replaceEnd) || (w.kind == "delete" && w.expected.start >= w.replaceStart && w.expected.end <= w.replaceEnd && (w.replaceStart == 0L || w.expected.end == w.replaceEnd))) &&
                w.expectedInserted.length <= 8192 && w.expectedInserted.codePointCount(0, w.expectedInserted.length).toLong() == w.replaceEnd - w.replaceStart
            else -> false
        }
    private fun id(s: String): Boolean = Regex("0|[1-9][0-9]{0,19}").matches(s) &&
        (s.length < 20 || s <= "18446744073709551615")
}

/** Shared backend-only feature/privacy gate. No persistence, capture, stats read or model call
 * occurs before authorize(). Implementations still recheck immediately before actual upload.
 */
data class ImeBackendOptions(val learning: Boolean = false, val rerank: Boolean = false,
    val rejection: Boolean = false, val cloudConsent: Boolean = false, val localSpeech: Boolean = false,
    val sensitiveLocal: Boolean = false, val advanced: Boolean = false)
class ImeBackendSignals(private val enabled: Boolean = false) {
    @Volatile private var scope: ImeBackendScope? = null
    @Volatile private var field: String = "unknown"
    @Volatile private var options = ImeBackendOptions()
    @Volatile private var hostBusy = false
    @Synchronized fun bind(scope: ImeBackendScope?, field: String, options: ImeBackendOptions, hostBusy: Boolean = false) {
        this.scope = scope; this.field = field; this.options = options; this.hostBusy = hostBusy
    }
    @Synchronized fun authorize(captured: ImeBackendScope, operation: String): Boolean {
        if (!enabled || scope != captured || hostBusy) return false
        return when (operation) {
            "learning", "stats" -> field == "normal" && options.learning
            "rejection" -> field == "normal" && options.learning && options.rejection
            "rerank" -> field == "normal" && options.rerank
            "spatial", "glide", "prediction", "undo_commit" -> field == "normal" && options.advanced
            "calibration", "calibration_stats" -> field == "normal" && options.learning && options.advanced
            "cloud_asr" -> field == "normal" && options.cloudConsent
            "local_asr" -> options.localSpeech && (field == "normal" || options.sensitiveLocal)
            else -> false
        }
    }
}
