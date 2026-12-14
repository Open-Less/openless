package com.openless.app.mainui.compose.assembly

import androidx.activity.findViewTreeOnBackPressedDispatcherOwner
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import com.openless.app.mainui.compose.bridge.*
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.host.ComposeHostState

import com.openless.app.mainui.compose.secondary.vocabulary.*
import com.openless.app.mainui.core.NativeUiGatewayOwner
import kotlinx.coroutines.CancellationException

internal enum class WordEntry { Add, Menu, Selection, Gallery }

internal enum class DictionaryLoadFailure(val message: String, val retryable: Boolean) {
    Rejected("The dictionary is invalid or too large to open. Use Back to return to the list.", false),
    Unavailable("Cannot load a complete dictionary.", true),
}

internal fun dictionaryLoadFailure(error: Exception): DictionaryLoadFailure = when (error) {
    is CancellationException -> throw error
    is DictionaryRejected -> DictionaryLoadFailure.Rejected
    else -> DictionaryLoadFailure.Unavailable
}

internal class VocabularyWriteNotice(restored: Boolean = false) {
    private var writing = false
    var interrupted by mutableStateOf(restored)
        private set

    fun begin(request: VocabularyEffect) {
        writing = request is VocabularyEffect.Add || request is VocabularyEffect.Delete
    }

    fun settle(state: VocabularySecondaryState) {
        writing = false
        interrupted = state.uncertain
    }

    fun stop() {
        if (writing) interrupted = true
        writing = false
    }

    companion object {
        // Android may snapshot before STOP. Restore a warning, never a running request.
        val saver = Saver<VocabularyWriteNotice, Boolean>(
            save = { it.writing || it.interrupted },
            restore = { VocabularyWriteNotice(it) },
        )
    }
}

internal fun vocabularyBack(state: VocabularySecondaryState?, close: () -> Unit): (() -> Unit)? = when {
    state?.pending != null -> ({ Unit }) // null delegates to the Activity; consume until settlement.
    state != null && !state.locked && (state.panel != VocabularyPanel.None || state.selecting) -> null
    else -> close
}

internal fun VocabularySecondaryState.enter(entry: WordEntry): VocabularySecondaryState {
    fun VocabularySecondaryState.send(action: VocabularyAction) = reduce(input(action)).state
    return when (entry) {
        WordEntry.Add -> send(VocabularyAction.Add)
        WordEntry.Menu -> send(VocabularyAction.Menu)
        WordEntry.Selection -> send(VocabularyAction.Menu).send(VocabularyAction.Select)
        WordEntry.Gallery -> this
    }
}

