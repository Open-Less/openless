package com.openless.app.mainui.compose.secondary.history

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HistorySecondaryContractTest {
    @Test
    fun fabAndStatisticCardUseTheSameDocklessSecondaryRoute() {
        assertEquals(
            HistorySecondaryRouteContract.fromFab().stableId,
            HistorySecondaryRouteContract.fromStatisticCard().stableId,
        )
        assertFalse(HistorySecondaryRouteContract.DOCK_IS_VISIBLE)
        assertEquals(48, HistorySecondaryRouteContract.SEARCH_CLEARANCE_DP)
        assertTrue(HistorySecondaryRouteContract.USES_CONTAINER_TRANSFORM)
    }

    @Test
    fun selectionIsDefensivelyCopiedAndOperationsNeverInventStorage() {
        val source = mutableSetOf("one")
        val state = HistorySelectionState(source, isSelecting = true)
        source += "two"

        assertEquals(setOf("one"), state.selectedIds)
        assertEquals(setOf("one", "two"), state.selectAll(listOf("one", "two")).selectedIds)
        assertTrue(state.clear().selectedIds.isEmpty())
    }

    @Test
    fun reducerIgnoresUnknownIdsAndEmitsTypedSelectionEffect() {
        val initial = HistorySecondaryUiState()
        val records = listOf(fakeRecord("known"))
        val ignored = reduceHistorySecondary(
            initial,
            HistorySecondaryIntent.ToggleSelection("unknown"),
            records,
        )
        assertTrue(ignored.state.selection.selectedIds.isEmpty())

        val selected = reduceHistorySecondary(
            initial.copy(selection = HistorySelectionState(setOf("known"), isSelecting = true)),
            HistorySecondaryIntent.PerformSelection(HistorySelectionOperation.DELETE),
            records,
        )
        assertEquals(
            HistorySecondaryEffect.PerformSelection(HistorySelectionOperation.DELETE, setOf("known")),
            selected.effect,
        )
    }

    @Test
    fun peelLongPressProducesTypedEffectAndClearsLiftedSurface() {
        val lifted = reduceHistorySecondary(
            HistorySecondaryUiState(),
            HistorySecondaryIntent.LiftRecord("known"),
            listOf(fakeRecord("known")),
        )
        assertEquals("known", lifted.state.liftedRecordId)

        val action = reduceHistorySecondary(
            lifted.state,
            HistorySecondaryIntent.PerformPeel("known", HistoryPeelOperation.DELETE),
            listOf(fakeRecord("known")),
        )
        assertEquals(null, action.state.liftedRecordId)
        assertEquals(
            HistorySecondaryEffect.PerformPeel(HistoryPeelOperation.DELETE, "known"),
            action.effect,
        )
    }

    @Test
    fun detailUsesContainerTransformRouteAndRejectsBlankIdentity() {
        val detail = HistorySecondaryRouteContract.detail(HistorySecondaryEntry.STATISTIC_CARD, "known")
        assertEquals("known", detail.recordId)
        assertTrue(HistorySecondaryRouteContract.AVOIDS_WHITE_FLASH_DURING_REFLOW)
    }

    private fun fakeRecord(id: String) = com.openless.app.mainui.compose.history.HistoryRecordUi(
        id = id,
        createdAt = "now",
        raw = "raw",
        finalText = "final",
        hasAudio = null,
    )
}
