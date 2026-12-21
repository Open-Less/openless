package com.openless.app.mainui.compose.secondary.vocabulary

import java.util.Collections

const val WordLimit = 20
private const val MaxWords = 4096

private fun String.withinWordLimit(): Boolean = length <= WordLimit
private fun String.hasWordControl(): Boolean = any(Char::isISOControl)
private fun String.isValidWordDraft(): Boolean = withinWordLimit() && !hasWordControl()

/** A seeded Edit draft may be over-limit or contain controls; only a non-worsening correction is accepted. */
private fun String.acceptsAsCorrection(next: String): Boolean {
    if (next.isValidWordDraft()) return true
    if (isValidWordDraft()) return false
    if (next.length > length) return false
    val controls = count(Char::isISOControl)
    val nextControls = next.count(Char::isISOControl)
    return nextControls <= controls && (next.length < length || nextControls < controls)
}

/** A complete, admitted dictionary. Visibility limits selection, never duplicate detection. */
data class VocabularyWord(
    val id: String,
    val phrase: String,
    val visible: Boolean = true,
    val enabled: Boolean = true,
) {
    init {
        require(id.length in 1..256 && id.isNotBlank() && id.none(Char::isISOControl))
        require(phrase.length in 1..512 && phrase.isNotBlank())
    }
}

private fun List<VocabularyWord>.snapshot(): List<VocabularyWord> {
    require(size <= MaxWords)
    val copy = toList()
    require(copy.map { it.id }.toSet().size == copy.size)
    return Collections.unmodifiableList(copy)
}

private fun Set<String>.frozen(): Set<String> = Collections.unmodifiableSet(toSet())

enum class VocabularyPanel { None, Add, Edit, Menu, DeleteSelected, Clear }

enum class VocabularyNotice(val label: String) {
    Duplicate("词条已存在 / Word already exists"),
    Added("已添加词条 / Word added"),
    Edited("已编辑词条 / Word updated"),
    Enabled("已启用词条 / Word enabled"),
    Disabled("已停用词条 / Word disabled"),
    Deleted("已删除词条 / Words deleted"),
    Restored("Deletion undone"), Shared("Selection shared"), Synced("Keyboard synced"),
    Unavailable("Action unavailable"), Uncertain("Result unknown. Reload vocabulary"),
}

class VocabularyToast internal constructor(val notice: VocabularyNotice)

sealed interface VocabularyAction {
    data object Add : VocabularyAction
    data class EditWord(val word: VocabularyWord) : VocabularyAction
    data class Edit(val text: String) : VocabularyAction
    data object Submit : VocabularyAction
    data object Menu : VocabularyAction
    data object Select : VocabularyAction
    data class Toggle(val id: String) : VocabularyAction
    data class ToggleEnabled(val id: String, val enabled: Boolean) : VocabularyAction
    data class Sweep(val from: String, val to: String, val check: Boolean) : VocabularyAction
    data object SelectAll : VocabularyAction
    data object Share : VocabularyAction
    data object Sync : VocabularyAction
    data object Delete : VocabularyAction
    data object Clear : VocabularyAction
    data object Confirm : VocabularyAction
    data object Cancel : VocabularyAction
    data object Undo : VocabularyAction
}

/** The adapter must return the very same request, not a reconstruction from its fields. */
sealed class VocabularyEffect {
    class Add internal constructor(val phrase: String) : VocabularyEffect()
    class Update internal constructor(val id: String, val phrase: String) : VocabularyEffect()
    class SetEnabled internal constructor(val id: String, val enabled: Boolean) : VocabularyEffect()
    class Share internal constructor(val ids: Set<String>) : VocabularyEffect()
    class Sync internal constructor(val ids: Set<String>) : VocabularyEffect()
    class Delete internal constructor(val ids: Set<String>) : VocabularyEffect()
    class Undo internal constructor(val deletion: VocabularyRemoval) : VocabularyEffect()
}

