package com.openless.app.mainui.compose.host

import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.history.HistoryRestoration
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRestoration

/** Complete Compose presentation snapshot carried by the existing Activity seam. */
data class ComposeHostRestoration(
    val bridge: Issue14Restoration,
    val history: HistoryRestoration = HistoryRestoration("history", 0L, null),
    val historySecondary: HistorySecondaryRestoration? = null,
    val primaryFabMenuOpen: Boolean = false,
    val historySecondaryMenuOpen: Boolean = false,
    val historySecondaryLiftedRecordId: String? = null,
    val historySecondarySelectionMode: Boolean = false,
)

/** Exact conversion to the existing Activity/View restoration representation. */
data class ComposeActivityRestoration(
    val route: String,
    val section: String,
    val scrollPositions: Map<String, Int>,
    val backStack: List<String>,
    val uncertainMutation: Boolean,
) {
    companion object {
        private val routes = mapOf("overview" to "OVERVIEW", "history" to "HISTORY", "vocabulary" to "VOCABULARY", "settings" to "SETTINGS", "style" to "STYLE")
        private val sections = mapOf("my-styles" to "MY_STYLES", "marketplace" to "MARKETPLACE", "translation" to "TRANSLATION")

        private fun normalize(value: String?): String? = value?.trim()?.lowercase()?.replace('_', '-')

        fun from(value: Issue14Restoration): ComposeActivityRestoration {
            val mappedBackStack = value.backStack.mapNotNull { key ->
                val parts = key.split(':', limit = 2)
                val route = routes[normalize(parts.getOrNull(0))] ?: return@mapNotNull null
                val section = sections[normalize(parts.getOrNull(1))] ?: return@mapNotNull null
                "$route:$section"
            }.takeLast(32)
            return ComposeActivityRestoration(
                route = routes[normalize(value.route)] ?: "OVERVIEW",
                section = sections[normalize(value.section)] ?: "MY_STYLES",
                scrollPositions = value.scrollPositions.mapNotNull { (key, position) ->
                    normalizeActivityScrollKey(key)?.let { it to position.coerceAtLeast(0) }
                }.toMap(),
                backStack = mappedBackStack,
                uncertainMutation = value.uncertainMutation,
            )
        }

        fun toCompose(value: Issue14Restoration): Issue14Restoration {
            val route = normalize(value.route)?.takeIf { it in routes } ?: "overview"
            val section = normalize(value.section)?.takeIf { it in sections } ?: "my-styles"
            val backStack = value.backStack.mapNotNull { key ->
                val parts = key.split(':', limit = 2)
                val mappedRoute = normalize(parts.getOrNull(0))?.takeIf { it in routes } ?: return@mapNotNull null
                val mappedSection = normalize(parts.getOrNull(1))?.takeIf { it in sections } ?: return@mapNotNull null
                "$mappedRoute:$mappedSection"
            }.takeLast(32)
            return value.copy(
                route = route,
                section = section,
                scrollPositions = value.scrollPositions.mapNotNull { (key, position) ->
                    normalizeComposeScrollKey(key)?.let { it to position.coerceAtLeast(0) }
                }.toMap(),
                backStack = backStack,
            )
        }

        private fun normalizeActivityScrollKey(key: String): String? {
            val parts = key.split(':', limit = 2)
            val route = routes[normalize(parts.getOrNull(0))] ?: return null
            val section = sections[normalize(parts.getOrNull(1))] ?: return null
            return "$route:$section"
        }

        private fun normalizeComposeScrollKey(key: String): String? {
            val parts = key.split(':', limit = 2)
            val route = normalize(parts.getOrNull(0))?.takeIf { it in routes } ?: return null
            val section = normalize(parts.getOrNull(1))?.takeIf { it in sections } ?: return null
            return "$route:$section"
        }
    }
}