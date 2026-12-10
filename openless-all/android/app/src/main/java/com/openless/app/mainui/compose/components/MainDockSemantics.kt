package com.openless.app.mainui.compose.components

import com.openless.app.mainui.components.MainDestination
import com.openless.app.mainui.components.StyleSection

/** Product-owned, localization-independent semantics identifiers for the Compose dock. */
object MainDockSemantics {
    const val ROOT = "openless.main_dock"

    fun destination(destination: MainDestination): String = when (destination) {
        MainDestination.OVERVIEW -> "$ROOT.destination.overview"
        MainDestination.HISTORY -> "$ROOT.destination.history"
        MainDestination.VOCABULARY -> "$ROOT.destination.vocabulary"
        MainDestination.SETTINGS -> "$ROOT.destination.settings"
        MainDestination.STYLE -> "$ROOT.destination.style"
    }

    fun style(section: StyleSection): String = when (section) {
        StyleSection.MY_STYLES -> "$ROOT.style.my_styles"
        StyleSection.MARKETPLACE -> "$ROOT.style.marketplace"
        StyleSection.TRANSLATION -> "$ROOT.style.translation"
    }
}
