package com.openless.app.mainui.compose.routes.styles

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.screens.NativeListPage
import com.openless.app.mainui.screens.NativeStyle
import java.util.Collections

const val STYLE_ROUTE_MAX_ITEMS = 100
const val STYLE_ROUTE_MAX_QUERY_LENGTH = 120
const val STYLE_ROUTE_MAX_ERROR_LENGTH = 240

/**
 * The Android native contract exposes `list_style_packs` only: there is no ported
 * activation command, and `update_setting_fields` accepts the theme, retention and
 * debug-audio fields only. A selection therefore has to fail closed instead of
 * showing an "In use" state that the backend never accepted.
 */
const val STYLE_ROUTE_SELECTION_UNAVAILABLE =
    "Changing the active style is not available in this native slice; nothing was changed."

/** Removal has no verified native command in this slice; the loaded page must stay visible. */
const val STYLE_ROUTE_REMOVAL_UNAVAILABLE =
    "Removing styles is unavailable in this native slice; nothing was changed."

private val BUILT_IN_STYLE_IDS = setOf(
    "builtin.raw",
    "builtin.light",
    "builtin.structured",
    "builtin.formal",
    "openless.intent-reconstruction",
)

/** The root style-library route intentionally has no invented marketplace write port. */
enum class StyleRootRoute(val title: String) {
    LIBRARY("Styles"),
}

@Immutable
data class StyleRouteItem(
    val id: String,
    val name: String,
    val description: String,
    val enabled: Boolean,
    val removable: Boolean = id !in BUILT_IN_STYLE_IDS,
    // Verbatim from the native `active` flag; never set by a local selection.
    val active: Boolean = false,
) {
    init {
        require(id.isNotBlank()) { "Style identity is required" }
        require(name.isNotBlank()) { "Style name is required" }
    }

    companion object {
        const val BUILT_IN_STYLE_ID = "builtin.raw"

        fun fromNative(value: NativeStyle): StyleRouteItem = StyleRouteItem(
            id = value.id,
            name = value.name.take(STYLE_ROUTE_MAX_ERROR_LENGTH),
            description = value.description.take(STYLE_ROUTE_MAX_ERROR_LENGTH),
            enabled = value.enabled,
            active = value.active,
        )
    }
}

@Immutable
class StyleRoutePage(total: Int, values: List<StyleRouteItem>) {
    val total: Int = total.coerceAtLeast(0)
    val items: List<StyleRouteItem> = Collections.unmodifiableList(
        values.take(STYLE_ROUTE_MAX_ITEMS).toList(),
    )

    init {
        require(items.size <= this.total) { "Style page exceeds total" }
    }

    val hasMore: Boolean get() = items.size < total

    override fun equals(other: Any?): Boolean =
        other is StyleRoutePage && total == other.total && items == other.items

    override fun hashCode(): Int = 31 * total + items.hashCode()

    override fun toString(): String = "StyleRoutePage(total=$total, items=$items)"

    companion object {
        fun fromNative(value: NativeListPage<NativeStyle>): StyleRoutePage? = runCatching {
            StyleRoutePage(
                total = value.total,
                values = value.items.map(StyleRouteItem::fromNative),
            )
        }.getOrNull()
    }
}

sealed interface StyleRouteContent {
    data object Loading : StyleRouteContent

    @Immutable
    data class Ready(val page: StyleRoutePage) : StyleRouteContent

    @Immutable
    data class Empty(val total: Int = 0) : StyleRouteContent

    @Immutable
    data class Error(val message: String) : StyleRouteContent

    @Immutable
    data class Unavailable(val reason: String) : StyleRouteContent
}

@Immutable
data class StyleRouteState(
    val route: StyleRootRoute = StyleRootRoute.LIBRARY,
    val content: StyleRouteContent = StyleRouteContent.Loading,
    val query: String = "",
    val editMode: Boolean = false,
    val activeStyleId: String? = null,
    val requestGeneration: Long = 0L,
    // Bounded, user-visible rejection for a control this slice cannot perform.
    val selectionNotice: String? = null,
) {
    init {
        require(requestGeneration >= 0L) { "Style request generation must be non-negative" }
        require(query.length <= STYLE_ROUTE_MAX_QUERY_LENGTH) { "Style query is too long" }
        require(selectionNotice.orEmpty().length <= STYLE_ROUTE_MAX_ERROR_LENGTH) {
            "Style selection notice is too long"
        }
    }

    val visibleItems: List<StyleRouteItem>
        get() = (content as? StyleRouteContent.Ready)?.page?.items.orEmpty().filter { item ->
            query.isBlank() || item.name.contains(query, ignoreCase = true) ||
                item.description.contains(query, ignoreCase = true)
        }

    companion object {
        fun initial(): StyleRouteState = StyleRouteState()
    }
}

