package com.openless.app.mainui.compose.bridge

import com.openless.app.mainui.screens.NativeMainCapabilities
import com.openless.app.mainui.screens.NativeVocabulary

/** Immutable presentation state. It contains no Android, JSON, JNI, or Rust values. */
data class Issue14UiState(
    val lifecycle: LifecycleState = LifecycleState.STOPPED,
    val connection: ConnectionState = ConnectionState.IDLE,
    val capabilities: NativeMainCapabilities? = null,
    val vocabulary: List<NativeVocabulary> = emptyList(),
    val vocabularyTotal: Int = 0,
    val vocabularyLoading: Boolean = false,
    val mutation: MutationState = MutationState.IDLE,
    val uncertainMutation: Boolean = false,
    val error: Issue14UiError? = null,
    val route: String = "overview",
    val section: String = "my-styles",
    val scrollPositions: Map<String, Int> = emptyMap(),
    val backStack: List<String> = emptyList(),
)

enum class LifecycleState { STOPPED, STARTED, DISPOSED }

enum class ConnectionState { IDLE, CONNECTING, READY, FAILED }

enum class MutationState { IDLE, IN_FLIGHT }

/** UI actions are typed and contain no command names or wire payloads. */
sealed interface Issue14UiIntent {
    data object RetryStartup : Issue14UiIntent
    data object RefreshVocabulary : Issue14UiIntent
    data class SetVocabularyEnabled(val id: String, val enabled: Boolean) : Issue14UiIntent
    data class Navigate(val route: String, val section: String = "my-styles") : Issue14UiIntent
    data class Restore(val value: Issue14Restoration) : Issue14UiIntent
    data object DismissError : Issue14UiIntent
}

/** One-shot output. Effects are never mirrored into Issue14UiState. */
sealed interface Issue14UiEffect {
    data class ShowMessage(val message: String) : Issue14UiEffect
    data class Navigate(val route: String, val section: String) : Issue14UiEffect
}

data class Issue14Restoration(
    val route: String,
    val section: String,
    val scrollPositions: Map<String, Int>,
    val backStack: List<String>,
    val uncertainMutation: Boolean,
)

sealed interface Issue14UiError {
    data object NativeUnavailable : Issue14UiError
    data class ContractViolation(val detail: String) : Issue14UiError
    data class ExecutorRejected(val detail: String) : Issue14UiError
    data class OperationFailed(val detail: String) : Issue14UiError
    data object MutationUncertain : Issue14UiError
}

fun interface Issue14StateSink {
    fun onStateChanged(state: Issue14UiState)
}

fun interface Issue14EffectSink {
    fun onEffect(effect: Issue14UiEffect)
}
