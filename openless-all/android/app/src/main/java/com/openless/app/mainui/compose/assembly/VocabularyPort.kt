package com.openless.app.mainui.compose.assembly

import androidx.lifecycle.Lifecycle
import com.openless.app.mainui.compose.routes.vocab.VocabularyFilter
import com.openless.app.mainui.compose.routes.vocab.filterVocabularyRows
import com.openless.app.mainui.compose.secondary.vocabulary.*
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.screens.NativeVocabulary
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.suspendCancellableCoroutine
import org.json.JSONArray
import org.json.JSONObject
import kotlin.coroutines.resumeWithException

internal fun projectWords(rows: List<NativeVocabulary>, filter: VocabularyFilter): List<VocabularyWord> {
    require(rows.all { it.note.length <= 4096 })
    val visible = filterVocabularyRows(rows, filter).mapTo(hashSetOf()) { it.id }
    return rows.map { VocabularyWord(it.id, it.phrase, it.id in visible, it.enabled) }
}

internal class DictionaryRejected : Exception()

// Only normalize the binding failure explicitly delivered by NativeCommandQueue.
internal fun <T> vocabularyDelivery(result: Result<T>): Result<T> =
    if (result.exceptionOrNull() is LinkageError) Result.failure(IllegalStateException("Native binding unavailable"))
    else result

private fun decodeVocabularyRow(raw: Any): NativeVocabulary {
    require(raw is JSONObject)
    // Android's getString/getBoolean coerce non-string identities and textual booleans.
    val id = raw.opt("id")
    val phrase = raw.opt("phrase")
    val enabled = raw.opt("enabled")
    val note = raw.opt("note")
    require(id is String && phrase is String && enabled is Boolean)
    require(note == null || note === JSONObject.NULL || note is String)
    return NativeVocabulary(id, phrase, note as? String ?: "", enabled)
}

internal fun decodeAddedWord(raw: Any, filter: VocabularyFilter): VocabularyResult.Added {
    val row = decodeVocabularyRow(raw)
    return VocabularyResult.Added(projectWords(listOf(row), filter).single())
}

internal inline fun vocabularyWrite(block: () -> VocabularyResult): VocabularyResult = try {
    block()
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (_: Exception) {
    VocabularyResult.Unknown
}

// Only the value inside a successful native envelope is dictionary data.
internal fun decodeDictionary(raw: Any, filter: VocabularyFilter): VocabularySecondaryState = try {
    val array = raw as JSONArray
    require(array.length() <= 4096)
    val rows = List(array.length()) { decodeVocabularyRow(array.getJSONObject(it)) }
    // remove_vocab has no inverse that preserves the original identity.
    VocabularySecondaryState.open(projectWords(rows, filter), array.length(), supportsUndo = false)
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (_: Exception) {
    // Includes checked Android JSON failures. Do not retain the rejected value or cause.
    throw DictionaryRejected()
}

/** One START interval. The page invalidates this owner before closing its queue scope. */
internal class VocabularyPort(
    private val gateway: NativeUiGateway,
    private val commands: Set<String>,
    private val lifecycle: Lifecycle,
    private val filter: VocabularyFilter,
) {
    private val scope = gateway.openScope()
    fun close() = scope.close()

    private suspend fun <T> invoke(command: String, args: JSONObject, decode: (Any) -> T): T {
        check(!scope.isClosed && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) && command in commands)
        return suspendCancellableCoroutine { continuation ->
            val call = gateway.invoke(scope, command, args, decode) { continuation.resumeWith(vocabularyDelivery(it)) }
            call.addTerminalListener { continuation.resumeWithException(IllegalStateException("Delivery interrupted")) }
            continuation.invokeOnCancellation { call.cancel() }
        }
    }

    // The primary bridge deliberately truncates to 100. Never clear a partial dictionary.
    suspend fun load(): VocabularySecondaryState = load(filter)

    private suspend fun load(filter: VocabularyFilter): VocabularySecondaryState = invoke("list_vocab", JSONObject()) { raw ->
        decodeDictionary(raw, filter)
    }

    suspend fun perform(request: VocabularyEffect): VocabularyResult = perform(request, filter)

    // Capture only the filter value in worker decoders, not the lifecycle-bound port.
    private suspend fun perform(request: VocabularyEffect, filter: VocabularyFilter): VocabularyResult {
        val command = when (request) {
            is VocabularyEffect.Add -> "add_vocab"
            is VocabularyEffect.Update -> "update_vocab"
            is VocabularyEffect.SetEnabled -> "set_vocab_enabled"
            is VocabularyEffect.Delete -> "remove_vocab"
            // No identity-preserving undo, keyboard sync or confirmed share command.
            is VocabularyEffect.Share, is VocabularyEffect.Sync, is VocabularyEffect.Undo ->
                return VocabularyResult.RejectedBeforeDispatch
        }
        if (command !in commands || scope.isClosed) return VocabularyResult.RejectedBeforeDispatch
        return vocabularyWrite {
            when (request) {
                is VocabularyEffect.Add -> invoke(command, JSONObject().put("phrase", request.phrase)) { raw ->
                    decodeAddedWord(raw, filter)
                }
                is VocabularyEffect.Update -> invoke(command, JSONObject()
                    .put("id", request.id)
                    .put("phrase", request.phrase)) { raw ->
                    check(raw === JSONObject.NULL)
                    VocabularyResult.Applied
                }
                is VocabularyEffect.SetEnabled -> invoke(command, JSONObject()
                    .put("id", request.id)
                    .put("enabled", request.enabled)) { raw ->
                    check(raw === JSONObject.NULL)
                    VocabularyResult.Applied
                }
                is VocabularyEffect.Delete -> {
                    // No bulk endpoint. A partial batch must reconcile, never acknowledge the set.
                    for (id in request.ids) {
                        invoke(command, JSONObject().put("id", id)) { check(it === JSONObject.NULL) }
                    }
                    VocabularyResult.Applied
                }
                else -> VocabularyResult.RejectedBeforeDispatch
            }
        }
    }
}
