package com.openless.app.mainui.core

import com.openless.app.mainui.components.*
import org.junit.Assert.*
import org.junit.Test

class MainDockModelTest {
    @Test fun finalRootTabsNeverRearrangeAndFabIsNotATab() {
        val expected = MainDockModel.plan(MainDestination.OVERVIEW)
        assertFalse(expected.expanded)
        assertEquals(listOf(MainDockEntry(MainDestination.OVERVIEW), MainDockEntry(MainDestination.VOCABULARY),
            MainDockEntry(section = StyleSection.MY_STYLES), MainDockEntry(MainDestination.SETTINGS)), expected.primary)
        for (destination in MainDestination.entries) for (section in StyleSection.entries) {
            val plan = MainDockModel.plan(destination)
            assertEquals(expected, plan)
            assertEquals(if (MainDockModel.isRoot(destination, section)) 1 else 0,
                plan.primary.count { MainDockModel.selected(it, destination, section) })
        }
        assertFalse(MainDockModel.isRoot(MainDestination.HISTORY, StyleSection.MY_STYLES))
        assertFalse(MainDockModel.isRoot(MainDestination.STYLE, StyleSection.MARKETPLACE))
        assertFalse(MainDockModel.isRoot(MainDestination.STYLE, StyleSection.TRANSLATION))
    }
    @Test fun labelsUseTheCurrentParentCopy() {
        val copy = DockLabels("Overview", "History", "Dictionary", "Settings", "Style", "Mine", "Market", "Translate")
        assertEquals("历史", MainDockModel.label(MainDockEntry(MainDestination.HISTORY), copy.copy(history = "历史")))
        assertEquals("Translate", MainDockModel.label(MainDockEntry(section = StyleSection.TRANSLATION), copy))
    }
    @Test fun ambiguousAndEmptyTargetsAreRejected() {
        assertThrows(IllegalArgumentException::class.java) { MainDockEntry() }
        assertThrows(IllegalArgumentException::class.java) { MainDockEntry(MainDestination.OVERVIEW, StyleSection.MY_STYLES) }
    }
}
