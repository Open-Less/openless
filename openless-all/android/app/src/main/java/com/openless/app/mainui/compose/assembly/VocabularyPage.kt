package com.openless.app.mainui.compose.assembly

import androidx.activity.findViewTreeOnBackPressedDispatcherOwner
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import com.openless.app.mainui.compose.bridge.*
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.host.ComposeHostState

import com.openless.app.mainui.compose.secondary.vocabulary.*
import com.openless.app.mainui.core.NativeUiGatewayOwner
import kotlinx.coroutines.CancellationException

internal enum class WordEntry { Add, Menu, Selection, Gallery }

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
    val ready = bridge.lifecycle == LifecycleState.STARTED && bridge.connection == ConnectionState.READY &&
        bridge.mutation == MutationState.IDLE && !bridge.uncertainMutation && "list_vocab" in commands
    if (!ready || gateway == null || lifecycle == null) {
        ChildPage(onBack = close) {
            Feedback("Vocabulary is not ready. Return to the list to reconnect or reload.")
            OpenLessSemanticButton(label = "Return to list", onClick = close)
        }
        return
    }
    var reload by remember { mutableIntStateOf(0) }
    var mode by rememberSaveable { mutableStateOf(entry) }
    val filter = rememberSaveable { host.vocabularyFilter }
    key(gateway, commands, reload) {
        var port by remember { mutableStateOf<VocabularyPort?>(null) }
        var page by remember { mutableStateOf<VocabularySecondaryState?>(null) }
        var failure by remember { mutableStateOf<String?>(null) }
        DisposableEffect(lifecycle) {
            val owner = VocabularyPort(gateway, commands, lifecycle)
            port = owner
            onDispose { owner.close() }
        }
        val active = port
        LaunchedEffect(active) {
            if (active == null) return@LaunchedEffect
            try {
                page = active.load(filter).enter(mode)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                failure = "Cannot load a complete dictionary. No changes made."
            }
        }
        fun accept(event: VocabularyEvent) {
            val current = page ?: return
            if (event is VocabularyEvent.Input) failure = null
            val next = current.reduce(event).state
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
            if (active == null || pending == null) return@LaunchedEffect
            val result = active.perform(pending)
            accept(VocabularyEvent.Reply(pending, result))
            if (result == VocabularyResult.RejectedBeforeDispatch) {
                failure = "This action is unavailable. No changes made."
            } else {
                refresh()
            }
        }
        // VocabularySecondary already owns Cancel for panels and selection. Never stack a second callback.
        val ownsCancel = current != null && !current.locked &&
            (current.panel != VocabularyPanel.None || current.selecting)
        ChildPage(onBack = if (ownsCancel) null else close) {
            if (current?.uncertain == true || (current == null && failure != null)) {
                Feedback(if (current == null) failure.orEmpty() else "Result unknown. Reload before making changes.")
                OpenLessSemanticButton(label = "Reload", onClick = { reload++ })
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
