package com.openless.app.mainui.core

import com.openless.app.mainui.components.*
import org.junit.Assert.*
import org.junit.Test

class MainDockModelTest {
    @Test fun everyDestinationAndStyleSectionHasExactlyOneLiveSelection() {
        for (destination in MainDestination.values()) for (section in StyleSection.values()) {
            val plan = MainDockModel.plan(destination)
            assertEquals(destination == MainDestination.STYLE, plan.expanded)
            val entries = plan.primary + plan.styles
            assertEquals(1, entries.count { MainDockModel.selected(it, destination, section) })
            if (plan.expanded) {
                assertEquals(listOf(MainDockEntry(MainDestination.VOCABULARY)), plan.primary)
                assertEquals(StyleSection.values().toList(), plan.styles.map { it.section })
            } else {
                assertEquals(listOf(MainDestination.OVERVIEW, MainDestination.HISTORY,
                    MainDestination.VOCABULARY, MainDestination.SETTINGS), plan.primary.map { it.destination })
                assertEquals(listOf(MainDockEntry(MainDestination.STYLE)), plan.styles)
            }
        }
    }
    @Test fun retainedEntryDoesNotCaptureInitialSelection() {
        val entry = MainDockEntry(MainDestination.HISTORY)
        assertFalse(MainDockModel.selected(entry, MainDestination.OVERVIEW, StyleSection.MY_STYLES))
        assertTrue(MainDockModel.selected(entry, MainDestination.HISTORY, StyleSection.MY_STYLES))
        assertFalse(MainDockModel.selected(entry, MainDestination.SETTINGS, StyleSection.MY_STYLES))
    }
    @Test fun labelsUseTheCurrentParentCopy() {
        val old = DockLabels("Overview", "History", "Dictionary", "Settings", "Style", "Mine", "Market", "Translate")
        val new = old.copy(history = "历史", translation = "翻译")
        assertEquals("History", MainDockModel.label(MainDockEntry(MainDestination.HISTORY), old))
        assertEquals("历史", MainDockModel.label(MainDockEntry(MainDestination.HISTORY), new))
        assertEquals("翻译", MainDockModel.label(MainDockEntry(section = StyleSection.TRANSLATION), new))
    }
    @Test fun ambiguousAndEmptyTargetsAreRejected() {
        assertThrows(IllegalArgumentException::class.java) { MainDockEntry() }
        assertThrows(IllegalArgumentException::class.java) { MainDockEntry(MainDestination.OVERVIEW, StyleSection.MY_STYLES) }
    }
}
