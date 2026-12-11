package com.openless.app.mainui.compose.overview

import com.openless.app.mainui.capture.MainRecordingPhase
import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.screens.NativeActivityDay
import com.openless.app.mainui.screens.NativeMainCapabilities
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.assertThrows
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

    @Test fun activitySnapshotCopiesOnlyTheBoundedPresentationWindow() {
        val source = ArrayList<NativeActivityDay>()
        repeat(MAX_ACTIVITY_DAYS) { index ->
            source += NativeActivityDay("2026-12-${(index % 28) + 1}", 1, 1, 1_000)
        }
        val snapshot = OverviewNativeSnapshot(activity = OverviewLoadState.Loaded(source))
        source.clear()
        val copied = snapshot.activity as OverviewLoadState.Loaded
        assertEquals(MAX_ACTIVITY_DAYS, copied.value.size)
    }

    @Test fun oversizedActivityFailsClosedInsteadOfDroppingTodayAfterPrefix() {
        val source = ArrayList<NativeActivityDay>()
        repeat(MAX_ACTIVITY_DAYS) {
            source += NativeActivityDay("2026-01-01", 1, 1, 1_000)
        }
        source += NativeActivityDay("2026-12-10", 2, 30, 4_000)
        val snapshot = OverviewNativeSnapshot(activity = OverviewLoadState.Loaded(source))

        assertEquals(
            OverviewLoadState.Error("Activity data is unavailable.", canRetry = false),
            snapshot.activity,
        )
        assertEquals(
            OverviewActivityState.Error("Activity data is unavailable.", canRetry = false),
            OverviewStateMapper.map(snapshot, "2026-12-10").activity,
        )
    }

    @Test fun activityAtTheNativeRetentionBoundStillFindsToday() {
        val source = ArrayList<NativeActivityDay>()
        repeat(731) { index ->
            source += NativeActivityDay("2025-01-${(index % 28) + 1}", 1, 1, 1_000)
        }
        source += NativeActivityDay("2026-12-10", 2, 30, 4_000)
        val state = OverviewStateMapper.map(
            OverviewNativeSnapshot(activity = OverviewLoadState.Loaded(source)),
            "2026-12-10",
        )
        assertEquals(
            OverviewActivityState.Loaded(OverviewActivityMetrics.from(2, 30, 4_000)!!),
            state.activity,
        )
    }

    @Test fun dateBoundaryRejectsOversizedValuesWithoutUnboundedComparison() {
        val oversized = "2026-12-10" + "x".repeat(10_000)
        assertEquals("2026-12-10", overviewDateBoundary("2026-12-10"))
        assertNull(overviewDateBoundary(oversized))
        assertEquals(
            OverviewActivityState.Empty,
            OverviewStateMapper.map(
                OverviewNativeSnapshot(
                    activity = OverviewLoadState.Loaded(
                        listOf(NativeActivityDay(oversized, 1, 1, 1_000))
                    )
                ),
                "2026-12-10",
            ).activity,
        )
        assertThrows(IllegalArgumentException::class.java) {
            OverviewStateMapper.map(OverviewNativeSnapshot(), oversized)
        }
    }

    @Test fun capabilitySetIsDefensivelyCopiedAtThePresentationBoundary() {
        val source = mutableSetOf("get_history")
        val ready = OverviewBackendState.Ready(
            NativeMainCapabilities(source, voice = false, overlay = false, readyForDistribution = false)
        )
        source += "unexpected"
        assertEquals(setOf("get_history"), ready.capabilities.commands)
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

    @Test fun publicHistoryLoadedRejectsInvalidCountsAtConstructionBoundary() {
        assertEquals(0, OverviewHistoryState.Loaded(0).count)
        assertEquals(MAX_HISTORY_COUNT, OverviewHistoryState.Loaded(MAX_HISTORY_COUNT).count)
        assertThrows(IllegalArgumentException::class.java) {
            OverviewHistoryState.Loaded(-1)
        }
        assertThrows(IllegalArgumentException::class.java) {
            OverviewHistoryState.Loaded(Long.MAX_VALUE)
        }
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
        val text = "a".repeat(10_000) + "😀" + "suffix"
        val preview = overviewDisplayPreview(text)
        assertEquals(200, preview.codePointCount(0, preview.length))
        assertTrue(preview.all { it == 'a' })
    }

    @Test fun errorDisplayIsBoundedAndRemovesControlCharacters() {
        val text = "\u0000" + "x".repeat(10_000)
        val display = overviewErrorDisplay(text, "fallback")
        assertEquals(199, display.codePointCount(0, display.length))
        assertTrue(display.all { it == 'x' })
        assertEquals("fallback", overviewErrorDisplay("\u0000", "fallback"))
    }

    @Test fun transcriptBoundaryBoundsCopyAndRejectsWhitespaceOnlyInput() {
        val huge = "x".repeat(MAX_OVERVIEW_CLIPBOARD_CODE_POINTS + 10_000)
        val copy = overviewCopyResult("raw", huge)
        assertEquals(MAX_OVERVIEW_CLIPBOARD_CODE_POINTS, copy!!.codePointCount(0, copy.length))
        assertNull(overviewTranscriptPreview(" \t\n".repeat(10_000)))
        assertNull(overviewCopyResult(" ".repeat(10_000), "\t".repeat(10_000)))
    }

    @Test fun copyKeepsTheWholeResultThatDisplayShortens() {
        val full = "a".repeat(MAX_OVERVIEW_DISPLAY_CODE_POINTS) + "tail of the same dictation"
        assertEquals(MAX_OVERVIEW_DISPLAY_CODE_POINTS, overviewDisplayPreview(full).codePointCount(0, overviewDisplayPreview(full).length))
        assertEquals(full, overviewCopyResult("", full))
        assertEquals("raw fallback", overviewCopyResult("raw fallback", ""))
    }
}