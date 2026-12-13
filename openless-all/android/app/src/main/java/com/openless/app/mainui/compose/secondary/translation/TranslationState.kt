package com.openless.app.mainui.compose.secondary.translation

import androidx.compose.runtime.Immutable
import java.util.Collections

const val TRANSLATION_MAX_QUERY_LENGTH = 120
const val TRANSLATION_MAX_LANGUAGES = 100
const val TRANSLATION_MAX_TEXT_LENGTH = 120
const val TRANSLATION_SWIPE_DELETE_THRESHOLD_PX = 72f
const val TRANSLATION_MAX_SWIPE_OFFSET_PX = 160f

/** P12 geometry and transition promises owned by the translation secondary surface. */
object TranslationRouteContract {
    const val DOCK_IS_VISIBLE: Boolean = false
    const val SEARCH_CLEARANCE_DP: Int = 48
    const val USES_PORTAL_MENU: Boolean = true
    const val KEEPS_LIST_MOUNTED_DURING_REFLOW: Boolean = true
    const val AVOIDS_WHITE_FLASH_DURING_REFLOW: Boolean = true
}

@Immutable
data class TranslationLanguage(
    val id: String,
    val name: String,
    val nativeName: String = "",
) {
    init {
        require(id.isNotBlank()) { "Translation language identity is required" }
        require(name.isNotBlank()) { "Translation language name is required" }
    }
}

@Immutable
sealed interface TranslationSwipeState {
    data object Idle : TranslationSwipeState

    @Immutable
    data class Dragging(val languageId: String, val offsetPx: Float) : TranslationSwipeState {
        init {
            require(languageId.isNotBlank()) { "Swipe language identity is required" }
            require(offsetPx.isFinite()) { "Swipe offset must be finite" }
        }
    }

    @Immutable
    data class Open(val languageId: String) : TranslationSwipeState {
        init {
            require(languageId.isNotBlank()) { "Open swipe language identity is required" }
        }
    }
}

@Immutable
class TranslationState(
    languages: List<TranslationLanguage> = emptyList(),
    val defaultOutputLanguageId: String? = null,
    val query: String = "",
    val menuOpen: Boolean = false,
    val swipe: TranslationSwipeState = TranslationSwipeState.Idle,
    val pendingDeleteLanguageId: String? = null,
) {
    val languages: List<TranslationLanguage> = Collections.unmodifiableList(languages.toList())

    init {
        require(languages.size <= TRANSLATION_MAX_LANGUAGES) { "Too many translation languages" }
        require(languages.map(TranslationLanguage::id).distinct().size == languages.size) {
            "Translation language identities must be unique"
        }
        require(query.length <= TRANSLATION_MAX_QUERY_LENGTH) { "Translation query is too long" }
        require(defaultOutputLanguageId == null || languages.any { it.id == defaultOutputLanguageId }) {
            "Default output language must be present"
        }
        pendingDeleteLanguageId?.let {
            require(languages.any { language -> language.id == it }) {
                "Pending delete language must be present"
            }
        }
    }

    val visibleLanguages: List<TranslationLanguage>
        get() = languages.filter { language ->
            query.isBlank() || language.name.contains(query, ignoreCase = true) ||
                language.nativeName.contains(query, ignoreCase = true)
        }

    val emptyGuidanceVisible: Boolean get() = languages.isEmpty()
    val menuOptions: List<TranslationLanguage> get() = languages

    operator fun component1(): List<TranslationLanguage> = languages
    operator fun component2(): String? = defaultOutputLanguageId
    operator fun component3(): String = query
    operator fun component4(): Boolean = menuOpen
    operator fun component5(): TranslationSwipeState = swipe
    operator fun component6(): String? = pendingDeleteLanguageId

    fun copy(
        languages: List<TranslationLanguage> = this.languages,
        defaultOutputLanguageId: String? = this.defaultOutputLanguageId,
        query: String = this.query,
        menuOpen: Boolean = this.menuOpen,
        swipe: TranslationSwipeState = this.swipe,
        pendingDeleteLanguageId: String? = this.pendingDeleteLanguageId,
    ): TranslationState = TranslationState(
        languages = languages,
        defaultOutputLanguageId = defaultOutputLanguageId,
        query = query,
        menuOpen = menuOpen,
        swipe = swipe,
        pendingDeleteLanguageId = pendingDeleteLanguageId,
    )

    override fun equals(other: Any?): Boolean = other is TranslationState &&
        languages == other.languages &&
        defaultOutputLanguageId == other.defaultOutputLanguageId &&
        query == other.query &&
        menuOpen == other.menuOpen &&
        swipe == other.swipe &&
        pendingDeleteLanguageId == other.pendingDeleteLanguageId

    override fun hashCode(): Int {
        var result = languages.hashCode()
        result = 31 * result + (defaultOutputLanguageId?.hashCode() ?: 0)
        result = 31 * result + query.hashCode()
        result = 31 * result + menuOpen.hashCode()
        result = 31 * result + swipe.hashCode()
        result = 31 * result + (pendingDeleteLanguageId?.hashCode() ?: 0)
        return result
    }

    override fun toString(): String = "TranslationState(languages=$languages, " +
        "defaultOutputLanguageId=$defaultOutputLanguageId, query=$query, menuOpen=$menuOpen, " +
        "swipe=$swipe, pendingDeleteLanguageId=$pendingDeleteLanguageId)"

    companion object {
        fun initial(): TranslationState = TranslationState()
    }
}

