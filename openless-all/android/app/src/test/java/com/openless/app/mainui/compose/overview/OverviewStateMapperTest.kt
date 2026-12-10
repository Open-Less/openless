package com.openless.app.mainui.compose.overview

import com.openless.app.mainui.capture.MainRecordingPhase
import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.screens.NativeActivityDay
import com.openless.app.mainui.screens.NativeMainCapabilities
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OverviewStateMapperTest {
    private fun ready(voice: Boolean = true, distribution: Boolean = false) =
        OverviewBackendState.Ready(
            NativeMainCapabilities(
                commands = emptySet(),
                voice = voice,
                overlay = false,
                readyForDistribution = distribution,
            )
        )

    @Test fun loadingAndStartupErrorRemainExplicit() {
        val loading = OverviewStateMapper.map(OverviewNativeSnapshot(), "2026-12-10")
        assertEquals(OverviewCapabilityState.Unknown, loading.capability)
        assertEquals(OverviewHistoryState.Loading, loading.history)
        assertEquals(OverviewActivityState.Loading, loading.activity)

        val error = OverviewStateMapper.map(
            OverviewNativeSnapshot(backend = OverviewBackendState.Error("native unavailable")),
            "2026-12-10",
        )
        assertEquals(OverviewCapabilityState.Unknown, error.capability)
        assertEquals("native unavailable", (error.backend as OverviewBackendState.Error).message)
    }

    @Test fun capabilityCapturePermissionAndDistributionStayIndependent() {
        val state = OverviewStateMapper.map(
            OverviewNativeSnapshot(
                backend = ready(voice = false, distribution = false),
                capture = OverviewCaptureState.Connected,
                permission = OverviewPermissionState.Granted,
            ),
            "2026-12-10",
        )
        assertTrue(state.capability is OverviewCapabilityState.Unavailable)
        assertEquals(OverviewCaptureState.Connected, state.capture)
        assertEquals(OverviewPermissionState.Granted, state.permission)
        assertTrue(state.distribution is OverviewDistributionState.Warning)
    }

    @Test fun historyZeroAndActivityEmptyOrLoadedAreNotErrors() {
        val empty = OverviewStateMapper.map(
            OverviewNativeSnapshot(
                backend = ready(),
                history = OverviewLoadState.Loaded(0),
                activity = OverviewLoadState.Loaded(emptyList()),
            ),
            "2026-12-10",
        )
        assertEquals(OverviewHistoryState.Loaded(0), empty.history)
        assertEquals(OverviewActivityState.Empty, empty.activity)

        val day = NativeActivityDay("2026-12-10", 2, 30, 4_000)
        val loaded = OverviewStateMapper.map(
            OverviewNativeSnapshot(activity = OverviewLoadState.Loaded(listOf(day))),
            "2026-12-10",
        )
        assertEquals(OverviewActivityState.Loaded(OverviewActivityMetrics.from(2, 30, 4_000)!!), loaded.activity)
    }

    @Test fun invalidHistoryCountBecomesUnavailableInsteadOfZero() {
        val negative = OverviewStateMapper.map(
            OverviewNativeSnapshot(history = OverviewLoadState.Loaded(-1L)),
            "2026-12-10",
        )
        val oversized = OverviewStateMapper.map(
            OverviewNativeSnapshot(history = OverviewLoadState.Loaded(Long.MAX_VALUE)),
            "2026-12-10",
        )
        val expected = OverviewHistoryState.Error(
            "Retained record count is unavailable.",
            canRetry = false,
        )
        assertEquals(expected, negative.history)
        assertEquals(expected, oversized.history)
    }

    @Test fun invalidActivityMetricsBecomeUnavailableInsteadOfTrustedDisplay() {
        assertNull(OverviewActivityMetrics.from(-1, 30, 4_000))
        assertNull(OverviewActivityMetrics.from(0, Long.MAX_VALUE, 4_000))
        val invalid = OverviewStateMapper.map(
            OverviewNativeSnapshot(
                activity = OverviewLoadState.Loaded(
                    listOf(NativeActivityDay("2026-12-10", -1, 30, 4_000))
                )
            ),
            "2026-12-10",
        )
        assertEquals(
            OverviewActivityState.Error("Today's activity is unavailable.", canRetry = false),
            invalid.activity,
        )
    }

    @Test fun perReadErrorDoesNotEraseOtherLoadedData() {
        val state = OverviewStateMapper.map(
            OverviewNativeSnapshot(
                history = OverviewLoadState.Loaded(7),
                activity = OverviewLoadState.Error("activity read failed"),
            ),
            "2026-12-10",
        )
        assertEquals(OverviewHistoryState.Loaded(7), state.history)
        assertEquals(
            OverviewActivityState.Error("activity read failed"),
            state.activity,
        )
    }

    @Test fun recordingPhasesAndPermissionTransitionsRemainTyped() {
        val recording = MainRecordingState(
            phase = MainRecordingPhase.RECORDING,
            available = true,
            sessionId = "session",
            level = Float.NaN,
        )
        val state = OverviewStateMapper.map(
            OverviewNativeSnapshot(
                backend = ready(),
                capture = OverviewCaptureState.Connected,
                permission = OverviewPermissionState.GrantedWithTapAgain,
                recording = recording,
            ),
            "2026-12-10",
        )
        assertEquals(MainRecordingPhase.RECORDING, state.recording.phase)
        assertEquals(OverviewPermissionState.GrantedWithTapAgain, state.permission)
        assertTrue(state.recording.level.isNaN())
    }

    @Test fun recordingDisplayPreviewUsesTwoHundredUnicodeCodePoints() {
        val text = "a".repeat(199) + "😀" + "suffix"
        val preview = overviewDisplayPreview(text)
        assertEquals(200, preview.codePointCount(0, preview.length))
        assertTrue(preview.endsWith("😀"))
    }
}