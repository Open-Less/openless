package com.openless.app.mainui.compose.screens.settings

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.screens.NativeSettingsSnapshot

/** Product-level theme values; wire strings stay at the typed adapter boundary. */
enum class SettingsThemeMode(val wireValue: String, val label: String) {
    SYSTEM("system", "System"),
    LIGHT("light", "Light"),
    DARK("dark", "Dark");

    companion object {
        fun fromWire(value: String): SettingsThemeMode? =
            values().firstOrNull { it.wireValue == value }
    }
}

@Immutable
data class SettingsSnapshot(
    val theme: SettingsThemeMode,
    val retentionDays: Int,
    val debugAudio: Boolean,
    val revision: Long,
) {
    init {
        require(retentionDays >= 0) { "Retention days must be non-negative" }
        require(revision >= 0) { "Settings revision must be non-negative" }
    }
}

/**
 * Converts the existing native DTO without exposing JSON or a gateway to the
 * feature UI. Unknown theme values fail closed instead of being rendered as a
 * guessed theme.
 */
fun NativeSettingsSnapshot.toSettingsSnapshotOrNull(): SettingsSnapshot? = runCatching {
    SettingsThemeMode.fromWire(preferences.theme)?.let { theme ->
        SettingsSnapshot(theme, preferences.retentionDays, preferences.debugAudio, revision)
    }
}.getOrNull()

@Immutable
data class SettingsDraft(
    val baseRevision: Long,
    val theme: SettingsThemeMode,
    val retentionDaysText: String,
    val debugAudio: Boolean,
) {
    init {
        require(baseRevision >= 0) { "Draft revision must be non-negative" }
    }

    fun retentionDaysOrNull(): Int? = retentionDaysText.toIntOrNull()?.takeIf { it >= 0 }

    fun validationMessage(): String? = when {
        retentionDaysText.isBlank() -> "Retention days are required."
        retentionDaysOrNull() == null -> "Retention days must be a non-negative integer."
        else -> null
    }

    fun boundedRetentionText(value: String): String =
        value.take(MAX_RETENTION_INPUT_LENGTH)

    companion object {
        const val MAX_RETENTION_INPUT_LENGTH = 10

        fun from(snapshot: SettingsSnapshot): SettingsDraft = SettingsDraft(
            baseRevision = snapshot.revision,
            theme = snapshot.theme,
            retentionDaysText = snapshot.retentionDays.toString(),
            debugAudio = snapshot.debugAudio,
        )
    }
}

@Immutable
data class SettingsEdits(
    val theme: SettingsThemeMode? = null,
    val retentionDays: Int? = null,
    val debugAudio: Boolean? = null,
) {
    val isEmpty: Boolean
        get() = theme == null && retentionDays == null && debugAudio == null

    companion object {
        fun between(snapshot: SettingsSnapshot, draft: SettingsDraft): SettingsEdits? {
            if (draft.baseRevision != snapshot.revision) return null
            val days = draft.retentionDaysOrNull() ?: return null
            return SettingsEdits(
                theme = draft.theme.takeIf { it != snapshot.theme },
                retentionDays = days.takeIf { it != snapshot.retentionDays },
                debugAudio = draft.debugAudio.takeIf { it != snapshot.debugAudio },
            )
        }
    }
}

@Immutable
data class SettingsSaveRequest(
    val expectedRevision: Long,
    val edits: SettingsEdits,
) {
    init {
        require(expectedRevision >= 0) { "Expected revision must be non-negative" }
        require(!edits.isEmpty) { "At least one settings edit is required" }
    }
}

sealed interface SettingsLoadState {
    data object Loading : SettingsLoadState

    @Immutable
    data class Ready(val snapshot: SettingsSnapshot) : SettingsLoadState

    @Immutable
    data class Error(val message: String) : SettingsLoadState

    @Immutable
    data class Unavailable(val reason: String) : SettingsLoadState
}

sealed interface SettingsFeedback {
    data object Idle : SettingsFeedback
    data object Saving : SettingsFeedback
    data class Saved(val revision: Long) : SettingsFeedback
    data class Failed(val message: String) : SettingsFeedback
    data class RevisionConflict(val expectedRevision: Long, val actualRevision: Long? = null) : SettingsFeedback
    data class Unavailable(val reason: String) : SettingsFeedback
    data class ValidationError(val message: String) : SettingsFeedback
    data object NoChanges : SettingsFeedback
    data class Uncertain(val message: String) : SettingsFeedback
}

