package com.openless.app.mainui.compose.assembly

import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.openless.app.mainui.compose.routes.vocab.VocabularyFilter
import com.openless.app.mainui.compose.routes.vocab.filterVocabularyRows
import com.openless.app.mainui.compose.secondary.vocabulary.*
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.screens.NativeScreenData
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.suspendCancellableCoroutine
import org.json.JSONArray
import org.json.JSONObject
import kotlin.coroutines.resumeWithException

/** One screen lifetime. NativeCommandQueue owns cancellation; no second pending-call registry. */
internal class VocabularyPort(
    private val gateway: NativeUiGateway,
    private val commands: Set<String>,
    private val lifecycle: Lifecycle,
) {
    private val scope = gateway.openScope()
    private val stop = LifecycleEventObserver { _, event ->
        if (event == Lifecycle.Event.ON_STOP || event == Lifecycle.Event.ON_DESTROY) close()
    }

    init { lifecycle.addObserver(stop) }

    fun close() {
        lifecycle.removeObserver(stop)
        scope.close()
    }

    private suspend fun <T> invoke(command: String, args: JSONObject, decode: (Any) -> T): T {
        check(!scope.isClosed && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) && command in commands)
        return suspendCancellableCoroutine { continuation ->
            val call = gateway.invoke(scope, command, args, decode) { continuation.resumeWith(it) }
            call.addTerminalListener { continuation.resumeWithException(IllegalStateException("Delivery interrupted")) }
            continuation.invokeOnCancellation { call.cancel() }
        }
    }

    // The primary bridge deliberately truncates to 100. Never clear a partial dictionary.
    suspend fun load(filter: VocabularyFilter): VocabularySecondaryState = invoke("list_vocab", JSONObject()) { raw ->
        val array = raw as JSONArray
        require(array.length() <= 4096)
        val rows = List(array.length()) { NativeScreenData.createdVocabulary(array.getJSONObject(it)) }
        require(rows.all { it.note.length <= 4096 })
        val visible = filterVocabularyRows(rows, filter).mapTo(hashSetOf()) { it.id }
        VocabularySecondaryState.open(rows.map { VocabularyWord(it.id, it.phrase, it.id in visible) }, array.length())
    }

    suspend fun perform(request: VocabularyEffect): VocabularyResult {
        val command = when (request) {
            is VocabularyEffect.Add -> "add_vocab"
            is VocabularyEffect.Delete -> "remove_vocab"
            // No identity-preserving undo, keyboard sync or confirmed share command.
            is VocabularyEffect.Share, is VocabularyEffect.Sync, is VocabularyEffect.Undo ->
                return VocabularyResult.RejectedBeforeDispatch
        }
        if (command !in commands || scope.isClosed) return VocabularyResult.RejectedBeforeDispatch
        return try {
            when (request) {
                is VocabularyEffect.Add -> invoke(command, JSONObject().put("phrase", request.phrase)) { raw ->
                    val row = NativeScreenData.createdVocabulary(raw)
                    VocabularyResult.Added(VocabularyWord(row.id, row.phrase))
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
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            VocabularyResult.Unknown
        }
    }
}
