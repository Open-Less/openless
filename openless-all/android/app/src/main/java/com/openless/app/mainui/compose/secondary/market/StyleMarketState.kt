package com.openless.app.mainui.compose.secondary.market

import androidx.compose.runtime.Immutable

const val STYLE_MARKET_MAX_QUERY_LENGTH = 120
const val STYLE_MARKET_MAX_ITEMS = 100
const val STYLE_MARKET_MAX_TEXT_LENGTH = 240

/** P11 geometry and transition promises owned by the market secondary surface. */
object StyleMarketRouteContract {
    const val DOCK_IS_VISIBLE: Boolean = false
    const val SEARCH_CLEARANCE_DP: Int = 48
    const val USES_CONTAINER_TRANSFORM: Boolean = true
    const val KEEPS_LIST_MOUNTED_DURING_INSTALL: Boolean = true
    const val AVOIDS_WHITE_FLASH_DURING_REFLOW: Boolean = true
}

@Immutable
data class StyleMarketItem(
    val id: String,
    val name: String,
    val description: String,
    val downloads: Int,
    val installed: Boolean = false,
) {
    init {
        require(id.isNotBlank()) { "Market style identity is required" }
        require(name.isNotBlank()) { "Market style name is required" }
        require(downloads >= 0) { "Market download count must be non-negative" }
    }
}

@Immutable
class StyleMarketPage(total: Int, values: List<StyleMarketItem>) {
    val total: Int = total.coerceAtLeast(0)
    val items: List<StyleMarketItem> = values.take(STYLE_MARKET_MAX_ITEMS).toList()

    init {
        require(items.size <= this.total) { "Market page exceeds total" }
        require(items.map(StyleMarketItem::id).distinct().size == items.size) {
            "Market style identities must be unique"
        }
    }

    val hasMore: Boolean get() = items.size < total

    override fun equals(other: Any?): Boolean =
        other is StyleMarketPage && total == other.total && items == other.items

    override fun hashCode(): Int = 31 * total + items.hashCode()

    override fun toString(): String = "StyleMarketPage(total=$total, items=$items)"
}

sealed interface StyleMarketContent {
    data object Loading : StyleMarketContent

    @Immutable
    data class Ready(val page: StyleMarketPage) : StyleMarketContent

    @Immutable
    data class Empty(val total: Int = 0) : StyleMarketContent

    @Immutable
    data class Error(val message: String) : StyleMarketContent
}

@Immutable
data class StyleMarketState(
    val content: StyleMarketContent = StyleMarketContent.Loading,
    val query: String = "",
    val detailStyleId: String? = null,
    val requestGeneration: Long = 0L,
    val installGeneration: Long = 0L,
    val pendingInstallStyleId: String? = null,
) {
    init {
        require(query.length <= STYLE_MARKET_MAX_QUERY_LENGTH) { "Market query is too long" }
        require(requestGeneration >= 0L) { "Market request generation must be non-negative" }
        require(installGeneration >= 0L) { "Market install generation must be non-negative" }
        detailStyleId?.let { require(it.isNotBlank()) { "Market detail identity is required" } }
        pendingInstallStyleId?.let { require(it.isNotBlank()) { "Market install identity is required" } }
    }

    val visibleItems: List<StyleMarketItem>
        get() = (content as? StyleMarketContent.Ready)?.page?.items.orEmpty().filter { item ->
            query.isBlank() || item.name.contains(query, ignoreCase = true) ||
                item.description.contains(query, ignoreCase = true)
        }

    val detailItem: StyleMarketItem?
        get() = (content as? StyleMarketContent.Ready)?.page?.items?.firstOrNull { it.id == detailStyleId }

    companion object {
        fun initial(): StyleMarketState = StyleMarketState()
    }
}

sealed interface StyleMarketIntent {
    data class SearchChanged(val value: String) : StyleMarketIntent
    data object Refresh : StyleMarketIntent
    data object Retry : StyleMarketIntent
    data class LoadSucceeded(val generation: Long, val page: StyleMarketPage) : StyleMarketIntent
    data class LoadFailed(val generation: Long, val message: String) : StyleMarketIntent
    data class OpenDetail(val styleId: String) : StyleMarketIntent
    data object CloseDetail : StyleMarketIntent
    data class Install(val styleId: String) : StyleMarketIntent
    data class InstallSucceeded(val generation: Long, val item: StyleMarketItem) : StyleMarketIntent
    data class InstallFailed(val generation: Long, val message: String) : StyleMarketIntent
}