sealed interface TranslationIntent {
    data class SearchChanged(val value: String) : TranslationIntent
    data object ToggleOutputMenu : TranslationIntent
    data class SelectDefaultOutput(val languageId: String) : TranslationIntent
    data class StartSwipe(val languageId: String) : TranslationIntent
    data class UpdateSwipe(val languageId: String, val deltaPx: Float) : TranslationIntent
    data class CommitSwipe(val languageId: String) : TranslationIntent
    data class CancelSwipe(val languageId: String) : TranslationIntent
    data class DeleteLanguage(val languageId: String) : TranslationIntent
    data class DeleteSucceeded(val languageId: String) : TranslationIntent
    data class DeleteFailed(val languageId: String, val message: String) : TranslationIntent
    data object RequestAddLanguage : TranslationIntent
    data class LanguageAdded(val language: TranslationLanguage) : TranslationIntent
}

sealed interface TranslationEffect {
    data class DeleteLanguage(val languageId: String) : TranslationEffect
    data object RequestAddLanguage : TranslationEffect
}

@Immutable
data class TranslationReduction(
    val state: TranslationState,
    val effect: TranslationEffect? = null,
)

fun reduceTranslation(
    state: TranslationState,
    intent: TranslationIntent,
): TranslationReduction = when (intent) {
    is TranslationIntent.SearchChanged -> TranslationReduction(
        state.copy(query = intent.value.take(TRANSLATION_MAX_QUERY_LENGTH)),
    )
    TranslationIntent.ToggleOutputMenu -> TranslationReduction(state.copy(menuOpen = !state.menuOpen))
    is TranslationIntent.SelectDefaultOutput -> if (state.languages.any { it.id == intent.languageId }) {
        TranslationReduction(state.copy(defaultOutputLanguageId = intent.languageId, menuOpen = false))
    } else {
        TranslationReduction(state)
    }
    is TranslationIntent.StartSwipe -> if (
        state.pendingDeleteLanguageId == null && state.languages.any { it.id == intent.languageId }
    ) {
        TranslationReduction(
            state.copy(swipe = TranslationSwipeState.Dragging(intent.languageId, 0f), menuOpen = false),
        )
    } else {
        TranslationReduction(state)
    }
    is TranslationIntent.UpdateSwipe -> {
        val active = state.swipe as? TranslationSwipeState.Dragging
        if (active == null || active.languageId != intent.languageId) {
            TranslationReduction(state)
        } else {
            val delta = intent.deltaPx.takeIf(Float::isFinite) ?: 0f
            val offset = (active.offsetPx + delta).coerceIn(-TRANSLATION_MAX_SWIPE_OFFSET_PX, 0f)
            TranslationReduction(state.copy(swipe = active.copy(offsetPx = offset)))
        }
    }
    is TranslationIntent.CommitSwipe -> {
        val active = state.swipe as? TranslationSwipeState.Dragging
        if (active == null || active.languageId != intent.languageId) {
            TranslationReduction(state)
        } else if (active.offsetPx <= -TRANSLATION_SWIPE_DELETE_THRESHOLD_PX) {
            TranslationReduction(state.copy(swipe = TranslationSwipeState.Open(intent.languageId)))
        } else {
            TranslationReduction(state.copy(swipe = TranslationSwipeState.Idle))
        }
    }
    is TranslationIntent.CancelSwipe -> if (state.swipeLanguageId() == intent.languageId) {
        TranslationReduction(state.copy(swipe = TranslationSwipeState.Idle))
    } else {
        TranslationReduction(state)
    }
    is TranslationIntent.DeleteLanguage -> if (
        state.pendingDeleteLanguageId == null &&
            (state.swipe as? TranslationSwipeState.Open)?.languageId == intent.languageId &&
            state.languages.any { it.id == intent.languageId }
    ) {
        TranslationReduction(
            state.copy(
                swipe = TranslationSwipeState.Idle,
                pendingDeleteLanguageId = intent.languageId,
            ),
            TranslationEffect.DeleteLanguage(intent.languageId),
        )
    } else {
        TranslationReduction(state)
    }
    is TranslationIntent.DeleteSucceeded -> if (state.pendingDeleteLanguageId != intent.languageId) {
        TranslationReduction(state)
    } else {
        val remaining = state.languages.filterNot { it.id == intent.languageId }
        val nextDefault = if (state.defaultOutputLanguageId == intent.languageId) {
            remaining.firstOrNull()?.id
        } else {
            state.defaultOutputLanguageId
        }
        TranslationReduction(
            state.copy(
                languages = remaining,
                defaultOutputLanguageId = nextDefault,
                pendingDeleteLanguageId = null,
                swipe = TranslationSwipeState.Idle,
            ),
        )
    }
    is TranslationIntent.DeleteFailed -> if (state.pendingDeleteLanguageId != intent.languageId) {
        TranslationReduction(state)
    } else {
        TranslationReduction(state.copy(pendingDeleteLanguageId = null, swipe = TranslationSwipeState.Idle))
    }
    TranslationIntent.RequestAddLanguage -> TranslationReduction(
        state,
        TranslationEffect.RequestAddLanguage,
    )
    is TranslationIntent.LanguageAdded -> if (
        state.languages.any { it.id == intent.language.id } || state.languages.size >= TRANSLATION_MAX_LANGUAGES
    ) {
        TranslationReduction(state)
    } else {
        TranslationReduction(
            state.copy(
                languages = state.languages + intent.language,
                defaultOutputLanguageId = state.defaultOutputLanguageId ?: intent.language.id,
            ),
        )
    }
}

private fun TranslationState.swipeLanguageId(): String? = when (val value = swipe) {
    TranslationSwipeState.Idle -> null
    is TranslationSwipeState.Dragging -> value.languageId
    is TranslationSwipeState.Open -> value.languageId
}
