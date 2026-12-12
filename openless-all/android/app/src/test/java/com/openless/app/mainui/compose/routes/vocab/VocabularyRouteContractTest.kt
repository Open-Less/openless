package com.openless.app.mainui.compose.routes.vocab

import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiError
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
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
        assertEquals("vocabulary.retry", VocabularyRouteSemantics.RETRY)
        assertTrue(VocabularyRouteSemantics.row("word").startsWith("vocabulary.row."))
    }

    @Test fun vocabularyLoadFailureKeepsTypedRefreshRecoveryForEmptyAndStaleRows() {
        val emptyFailure = Issue14UiState(
            connection = ConnectionState.READY,
            error = Issue14UiError.OperationFailed("load failed"),
        )
        val staleFailure = emptyFailure.copy(vocabulary = rows)
        val startupFailure = Issue14UiState(connection = ConnectionState.FAILED)

        assertEquals(Issue14UiIntent.RefreshVocabulary, vocabularyRecoveryIntent(emptyFailure))
        assertEquals(Issue14UiIntent.RefreshVocabulary, vocabularyRecoveryIntent(staleFailure))
        assertEquals(Issue14UiIntent.RetryStartup, vocabularyRecoveryIntent(startupFailure))
    }

    @Test fun showAllSelectionUpdatesRouteStateAndEmitsTypedIntent() {
        var activeFilter = VocabularyFilter.MANUAL
        var emitted: VocabularyRouteIntent? = null

        applyVocabularyFilterSelection(
            candidate = VocabularyFilter.ALL,
            setActiveFilter = { activeFilter = it },
            onIntent = { emitted = it },
        )

        assertEquals(VocabularyFilter.ALL, activeFilter)
        assertEquals(VocabularyRouteIntent.SetFilter(VocabularyFilter.ALL), emitted)
    }
}
