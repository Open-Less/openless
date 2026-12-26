package com.openless.app

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import org.json.JSONObject
import java.util.concurrent.CompletableFuture

/** A panel has its own empty insertion surface. No host text, spans, selection or
 * composing preview is ever passed to the provider. Only explicit Send crosses
 * the boundary, as a single normal IME insertion at the current selection. */
internal class ImeToolPort(
    private val editor: String,
    private val active: () -> Boolean,
    private val computer: Boolean = false,
    private val insert: (String) -> Boolean
) : ImeLivePort {
    private val main = Handler(Looper.getMainLooper())
    private var revision = 1L
    private var translation: String? = null
    private fun snapshot() = ImeLiveSnapshot(JSONObject()
        .put("editor", editor).put("document_revision", revision.toString())
        .put("selection", JSONObject().put("start", 0).put("end", 0))
        .put("field", "normal").put("verified", true).put("composing_region", false)
        .put("document", ""), "", "")

    private fun <T> dispatch(readOnly: Boolean = false, action: (Boolean) -> T): CompletableFuture<T> {
        // A panel capture only reads private state. Let the actor bound that wait
        // (2 s); a slow first layout must not masquerade as a revoked editor.
        // Mutations still expire before the actor's 800 ms acknowledgement wait.
        val deadline = if (readOnly) Long.MAX_VALUE else SystemClock.elapsedRealtime() + 750
        val result = CompletableFuture<T>()
        main.post {
            try { result.complete(action(SystemClock.elapsedRealtime() < deadline && active())) }
            catch (e: Exception) { result.completeExceptionally(e) }
        }
        return result
    }
    override fun capture() = dispatch(readOnly = true) { if (it) snapshot() else null }
    override fun legacyBackspace() = CompletableFuture.completedFuture(Unit)
    override fun previewTranslation(text: String) = dispatch { valid ->
        translation = text.takeIf { valid && it.isNotBlank() }
        translation != null
    }
    override fun clearTranslation() = dispatch { translation = null }
    override fun finishTranslation() = dispatch { valid ->
        val text = translation
        translation = null
        if (valid && text != null && insert(text)) { revision++; true } else false
    }
    override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean) = dispatch { valid ->
        val before = snapshot()
        val text = grant.getString("text")
        val range = grant.getJSONObject("replace")
        val outcome = when {
            !valid || text.isEmpty() || (!computer && text.isBlank()) || range.getInt("start") != 0 || range.getInt("end") != 0 ||
                !claim(before) -> "not_applied"
            insert(text) -> { revision++; "applied" }
            else -> "not_applied"
        }
        ImeLiveReceipt(outcome, snapshot(), "")
    }
}