@Composable
internal fun VocabularyPage(host: ComposeHostState, entry: WordEntry, refresh: () -> Unit, close: () -> Unit) {
    val view = LocalView.current
    val gateway = (view.context.applicationContext as? NativeUiGatewayOwner)?.nativeUiGateway
    val lifecycle = view.findViewTreeOnBackPressedDispatcherOwner()?.lifecycle
    val bridge = host.bridge
    val commands = bridge.capabilities?.commands.orEmpty()
    val notice = rememberSaveable(saver = VocabularyWriteNotice.saver) { VocabularyWriteNotice() }
    val ready = bridge.lifecycle == LifecycleState.STARTED && bridge.connection == ConnectionState.READY &&
        bridge.mutation == MutationState.IDLE && !bridge.uncertainMutation && "list_vocab" in commands
    if (!ready || gateway == null || lifecycle == null) {
        ChildPage(onBack = close) {
            if (notice.interrupted) Feedback("Write interrupted. Some changes may have been applied.")
            Feedback("Vocabulary is not ready. Return to the list to reconnect or reload.")
            OpenLessSemanticButton(label = "Return to list", onClick = close)
        }
        return
    }
    var reload by remember { mutableIntStateOf(0) }
    var mode by rememberSaveable { mutableStateOf(entry) }
    val filter = rememberSaveable { host.vocabularyFilter }
    key(gateway, commands, lifecycle, reload) {
        var port by remember { mutableStateOf<VocabularyPort?>(null) }
        var page by remember { mutableStateOf<VocabularySecondaryState?>(null) }
        var loadFailure by remember { mutableStateOf<DictionaryLoadFailure?>(null) }
        var failure by remember { mutableStateOf<String?>(null) }
        DisposableEffect(lifecycle) {
            fun release() {
                val old = port ?: return
                notice.stop()
                // Cancellation may resume a suspended call inline. Fence it before closing.
                port = null
                page = null
                loadFailure = null
                failure = null
                old.close()
            }
            val observer = LifecycleEventObserver { _, event ->
                when (event) {
                    Lifecycle.Event.ON_START -> if (port == null) {
                        port = VocabularyPort(gateway, commands, lifecycle, filter)
                    }
                    Lifecycle.Event.ON_STOP, Lifecycle.Event.ON_DESTROY -> release()
                    else -> Unit
                }
            }
            // Registration also catches up an already-started lifecycle.
            lifecycle.addObserver(observer)
            onDispose {
                lifecycle.removeObserver(observer)
                release()
            }
        }
        val active = port
        LaunchedEffect(active) {
            if (active == null || port !== active) return@LaunchedEffect
            try {
                val snapshot = active.load()
                if (port !== active) return@LaunchedEffect
                page = snapshot.enter(mode)
                if (notice.interrupted) {
                    failure = "Write interrupted. Changes may be partial. Dictionary reloaded; check before retrying."
                    notice.settle(snapshot)
                }
            } catch (error: Exception) {
                val reason = dictionaryLoadFailure(error)
                if (port === active) loadFailure = reason
            }
        }
        fun accept(event: VocabularyEvent) {
            if (active == null || port !== active) return
            val current = page ?: return
            if (event is VocabularyEvent.Input) failure = null
            val next = current.reduce(event).state
            if (event is VocabularyEvent.Reply && next.pending == null) notice.settle(next)
            page = next
            mode = when {
                next.selecting -> WordEntry.Selection
                next.panel == VocabularyPanel.Add -> WordEntry.Add
                next.panel == VocabularyPanel.Menu -> WordEntry.Menu
                else -> WordEntry.Gallery
            }
            if (event is VocabularyEvent.Input && event.action == VocabularyAction.Cancel &&
                next !== current && next.panel == VocabularyPanel.None && !next.selecting && !next.locked
            ) close()
        }
        val current = page
        val pending = current?.pending
        LaunchedEffect(active, pending) {
            if (active == null || pending == null || port !== active || page?.pending !== pending) return@LaunchedEffect
            notice.begin(pending)
            val result = active.perform(pending)
            if (port !== active || page?.pending !== pending) return@LaunchedEffect
            accept(VocabularyEvent.Reply(pending, result))
            if (result == VocabularyResult.RejectedBeforeDispatch) {
                failure = "This action is unavailable. No changes made."
            } else {
                refresh()
            }
        }
        ChildPage(onBack = vocabularyBack(current) { if (page?.pending == null) close() }) {
            if (current == null && notice.interrupted) Feedback("Write interrupted. Some changes may have been applied.")
            if (pending is VocabularyEffect.Delete) Feedback("Deleting words. Please wait…")
            val problem = loadFailure
            if (current?.uncertain == true || (current == null && problem != null)) {
                Feedback(if (current == null) checkNotNull(problem).message else "Result unknown. Changes may be partial. Reload before making changes.")
                if (current?.uncertain == true || problem?.retryable == true) {
                    OpenLessSemanticButton(label = "Reload", onClick = { reload++ })
                }
            } else if (current != null) {
                failure?.let { Feedback(it) }
                if (current.toast?.notice == VocabularyNotice.Deleted) Feedback("Native deletion cannot be undone.")
                Box(Modifier.weight(1f)) { VocabularySecondary(current, ::accept) }
            } else {
                Feedback("Loading vocabulary…")
            }
        }
    }
}