@Immutable
data class SettingsUiState(
    val load: SettingsLoadState = SettingsLoadState.Loading,
    val draft: SettingsDraft? = null,
    val feedback: SettingsFeedback = SettingsFeedback.Idle,
) {
    val snapshot: SettingsSnapshot?
        get() = (load as? SettingsLoadState.Ready)?.snapshot

    val canEdit: Boolean
        get() = load is SettingsLoadState.Ready &&
            feedback !is SettingsFeedback.Saving &&
            feedback !is SettingsFeedback.Uncertain &&
            feedback !is SettingsFeedback.Unavailable

    fun saveRequest(): SettingsSaveRequest? {
        val current = (load as? SettingsLoadState.Ready)?.snapshot ?: return null
        val currentDraft = draft ?: return null
        if (!canEdit) return null
        val edits = SettingsEdits.between(current, currentDraft) ?: return null
        if (edits.isEmpty) return null
        return SettingsSaveRequest(current.revision, edits)
    }

    fun saveRestoration(): SettingsRestoration = SettingsRestoration(draft)

    companion object {
        fun ready(snapshot: SettingsSnapshot): SettingsUiState = SettingsUiState(
            load = SettingsLoadState.Ready(snapshot),
            draft = SettingsDraft.from(snapshot),
        )
    }
}

@Immutable
data class SettingsRestoration(val draft: SettingsDraft?)

sealed interface SettingsIntent {
    data class SetTheme(val theme: SettingsThemeMode) : SettingsIntent
    data class SetRetentionDaysText(val value: String) : SettingsIntent
    data class SetDebugAudio(val enabled: Boolean) : SettingsIntent
    data object Save : SettingsIntent
    data object RetryLoad : SettingsIntent
    data object DismissFeedback : SettingsIntent
    data class Restore(val value: SettingsRestoration) : SettingsIntent
}

sealed interface SettingsEffect {
    data object Load : SettingsEffect
    data class Save(val request: SettingsSaveRequest) : SettingsEffect
}

@Immutable
data class SettingsReduction(
    val state: SettingsUiState,
    val effect: SettingsEffect? = null,
)

sealed interface SettingsLoadOutcome {
    @Immutable
    data class Success(val snapshot: SettingsSnapshot) : SettingsLoadOutcome

    @Immutable
    data class Failure(val message: String) : SettingsLoadOutcome

    @Immutable
    data class Unavailable(val reason: String) : SettingsLoadOutcome
}

sealed interface SettingsSaveFailure {
    @Immutable
    data class Error(val message: String) : SettingsSaveFailure

    @Immutable
    data class RevisionConflict(val expectedRevision: Long, val actualRevision: Long? = null) : SettingsSaveFailure

    @Immutable
    data class Unavailable(val reason: String) : SettingsSaveFailure

    @Immutable
    data class Uncertain(val message: String) : SettingsSaveFailure
}

sealed interface SettingsSaveOutcome {
    @Immutable
    data class Success(val snapshot: SettingsSnapshot) : SettingsSaveOutcome

    @Immutable
    data class Failure(val failure: SettingsSaveFailure) : SettingsSaveOutcome
}

fun reduceSettings(state: SettingsUiState, intent: SettingsIntent): SettingsReduction = when (intent) {
    is SettingsIntent.SetTheme -> editSettings(state) { copy(theme = intent.theme) }
    is SettingsIntent.SetRetentionDaysText -> editSettings(state) {
        copy(retentionDaysText = boundedRetentionText(intent.value))
    }
    is SettingsIntent.SetDebugAudio -> editSettings(state) { copy(debugAudio = intent.enabled) }
    SettingsIntent.Save -> beginSettingsSave(state)
    SettingsIntent.RetryLoad -> SettingsReduction(
        state.copy(load = SettingsLoadState.Loading, feedback = SettingsFeedback.Idle),
        SettingsEffect.Load,
    )
    SettingsIntent.DismissFeedback -> if (
        state.feedback is SettingsFeedback.Saving || state.feedback is SettingsFeedback.Uncertain
    ) {
        SettingsReduction(state)
    } else {
        SettingsReduction(state.copy(feedback = SettingsFeedback.Idle))
    }
    is SettingsIntent.Restore -> SettingsReduction(
        state.copy(draft = intent.value.draft, feedback = SettingsFeedback.Idle),
    )
}

private fun editSettings(
    state: SettingsUiState,
    update: SettingsDraft.() -> SettingsDraft,
): SettingsReduction {
    if (!state.canEdit) return SettingsReduction(state)
    val draft = state.draft ?: return SettingsReduction(state)
    return SettingsReduction(state.copy(draft = draft.update(), feedback = SettingsFeedback.Idle))
}

