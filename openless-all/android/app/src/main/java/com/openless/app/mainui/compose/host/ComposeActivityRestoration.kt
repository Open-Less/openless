package com.openless.app.mainui.compose.host

import com.openless.app.mainui.compose.bridge.Issue14Restoration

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

        fun from(value: Issue14Restoration): ComposeActivityRestoration {
            val mappedBackStack = value.backStack.mapNotNull { key ->
                val parts = key.split(':', limit = 2)
                val route = routes[parts.getOrNull(0)] ?: return@mapNotNull null
                val section = sections[parts.getOrNull(1)] ?: return@mapNotNull null
                "$route:$section"
            }.takeLast(32)
            return ComposeActivityRestoration(
                route = routes[value.route] ?: "OVERVIEW",
                section = sections[value.section] ?: "MY_STYLES",
                scrollPositions = value.scrollPositions.mapValues { it.value.coerceAtLeast(0) },
                backStack = mappedBackStack,
                uncertainMutation = value.uncertainMutation,
            )
        }
    }
}