sealed interface VocabularyResult {
    data class Added(val word: VocabularyWord) : VocabularyResult
    data object Duplicate : VocabularyResult
    /** Authoritative acknowledgement of the entire bound operation; never for partial writes. */
    data object Applied : VocabularyResult
    data object RejectedBeforeDispatch : VocabularyResult
    data object Unknown : VocabularyResult
}

sealed interface VocabularyEvent {
    class Input internal constructor(internal val origin: VocabularySecondaryState, val action: VocabularyAction) : VocabularyEvent
    class Reply(val request: VocabularyEffect, val result: VocabularyResult) : VocabularyEvent
    class Expire(val toast: VocabularyToast) : VocabularyEvent
    class Settled(val removal: VocabularyRemoval) : VocabularyEvent
}

class VocabularyRemoval internal constructor(
    val before: List<VocabularyWord>,
    val request: VocabularyEffect.Delete,
) {
    val departing = Collections.unmodifiableMap(before.filter { it.visible && it.id in request.ids }
        .mapIndexed { index, word -> word.id to index }.toMap())
}

data class VocabularyStep(val state: VocabularySecondaryState, val effect: VocabularyEffect? = null)

private data class Frame(
    val words: List<VocabularyWord>,
    val panel: VocabularyPanel = VocabularyPanel.None,
    val draft: String = "",
    val editing: VocabularyWord? = null,
    val duplicate: Boolean = false,
    val selecting: Boolean = false,
    val selected: Set<String> = emptySet(),
    val pending: VocabularyEffect? = null,
    val removal: VocabularyRemoval? = null,
    val undo: VocabularyRemoval? = null,
    val toast: VocabularyToast? = null,
    val uncertain: Boolean = false,
    val scope: Any = Any(),
)

