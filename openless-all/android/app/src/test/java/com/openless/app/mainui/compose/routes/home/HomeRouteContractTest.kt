package com.openless.app.mainui.compose.routes.home

import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.compose.overview.OverviewActivityState
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewCaptureState
import com.openless.app.mainui.compose.overview.OverviewDistributionState
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewPermissionState
import com.openless.app.mainui.compose.overview.OverviewUiState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class HomeRouteContractTest {
    @Test fun overviewStatesRemainVisibleAtRouteBoundary() {
        val state = OverviewUiState(
            backend = OverviewBackendState.Ready(
                com.openless.app.mainui.screens.NativeMainCapabilities(
                    commands = emptySet(),
                    voice = true,
                    overlay = false,
                    readyForDistribution = true,
                ),
            ),
            capture = OverviewCaptureState.Connected,
            permission = OverviewPermissionState.Granted,
            distribution = OverviewDistributionState.Ready,
            history = OverviewHistoryState.Loaded(4),
            activity = OverviewActivityState.Empty,
            recording = MainRecordingState(available = true),
        )

        assertEquals(4, (state.history as OverviewHistoryState.Loaded).count)
        assertEquals(OverviewActivityState.Empty, state.activity)
        assertTrue(state.capture is OverviewCaptureState.Connected)
        assertTrue(state.recording.available)
    }

    @Test fun routeSemanticsReserveCardsAndDockClearance() {
        assertEquals("home.route", HomeRouteSemantics.ROOT)
        assertEquals("home.recording.card", HomeRouteSemantics.RECORDING_CARD)
        assertEquals("home.history.card", HomeRouteSemantics.HISTORY_CARD)
        assertEquals("home.activity.card", HomeRouteSemantics.ACTIVITY_CARD)
    }

    @Test fun recoverableBackendErrorUsesTypedStartupRetryOnlyWhenAllowed() {
        assertEquals(
            OverviewIntent.RetryStartup,
            homeStartupRetryIntent(OverviewBackendState.Error("startup failed", canRetry = true)),
        )
        assertEquals(
            null,
            homeStartupRetryIntent(OverviewBackendState.Error("native unavailable", canRetry = false)),
        )
    }
}
