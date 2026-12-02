package com.openless.app.mainui.components

/** Stable domain identifiers shared with the parent; no business operations. */
enum class MainDestination { OVERVIEW, HISTORY, VOCABULARY, SETTINGS, STYLE }
enum class StyleSection { MY_STYLES, MARKETPLACE, TRANSLATION }

/** Parent supplies localized labels, including all expanded style destinations. */
data class DockLabels(
    val overview: String, val history: String, val vocabulary: String, val settings: String,
    val style: String, val myStyles: String, val marketplace: String, val translation: String
)

data class MainDockEntry(val destination: MainDestination? = null, val section: StyleSection? = null) {
    init { require((destination == null) != (section == null)) { "A dock entry has exactly one target" } }
}

data class MainDockPlan(val expanded: Boolean, val primary: List<MainDockEntry>, val styles: List<MainDockEntry>)

/** Pure layout/selection decisions used by the native control and JVM regression probes. */
object MainDockModel {
    fun plan(@Suppress("UNUSED_PARAMETER") destination: MainDestination): MainDockPlan = MainDockPlan(false,
        listOf(MainDockEntry(MainDestination.OVERVIEW), MainDockEntry(MainDestination.VOCABULARY),
            MainDockEntry(section = StyleSection.MY_STYLES), MainDockEntry(MainDestination.SETTINGS)),
        // The single right-hand item is the global FAB, not a selected destination.
        listOf(MainDockEntry(MainDestination.HISTORY)))

    fun isRoot(destination: MainDestination, section: StyleSection): Boolean =
        destination != MainDestination.HISTORY && (destination != MainDestination.STYLE || section == StyleSection.MY_STYLES)

    fun selected(entry: MainDockEntry, destination: MainDestination, section: StyleSection): Boolean =
        if (entry.section != null) destination == MainDestination.STYLE && section == entry.section
        else destination == entry.destination

    fun label(entry: MainDockEntry, copy: DockLabels): String = when (entry.section) {
        StyleSection.MY_STYLES -> copy.myStyles
        StyleSection.MARKETPLACE -> copy.marketplace
        StyleSection.TRANSLATION -> copy.translation
        null -> when (entry.destination) {
            MainDestination.OVERVIEW -> copy.overview
            MainDestination.HISTORY -> copy.history
            MainDestination.VOCABULARY -> copy.vocabulary
            MainDestination.SETTINGS -> copy.settings
            MainDestination.STYLE -> copy.style
            null -> error("Invalid dock target")
        }
    }
}