sealed interface StyleRouteIntent {
    data class SearchChanged(val value: String) : StyleRouteIntent
    data object ToggleEdit : StyleRouteIntent
    data class SelectStyle(val id: String) : StyleRouteIntent
    data class RequestRemoveStyle(val id: String) : StyleRouteIntent
    data object Retry : StyleRouteIntent
    data object Refresh : StyleRouteIntent
    data class LoadSucceeded(val generation: Long, val page: StyleRoutePage) : StyleRouteIntent
    data class LoadFailed(val generation: Long, val message: String) : StyleRouteIntent
    /** Host-local rejection for a removal request with no verified native command. */
    data class RemovalUnavailable(val id: String) : StyleRouteIntent
    data class Restore(val query: String, val editMode: Boolean, val activeStyleId: String?) : StyleRouteIntent
}

sealed interface StyleRouteEffect {
    data class Load(val generation: Long) : StyleRouteEffect
    data class RequestRemoval(val id: String) : StyleRouteEffect
}

@Immutable
data class StyleRouteReduction(
    val state: StyleRouteState,
    val effect: StyleRouteEffect? = null,
)

fun reduceStyleRoute(
    state: StyleRouteState,
    intent: StyleRouteIntent,
): StyleRouteReduction = when (intent) {
    is StyleRouteIntent.SearchChanged -> StyleRouteReduction(
        state.copy(query = intent.value.take(STYLE_ROUTE_MAX_QUERY_LENGTH)),
    )
    StyleRouteIntent.ToggleEdit -> StyleRouteReduction(state.copy(editMode = !state.editMode))
    is StyleRouteIntent.SelectStyle -> {
        val item = (state.content as? StyleRouteContent.Ready)?.page?.items?.firstOrNull { it.id == intent.id }
        when {
            // Unknown identities stay a silent no-op, as before.
            item == null -> StyleRouteReduction(state)
            // Already the backend-reported active pack: nothing to change and nothing to report.
            state.activeStyleId == item.id -> StyleRouteReduction(state.copy(selectionNotice = null))
            /*
             * Activation has no verified native command in this slice, so a local
             * selection would only fabricate an "In use" state. Reject it visibly and
             * leave `activeStyleId` bound to the last native snapshot.
             */
            else -> StyleRouteReduction(
                state.copy(selectionNotice = STYLE_ROUTE_SELECTION_UNAVAILABLE.take(STYLE_ROUTE_MAX_ERROR_LENGTH)),
            )
        }
    }
    is StyleRouteIntent.RequestRemoveStyle -> {
        val removable = (state.content as? StyleRouteContent.Ready)?.page?.items
            ?.firstOrNull { it.id == intent.id }?.removable == true
        if (state.editMode && intent.id !in BUILT_IN_STYLE_IDS && removable) {
            StyleRouteReduction(state, StyleRouteEffect.RequestRemoval(intent.id))
        } else {
            StyleRouteReduction(state)
        }
    }
    is StyleRouteIntent.RemovalUnavailable -> StyleRouteReduction(
        state.copy(
            selectionNotice = STYLE_ROUTE_REMOVAL_UNAVAILABLE.take(STYLE_ROUTE_MAX_ERROR_LENGTH),
        ),
    )
    StyleRouteIntent.Retry,
    StyleRouteIntent.Refresh -> {
        val generation = state.requestGeneration + 1L
        StyleRouteReduction(
            state.copy(
                content = StyleRouteContent.Loading,
                requestGeneration = generation,
                selectionNotice = null,
            ),
            StyleRouteEffect.Load(generation),
        )
    }
    is StyleRouteIntent.LoadSucceeded -> if (intent.generation != state.requestGeneration) {
        StyleRouteReduction(state)
    } else {
        val content = if (intent.page.items.isEmpty()) {
            StyleRouteContent.Empty(intent.page.total)
        } else {
            StyleRouteContent.Ready(intent.page)
        }
        // The active identity is read from the native snapshot, never inferred locally.
        StyleRouteReduction(
            state.copy(
                content = content,
                activeStyleId = intent.page.items.firstOrNull { it.active }?.id,
                selectionNotice = null,
            ),
        )
    }
    is StyleRouteIntent.LoadFailed -> if (intent.generation != state.requestGeneration) {
        StyleRouteReduction(state)
    } else {
        StyleRouteReduction(
            state.copy(content = StyleRouteContent.Error(intent.message.take(STYLE_ROUTE_MAX_ERROR_LENGTH))),
        )
    }
    is StyleRouteIntent.Restore -> StyleRouteReduction(
        state.copy(
            query = intent.query.take(STYLE_ROUTE_MAX_QUERY_LENGTH),
            editMode = intent.editMode,
            activeStyleId = intent.activeStyleId,
            selectionNotice = null,
        ),
    )
}