private fun beginSettingsSave(state: SettingsUiState): SettingsReduction {
    val current = (state.load as? SettingsLoadState.Ready)?.snapshot
    val draft = state.draft
    if (current == null || draft == null || !state.canEdit) return SettingsReduction(state)

    if (draft.baseRevision != current.revision) {
        return SettingsReduction(
            state.copy(feedback = SettingsFeedback.RevisionConflict(draft.baseRevision, current.revision)),
        )
    }
    draft.validationMessage()?.let { message ->
        return SettingsReduction(state.copy(feedback = SettingsFeedback.ValidationError(message)))
    }
    val edits = SettingsEdits.between(current, draft) ?: return SettingsReduction(state)
    if (edits.isEmpty) return SettingsReduction(state.copy(feedback = SettingsFeedback.NoChanges))

    val request = SettingsSaveRequest(current.revision, edits)
    return SettingsReduction(
        state.copy(feedback = SettingsFeedback.Saving),
        SettingsEffect.Save(request),
    )
}

fun applySettingsLoadOutcome(
    state: SettingsUiState,
    outcome: SettingsLoadOutcome,
): SettingsUiState = when (outcome) {
    is SettingsLoadOutcome.Success -> {
        val oldSnapshot = (state.load as? SettingsLoadState.Ready)?.snapshot
        val oldDraft = state.draft
        val hadUnsavedDraft = oldSnapshot != null && oldDraft != null &&
            oldDraft.baseRevision == oldSnapshot.revision &&
            oldDraft != SettingsDraft.from(oldSnapshot)
        val restoredDraft = oldDraft?.takeIf { it.baseRevision == outcome.snapshot.revision }
        val conflict = oldDraft != null && restoredDraft == null &&
            (hadUnsavedDraft || oldSnapshot == null)
        SettingsUiState(
            load = SettingsLoadState.Ready(outcome.snapshot),
            draft = restoredDraft ?: SettingsDraft.from(outcome.snapshot),
            feedback = if (conflict) {
                SettingsFeedback.RevisionConflict(
                    expectedRevision = checkNotNull(oldDraft).baseRevision,
                    actualRevision = outcome.snapshot.revision,
                )
            } else {
                SettingsFeedback.Idle
            },
        )
    }
    is SettingsLoadOutcome.Failure -> state.copy(
        load = SettingsLoadState.Error(outcome.message),
        feedback = SettingsFeedback.Idle,
    )
    is SettingsLoadOutcome.Unavailable -> state.copy(
        load = SettingsLoadState.Unavailable(outcome.reason),
        feedback = SettingsFeedback.Unavailable(outcome.reason),
    )
}

fun applySettingsSaveOutcome(
    state: SettingsUiState,
    outcome: SettingsSaveOutcome,
): SettingsUiState = when (outcome) {
    is SettingsSaveOutcome.Success -> {
        val current = (state.load as? SettingsLoadState.Ready)?.snapshot
        val pendingEdits = current?.let { snapshot ->
            state.draft?.let { draft -> SettingsEdits.between(snapshot, draft) }
        }
        val verified = current != null &&
            pendingEdits != null &&
            !pendingEdits.isEmpty &&
            outcome.snapshot.revision > current.revision &&
            outcome.snapshot.reflects(pendingEdits)
        if (!verified) {
            state.copy(
                feedback = SettingsFeedback.Uncertain(
                    "Save response did not reflect the requested settings; reload before retrying.",
                ),
            )
        } else {
            SettingsUiState(
                load = SettingsLoadState.Ready(outcome.snapshot),
                draft = SettingsDraft.from(outcome.snapshot),
                feedback = SettingsFeedback.Saved(outcome.snapshot.revision),
            )
        }
    }
    is SettingsSaveOutcome.Failure -> state.copy(
        feedback = when (val failure = outcome.failure) {
            is SettingsSaveFailure.Error -> SettingsFeedback.Failed(failure.message)
            is SettingsSaveFailure.RevisionConflict -> SettingsFeedback.RevisionConflict(
                failure.expectedRevision,
                failure.actualRevision,
            )
            is SettingsSaveFailure.Unavailable -> SettingsFeedback.Unavailable(failure.reason)
            is SettingsSaveFailure.Uncertain -> SettingsFeedback.Uncertain(failure.message)
        },
    )
}

private fun SettingsSnapshot.reflects(edits: SettingsEdits): Boolean =
    (edits.theme == null || theme == edits.theme) &&
        (edits.retentionDays == null || retentionDays == edits.retentionDays) &&
        (edits.debugAudio == null || debugAudio == edits.debugAudio)
