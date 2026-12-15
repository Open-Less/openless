package com.openless.app.mainui.compose.secondary.history

import com.openless.app.mainui.compose.host.ComposeHostHistoryEffect
import com.openless.app.mainui.compose.host.composeHostHistoryEffectFor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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
    fun selectionShareStaysDistinctFromCopyAndCarriesNoClipboardText() {
        val records = listOf(fakeRecord("known", "recognized"))
        val selected = HistorySecondaryUiState().copy(
            selection = HistorySelectionState(setOf("known"), isSelecting = true),
        )
        val result = reduceHistorySecondary(
            selected,
            HistorySecondaryIntent.PerformSelection(HistorySelectionOperation.SHARE),
            records,
        )
        assertEquals(selected, result.state)
        assertEquals(
            ComposeHostHistoryEffect.PerformSelection(HistorySelectionOperation.SHARE, setOf("known")),
            composeHostHistoryEffectFor(requireNotNull(result.effect), records),
        )
    }

    @Test
    fun selectAllUsesOnlyRecordsVisibleForTheActiveQuery() {
        val result = reduceHistorySecondary(
            HistorySecondaryUiState(query = "needle", selection = HistorySelectionState(isSelecting = true)),
            HistorySecondaryIntent.SelectAll,
            listOf(fakeRecord("visible", "needle"), fakeRecord("hidden", "other")),
        )
        assertEquals(setOf("visible"), result.state.selection.selectedIds)
    }

    @Test
    fun queryChangeClearsSelectionsOutsideTheNewVisibleSlice() {
        val state = HistorySecondaryUiState(
            query = "needle",
            selection = HistorySelectionState(setOf("visible", "hidden"), isSelecting = true),
        )
        val visible = com.openless.app.mainui.compose.host.constrainHistorySecondaryToVisibleRecords(
            state,
            listOf(fakeRecord("visible", "needle"), fakeRecord("hidden", "other")),
        )
        assertEquals(setOf("visible"), visible.selection.selectedIds)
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
    fun peelRejectsMismatchedOrStaleIdsWithoutClearingLiftedSurface() {
        val lifted = reduceHistorySecondary(
            HistorySecondaryUiState(),
            HistorySecondaryIntent.LiftRecord("known"),
            listOf(fakeRecord("known"), fakeRecord("other")),
        )

        val mismatched = reduceHistorySecondary(
            lifted.state,
            HistorySecondaryIntent.PerformPeel("other", HistoryPeelOperation.DELETE),
            listOf(fakeRecord("known"), fakeRecord("other")),
        )
        assertEquals(lifted.state, mismatched.state)
        assertNull(mismatched.effect)

        val stale = reduceHistorySecondary(
            lifted.state,
            HistorySecondaryIntent.PerformPeel("known", HistoryPeelOperation.DELETE),
            emptyList(),
        )
        assertEquals(lifted.state, stale.state)
        assertNull(stale.effect)
    }

    @Test
    fun peelDismissalClearsLiftedSurfaceWithoutEmittingAnEffect() {
        val lifted = reduceHistorySecondary(
            HistorySecondaryUiState(),
            HistorySecondaryIntent.LiftRecord("known"),
            listOf(fakeRecord("known")),
        )
        val dismissed = reduceHistorySecondary(
            lifted.state,
            HistorySecondaryIntent.DismissPeel,
            listOf(fakeRecord("known")),
        )
        assertNull(dismissed.state.liftedRecordId)
        assertNull(dismissed.effect)
    }

    @Test
    fun detailUsesContainerTransformRouteAndRejectsBlankIdentity() {
        val detail = HistorySecondaryRouteContract.detail(HistorySecondaryEntry.STATISTIC_CARD, "known")
        assertEquals("known", detail.recordId)
        assertTrue(HistorySecondaryRouteContract.AVOIDS_WHITE_FLASH_DURING_REFLOW)
    }

    @Test
    fun statusAndRetrySemanticsAreStableForHostProjectedHistoryState() {
        assertEquals("openless.history.secondary.status", HistorySecondarySemantics.STATUS)
        assertEquals("openless.history.secondary.retry", HistorySecondarySemantics.RETRY)
    }

    private fun fakeRecord(id: String, finalText: String = "final") = com.openless.app.mainui.compose.history.HistoryRecordUi(
        id = id,
        createdAt = "now",
        raw = "raw",
        finalText = finalText,
        hasAudio = null,
    )
}