/** Replace with a fresh instance on route/filter changes or authoritative reload. Never restore pending work. */
class VocabularySecondaryState private constructor(
    private val frame: Frame,
    private val supportsUndo: Boolean,
) {
    companion object {
        fun open(words: List<VocabularyWord>, total: Int, supportsUndo: Boolean = false): VocabularySecondaryState {
            require(total == words.size) // Never treat a bounded preview as the full dictionary.
            return VocabularySecondaryState(Frame(words.snapshot()), supportsUndo)
        }
    }

    val words get() = frame.words
    val panel get() = frame.panel
    val selecting get() = frame.selecting
    val selected get() = frame.selected
    val draft get() = frame.draft
    val duplicate get() = frame.duplicate
    val pending get() = frame.pending
    val removal get() = frame.removal
    val toast get() = frame.toast
    val canUndo get() = supportsUndo && frame.undo != null && !locked
    val uncertain get() = frame.uncertain
    internal val scope get() = frame.scope
    val visible = words.filter { it.visible }.let { Collections.unmodifiableList(it) }
    val locked get() = pending != null || removal != null || uncertain
    val atCapacity get() = words.size >= MaxWords
    val canSubmit get() = (panel == VocabularyPanel.Add || panel == VocabularyPanel.Edit) &&
        !locked && draft.isNotBlank() && draft.isValidWordDraft() && !duplicate &&
        (panel == VocabularyPanel.Edit || !atCapacity)
    val allSelected get() = visible.isNotEmpty() && selected.size == visible.size

    fun input(action: VocabularyAction) = VocabularyEvent.Input(this, action)

    private fun stay() = VocabularyStep(this)
    private fun next(value: Frame, effect: VocabularyEffect? = null): VocabularyStep {
        val reset = value.panel != panel || value.selecting != selecting || value.pending !== pending || value.removal !== removal
        return VocabularyStep(VocabularySecondaryState(if (reset) value.copy(scope = Any()) else value, supportsUndo), effect)
    }

    private fun send(effect: VocabularyEffect) = next(frame.copy(pending = effect, toast = null, undo = null), effect)
    private fun idle() = Frame(words)
    private fun notice(kind: VocabularyNotice) = VocabularyToast(kind)

    fun reduce(event: VocabularyEvent): VocabularyStep = when (event) {
        is VocabularyEvent.Input -> if (locked || event.origin.scope !== scope ||
            (event.origin !== this && event.action !is VocabularyAction.Sweep && event.action !is VocabularyAction.Edit)
        ) stay() else act(event.action)
        is VocabularyEvent.Reply -> if (event.request !== pending) stay() else complete(event.request, event.result)
        is VocabularyEvent.Expire -> if (event.toast !== toast) stay() else next(frame.copy(toast = null, undo = null))
        is VocabularyEvent.Settled -> if (event.removal !== removal) stay() else next(frame.copy(
            removal = null, undo = event.removal.takeIf { supportsUndo }, toast = notice(VocabularyNotice.Deleted),
        ))
    }

    private fun act(action: VocabularyAction): VocabularyStep {
        if (action == VocabularyAction.Cancel) return when (panel) {
            VocabularyPanel.DeleteSelected -> next(frame.copy(panel = VocabularyPanel.None, toast = null))
            VocabularyPanel.None -> if (selecting) next(idle()) else stay()
            else -> next(idle())
        }
        return when (panel) {
            VocabularyPanel.Edit -> when (action) {
                is VocabularyAction.Edit -> {
                    val text = action.text
                    if (text == draft || !draft.acceptsAsCorrection(text)) return stay()
                    val normalized = text.trim().lowercase()
                    val editingId = frame.editing?.id
                    val exists = normalized.isNotEmpty() && words.any {
                        it.id != editingId && it.phrase.trim().lowercase() == normalized
                    }
                    next(frame.copy(draft = text, duplicate = exists,
                        toast = if (exists) notice(VocabularyNotice.Duplicate) else null))
                }
                VocabularyAction.Submit -> if (canSubmit) {
                    send(VocabularyEffect.Update(requireNotNull(frame.editing).id, draft.trim()))
                } else stay()
                else -> stay()
            }
            VocabularyPanel.Add -> when (action) {
                is VocabularyAction.Edit -> {
                    val text = action.text
                    if (text == draft || !text.isValidWordDraft()) return stay()
                    val normalized = text.trim().lowercase()
                    // An authoritative duplicate may not be present in the local snapshot.
                    // Keep the rejection (and the current toast lifetime) for equivalent edits.
                    if (duplicate && normalized == draft.trim().lowercase()) {
                        return next(frame.copy(draft = text))
                    }
                    val exists = normalized.isNotEmpty() && words.any { it.phrase.trim().lowercase() == normalized }
                    next(frame.copy(draft = text, duplicate = exists,
                        toast = if (exists) notice(VocabularyNotice.Duplicate) else null))
                }
                VocabularyAction.Submit -> if (canSubmit) send(VocabularyEffect.Add(draft.trim())) else stay()
                else -> stay()
            }
            VocabularyPanel.Menu -> when {
                action == VocabularyAction.Select && visible.isNotEmpty() -> next(idle().copy(selecting = true))
                action == VocabularyAction.Sync && words.isNotEmpty() -> send(VocabularyEffect.Sync(words.map { it.id }.toSet().frozen()))
                action == VocabularyAction.Clear && words.isNotEmpty() -> next(idle().copy(panel = VocabularyPanel.Clear))
                else -> stay()
            }
            VocabularyPanel.Clear, VocabularyPanel.DeleteSelected -> {
                if (action != VocabularyAction.Confirm) return stay()
                val ids = if (panel == VocabularyPanel.Clear) words.map { it.id }.toSet() else selected
                if (ids.isEmpty()) stay() else send(VocabularyEffect.Delete(ids.frozen()))
            }
            VocabularyPanel.None -> if (selecting) select(action) else when (action) {
                VocabularyAction.Add -> next(idle().copy(panel = VocabularyPanel.Add))
                is VocabularyAction.EditWord -> words.firstOrNull { it.id == action.word.id }?.let { word ->
                    val normalized = word.phrase.trim().lowercase()
                    val duplicate = normalized.isNotEmpty() && words.any {
                        it.id != word.id && it.phrase.trim().lowercase() == normalized
                    }
                    next(idle().copy(panel = VocabularyPanel.Edit, draft = word.phrase, editing = word,
                        duplicate = duplicate))
                } ?: stay()
                is VocabularyAction.ToggleEnabled -> if (words.any { it.id == action.id }) {
                    send(VocabularyEffect.SetEnabled(action.id, action.enabled))
                } else stay()
                VocabularyAction.Menu -> next(idle().copy(panel = VocabularyPanel.Menu))
                VocabularyAction.Undo -> frame.undo?.let { send(VocabularyEffect.Undo(it)) } ?: stay()
                else -> stay()
            }
        }
    }

    private fun select(action: VocabularyAction): VocabularyStep {
        val ids = visible.map { it.id }
        val updated = when (action) {
            VocabularyAction.SelectAll -> if (allSelected) emptySet() else ids.toSet()
            is VocabularyAction.Toggle -> {
                if (action.id.length > 256 || action.id !in ids) return stay()
                if (action.id in selected) selected - action.id else selected + action.id
            }
            is VocabularyAction.Sweep -> {
                if (action.from.length > 256 || action.to.length > 256) return stay()
                val a = ids.indexOf(action.from)
                val b = ids.indexOf(action.to)
                if (a < 0 || b < 0) return stay()
                val range = ids.subList(minOf(a, b), maxOf(a, b) + 1).toSet()
                if (action.check) selected + range else selected - range
            }
            VocabularyAction.Share -> return if (selected.isEmpty()) stay() else send(VocabularyEffect.Share(selected))
            VocabularyAction.Delete -> return if (selected.isEmpty()) stay() else next(frame.copy(panel = VocabularyPanel.DeleteSelected))
            else -> return stay()
        }
        return next(frame.copy(selected = updated.frozen()))
    }

    private fun complete(request: VocabularyEffect, result: VocabularyResult): VocabularyStep {
        val ready = frame.copy(pending = null)
        return when {
            request is VocabularyEffect.Undo && result == VocabularyResult.RejectedBeforeDispatch ->
                next(ready.copy(undo = request.deletion, toast = notice(VocabularyNotice.Deleted)))
            result == VocabularyResult.RejectedBeforeDispatch -> next(ready.copy(toast = notice(VocabularyNotice.Unavailable)))
            request is VocabularyEffect.Add && result == VocabularyResult.Duplicate ->
                next(ready.copy(duplicate = true, toast = notice(VocabularyNotice.Duplicate)))
            request is VocabularyEffect.Add && result is VocabularyResult.Added &&
                result.word.phrase == request.phrase && words.none { it.id == result.word.id } ->
                next(Frame((listOf(result.word) + words).snapshot(), toast = notice(VocabularyNotice.Added)))
            request is VocabularyEffect.Update && result == VocabularyResult.Applied -> next(Frame(
                words.map { if (it.id == request.id) it.copy(phrase = request.phrase) else it }.snapshot(),
                toast = notice(VocabularyNotice.Edited),
            ))
            request is VocabularyEffect.SetEnabled && result == VocabularyResult.Applied -> next(Frame(
                words.map { if (it.id == request.id) it.copy(enabled = request.enabled) else it }.snapshot(),
                toast = notice(if (request.enabled) VocabularyNotice.Enabled else VocabularyNotice.Disabled),
            ))
            request is VocabularyEffect.Delete && result == VocabularyResult.Applied -> next(Frame(
                words.filterNot { it.id in request.ids }.snapshot(), removal = VocabularyRemoval(words, request),
            ))
            request is VocabularyEffect.Undo && result == VocabularyResult.Applied ->
                next(Frame(request.deletion.before, toast = notice(VocabularyNotice.Restored)))
            request is VocabularyEffect.Share && result == VocabularyResult.Applied -> next(idle().copy(toast = notice(VocabularyNotice.Shared)))
            request is VocabularyEffect.Sync && result == VocabularyResult.Applied -> next(idle().copy(toast = notice(VocabularyNotice.Synced)))
            else -> next(ready.copy(uncertain = true, toast = notice(VocabularyNotice.Uncertain)))
        }
    }
}
