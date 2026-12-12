package com.openless.app.mainui.compose.routes.vocab

import com.openless.app.mainui.screens.NativeVocabulary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class VocabularyRouteContractTest {
    private val rows = listOf(
        NativeVocabulary("automatic", "hello", "", enabled = true),
        NativeVocabulary("manual", "world", "user note", enabled = false),
    )

    @Test fun segmentedFiltersUseTypedVocabularyPresentationFields() {
        assertEquals(listOf("automatic"), filterVocabularyRows(rows, VocabularyFilter.AUTOMATIC).map { it.id })
        assertEquals(listOf("manual"), filterVocabularyRows(rows, VocabularyFilter.MANUAL).map { it.id })
        assertEquals(listOf("automatic", "manual"), filterVocabularyRows(rows, VocabularyFilter.ALL).map { it.id })
    }

    @Test fun rootActionsAndStateTagsRemainStable() {
        assertEquals("vocabulary.add", VocabularyRouteSemantics.ADD)
        assertEquals("vocabulary.menu", VocabularyRouteSemantics.MENU)
        assertEquals("vocabulary.filters", VocabularyRouteSemantics.FILTERS)
        assertEquals("vocabulary.loading", VocabularyRouteSemantics.LOADING)
        assertEquals("vocabulary.empty", VocabularyRouteSemantics.EMPTY)
        assertEquals("vocabulary.error", VocabularyRouteSemantics.ERROR)
        assertTrue(VocabularyRouteSemantics.row("word").startsWith("vocabulary.row."))
    }
}
