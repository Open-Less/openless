package com.openless.app.mainui.compose.screens.style

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.components.StyleSection
import com.openless.app.mainui.screens.NativeListPage
import com.openless.app.mainui.screens.NativeStyle
import java.util.Collections

const val MAX_VISIBLE_STYLE_ITEMS = 100

enum class StyleRoute(val section: StyleSection, val title: String) {
    MY_STYLES(StyleSection.MY_STYLES, "My styles"),
    MARKETPLACE(StyleSection.MARKETPLACE, "Marketplace"),
    TRANSLATION(StyleSection.TRANSLATION, "Translation");

    companion object {
        fun fromSection(section: StyleSection): StyleRoute =
            values().first { it.section == section }
    }
}

@Immutable
data class StyleItem(
    val id: String,
    val name: String,
    val description: String,
    val enabled: Boolean,
) {
    init {
        require(id.isNotBlank()) { "Style identity is required" }
    }
}

@Immutable
class StylePage(
    val total: Int,
    items: List<StyleItem>,
) {
    val items: List<StyleItem> = Collections.unmodifiableList(items.toList())

    init {
        require(total >= 0) { "Style total must be non-negative" }
        require(this.items.size <= MAX_VISIBLE_STYLE_ITEMS) { "Style page is too large" }
        require(this.items.size <= total) { "Style page exceeds total" }
    }

    val hasMore: Boolean
        get() = items.size < total

    override fun equals(other: Any?): Boolean =
        other is StylePage && total == other.total && items == other.items

    override fun hashCode(): Int = 31 * total + items.hashCode()

    override fun toString(): String = "StylePage(total=$total, items=$items)"

    companion object {
        fun bounded(total: Int, items: List<StyleItem>): StylePage =
            StylePage(total, items.take(MAX_VISIBLE_STYLE_ITEMS).toList())
    }
}

/** Typed conversion from the existing native list contract; malformed data fails closed. */
fun NativeListPage<NativeStyle>.toStylePageOrNull(): StylePage? = runCatching {
    StylePage.bounded(total, items.map { item ->
        StyleItem(item.id, item.name, item.description, item.enabled)
    })
}.getOrNull()

sealed interface StyleContentState {
    data object Loading : StyleContentState

    @Immutable
    data class Ready(val page: StylePage) : StyleContentState

    @Immutable
    data class Empty(val total: Int = 0) : StyleContentState

    @Immutable
    data class Error(val message: String) : StyleContentState

    @Immutable
    data class Unavailable(val reason: String) : StyleContentState
}

@Immutable
class StyleUiState(
    val route: StyleRoute = StyleRoute.MY_STYLES,
    content: StyleContentState = StyleContentState.Loading,
) {
    val content: StyleContentState = if (route == StyleRoute.MY_STYLES) {
        content
    } else {
        StyleContentState.Unavailable(route.unavailableReason())
    }

    fun saveRestoration(): StyleRestoration = StyleRestoration(route)

    fun copy(
        route: StyleRoute = this.route,
        content: StyleContentState = this.content,
    ): StyleUiState = StyleUiState(route, content)

    override fun equals(other: Any?): Boolean =
        other is StyleUiState && route == other.route && content == other.content

    override fun hashCode(): Int = 31 * route.hashCode() + content.hashCode()

    override fun toString(): String = "StyleUiState(route=$route, content=$content)"

    companion object {
        fun initial(): StyleUiState = StyleUiState()

        fun forRoute(route: StyleRoute): StyleUiState =
            if (route == StyleRoute.MY_STYLES) {
                StyleUiState(route, StyleContentState.Loading)
            } else {
                StyleUiState(route, StyleContentState.Unavailable(route.unavailableReason()))
            }
    }
}

@Immutable
data class StyleRestoration(val route: StyleRoute)

sealed interface StyleIntent {
    data class SelectRoute(val route: StyleRoute) : StyleIntent
    data object Retry : StyleIntent
    data object Refresh : StyleIntent
    data object DismissError : StyleIntent
    data class Restore(val value: StyleRestoration) : StyleIntent
}

sealed interface StyleEffect {
    data object LoadMyStyles : StyleEffect
}

@Immutable
data class StyleReduction(
    val state: StyleUiState,
    val effect: StyleEffect? = null,
)

sealed interface StyleLoadOutcome {
    @Immutable
    data class Success(val page: StylePage) : StyleLoadOutcome

    @Immutable
    data class Failure(val message: String) : StyleLoadOutcome

    @Immutable
    data class Unavailable(val reason: String) : StyleLoadOutcome
}

fun reduceStyle(state: StyleUiState, intent: StyleIntent): StyleReduction = when (intent) {
    is StyleIntent.SelectRoute -> if (intent.route == state.route) {
        StyleReduction(state)
    } else {
        val next = StyleUiState.forRoute(intent.route)
        StyleReduction(next, if (intent.route == StyleRoute.MY_STYLES) StyleEffect.LoadMyStyles else null)
    }
    StyleIntent.Retry,
    StyleIntent.Refresh -> if (state.route == StyleRoute.MY_STYLES) {
        StyleReduction(
            state.copy(content = StyleContentState.Loading),
            StyleEffect.LoadMyStyles,
        )
    } else {
        StyleReduction(
            state.copy(content = StyleContentState.Unavailable(state.route.unavailableReason())),
        )
    }
    StyleIntent.DismissError -> if (state.content is StyleContentState.Error) {
        reduceStyle(state, StyleIntent.Retry)
    } else {
        StyleReduction(state)
    }
    is StyleIntent.Restore -> {
        val restored = StyleUiState.forRoute(intent.value.route)
        StyleReduction(restored, if (restored.route == StyleRoute.MY_STYLES) StyleEffect.LoadMyStyles else null)
    }
}

fun applyStyleLoadOutcome(
    state: StyleUiState,
    outcome: StyleLoadOutcome,
): StyleUiState {
    if (state.route != StyleRoute.MY_STYLES) return state
    return state.copy(
        content = when (outcome) {
            is StyleLoadOutcome.Success -> if (outcome.page.items.isEmpty()) {
                StyleContentState.Empty(outcome.page.total)
            } else {
                StyleContentState.Ready(outcome.page)
            }
            is StyleLoadOutcome.Failure -> StyleContentState.Error(outcome.message)
            is StyleLoadOutcome.Unavailable -> StyleContentState.Unavailable(outcome.reason)
        },
    )
}

internal fun StyleRoute.unavailableReason(): String = when (this) {
    StyleRoute.MY_STYLES -> "My styles is loading."
    StyleRoute.MARKETPLACE -> "Marketplace is not connected in this native slice."
    StyleRoute.TRANSLATION -> "Translation route is not connected in this native slice."
}
