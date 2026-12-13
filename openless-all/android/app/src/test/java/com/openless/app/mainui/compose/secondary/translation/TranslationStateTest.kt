package com.openless.app.mainui.compose.secondary.translation

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TranslationStateTest {
    private val english = TranslationLanguage("en", "English")
    private val japanese = TranslationLanguage("ja", "Japanese", "日本語")

    @Test
    fun routeContractKeepsBottomSearchAndPortalMenuPromises() {
        assertTrue(!TranslationRouteContract.DOCK_IS_VISIBLE)
        assertEquals(48, TranslationRouteContract.SEARCH_CLEARANCE_DP)
        assertTrue(TranslationRouteContract.USES_PORTAL_MENU)
    }

    @Test
    fun cancelledSwipeRestoresIdleAndNeverLeavesAnOpenedRow() {
        var state = TranslationState(languages = listOf(english, japanese), defaultOutputLanguageId = "en")
        state = reduceTranslation(state, TranslationIntent.StartSwipe("ja")).state
        state = reduceTranslation(state, TranslationIntent.UpdateSwipe("ja", -120f)).state
        state = reduceTranslation(state, TranslationIntent.CancelSwipe("ja")).state
        assertEquals(TranslationSwipeState.Idle, state.swipe)
        assertNull(state.pendingDeleteLanguageId)
    }

    @Test
    fun committedSwipeOpensOnlyTheActiveRowAndDeleteEmitsTypedEffect() {
        var state = TranslationState(languages = listOf(english, japanese), defaultOutputLanguageId = "en")
        state = reduceTranslation(state, TranslationIntent.StartSwipe("ja")).state
        state = reduceTranslation(state, TranslationIntent.UpdateSwipe("ja", -100f)).state
        state = reduceTranslation(state, TranslationIntent.CommitSwipe("ja")).state
        assertEquals(TranslationSwipeState.Open("ja"), state.swipe)

        val deletion = reduceTranslation(state, TranslationIntent.DeleteLanguage("ja"))
        assertEquals(TranslationEffect.DeleteLanguage("ja"), deletion.effect)
        assertEquals("ja", deletion.state.pendingDeleteLanguageId)
        assertEquals(2, deletion.state.languages.size)
        val completed = reduceTranslation(deletion.state, TranslationIntent.DeleteSucceeded("ja"))
        assertEquals(1, completed.state.languages.size)
    }

    @Test
    fun deleteRequiresTheMatchingRowToBeOpen() {
        val state = TranslationState(languages = listOf(english, japanese))
        val closed = reduceTranslation(state, TranslationIntent.DeleteLanguage("ja"))
        assertNull(closed.effect)

        val dragging = reduceTranslation(
            reduceTranslation(state, TranslationIntent.StartSwipe("ja")).state,
            TranslationIntent.DeleteLanguage("ja"),
        )
        assertNull(dragging.effect)
    }

    @Test
    fun stateCopiesCallerOwnedLanguageList() {
        val source = mutableListOf(english, japanese)
        val state = TranslationState(languages = source)
        source.clear()
        assertEquals(2, state.languages.size)
        assertEquals(listOf("en", "ja"), state.languages.map(TranslationLanguage::id))
    }

    @Test
    fun deletingTheLastLanguageShowsGuidanceAndClearsInvalidDefault() {
        var state = TranslationState(languages = listOf(english), defaultOutputLanguageId = "en")
        state = reduceTranslation(state, TranslationIntent.StartSwipe("en")).state
        state = reduceTranslation(state, TranslationIntent.UpdateSwipe("en", -100f)).state
        state = reduceTranslation(state, TranslationIntent.CommitSwipe("en")).state
        state = reduceTranslation(state, TranslationIntent.DeleteLanguage("en")).state
        state = reduceTranslation(state, TranslationIntent.DeleteSucceeded("en")).state
        assertTrue(state.emptyGuidanceVisible)
        assertNull(state.defaultOutputLanguageId)
        assertTrue(state.menuOptions.isEmpty())
    }

    @Test
    fun outputMenuOptionsStaySynchronizedWithTheLiveLanguageList() {
        val state = TranslationState(languages = listOf(english, japanese), defaultOutputLanguageId = "en")
        val selected = reduceTranslation(
            reduceTranslation(state, TranslationIntent.ToggleOutputMenu).state,
            TranslationIntent.SelectDefaultOutput("ja"),
        ).state
        assertEquals("ja", selected.defaultOutputLanguageId)
        assertTrue(!selected.menuOpen)
        assertEquals(listOf("en", "ja"), selected.menuOptions.map(TranslationLanguage::id))
    }

    @Test
    fun screenExposesStableSemanticsForSearchMenuAndLanguageRows() {
        assertEquals("openless.translation.secondary.search", TranslationSemantics.SEARCH)
        assertEquals("openless.translation.secondary.output.menu", TranslationSemantics.OUTPUT_MENU)
        assertEquals("openless.translation.secondary.language.ja", TranslationSemantics.language("ja"))
        assertEquals("openless.translation.secondary.delete.requires_open_row", TranslationSemantics.DELETE_ACTION_REQUIRES_OPEN_ROW)
    }
}