sealed interface StyleMarketEffect {
    data class Load(val generation: Long) : StyleMarketEffect
    data class Install(val generation: Long, val styleId: String) : StyleMarketEffect
}

@Immutable
data class StyleMarketReduction(
    val state: StyleMarketState,
    val effect: StyleMarketEffect? = null,
)

fun reduceStyleMarket(
    state: StyleMarketState,
    intent: StyleMarketIntent,
): StyleMarketReduction = when (intent) {
    is StyleMarketIntent.SearchChanged -> StyleMarketReduction(
        state.copy(query = intent.value.take(STYLE_MARKET_MAX_QUERY_LENGTH)),
    )
    StyleMarketIntent.Refresh,
    StyleMarketIntent.Retry -> {
        val generation = state.requestGeneration + 1L
        StyleMarketReduction(
            state.copy(
                content = StyleMarketContent.Loading,
                requestGeneration = generation,
                installGeneration = state.installGeneration + 1L,
                pendingInstallStyleId = null,
            ),
            StyleMarketEffect.Load(generation),
        )
    }
    is StyleMarketIntent.LoadSucceeded -> if (intent.generation != state.requestGeneration) {
        StyleMarketReduction(state)
    } else {
        val content = if (intent.page.items.isEmpty()) {
            StyleMarketContent.Empty(intent.page.total)
        } else {
            StyleMarketContent.Ready(intent.page)
        }
        StyleMarketReduction(state.copy(content = content))
    }
    is StyleMarketIntent.LoadFailed -> if (intent.generation != state.requestGeneration) {
        StyleMarketReduction(state)
    } else {
        StyleMarketReduction(
            state.copy(content = StyleMarketContent.Error(intent.message.take(STYLE_MARKET_MAX_TEXT_LENGTH))),
        )
    }
    is StyleMarketIntent.OpenDetail -> if (marketItem(state, intent.styleId) == null) {
        StyleMarketReduction(state)
    } else {
        StyleMarketReduction(state.copy(detailStyleId = intent.styleId))
    }
    StyleMarketIntent.CloseDetail -> StyleMarketReduction(state.copy(detailStyleId = null))
    is StyleMarketIntent.Install -> {
        val item = marketItem(state, intent.styleId)
        if (item == null || item.installed || state.pendingInstallStyleId != null) {
            StyleMarketReduction(state)
        } else {
            val generation = state.installGeneration + 1L
            StyleMarketReduction(
                state.copy(
                    installGeneration = generation,
                    pendingInstallStyleId = item.id,
                ),
                StyleMarketEffect.Install(generation, item.id),
            )
        }
    }
    is StyleMarketIntent.InstallSucceeded -> {
        val pending = state.pendingInstallStyleId
        if (pending == null || pending != intent.item.id || intent.generation != state.installGeneration) {
            StyleMarketReduction(state)
        } else {
            val page = (state.content as? StyleMarketContent.Ready)?.page
            if (page == null || page.items.none { it.id == intent.item.id }) {
                StyleMarketReduction(state.copy(pendingInstallStyleId = null))
            } else {
                val updatedPage = StyleMarketPage(
                    total = page.total,
                    values = page.items.map { if (it.id == intent.item.id) intent.item else it },
                )
                StyleMarketReduction(
                    state.copy(
                        content = StyleMarketContent.Ready(updatedPage),
                        pendingInstallStyleId = null,
                    ),
                )
            }
        }
    }
    is StyleMarketIntent.InstallFailed -> if (
        intent.generation != state.installGeneration || state.pendingInstallStyleId == null
    ) {
        StyleMarketReduction(state)
    } else {
        StyleMarketReduction(state.copy(pendingInstallStyleId = null))
    }
}

private fun marketItem(state: StyleMarketState, id: String): StyleMarketItem? =
    (state.content as? StyleMarketContent.Ready)?.page?.items?.firstOrNull { it.id == id }
