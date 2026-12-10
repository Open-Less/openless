package com.openless.app.mainui.compose.overview

import com.openless.app.mainui.screens.NativeActivityDay

/** Pure typed mapping from bridge state to independently renderable Overview state. */
object OverviewStateMapper {
    fun map(snapshot: OverviewNativeSnapshot, today: String): OverviewUiState {
        require(today.isNotBlank()) { "Today must be a non-blank ISO date" }
        val backend = snapshot.backend
        val capability = when (backend) {
            OverviewBackendState.Connecting, is OverviewBackendState.Error -> OverviewCapabilityState.Unknown
            is OverviewBackendState.Ready -> if (backend.capabilities.voice) {
                OverviewCapabilityState.Available
            } else {
                OverviewCapabilityState.Unavailable("In-app dictation is unavailable.")
            }
        }
        val distribution = when (backend) {
            OverviewBackendState.Connecting, is OverviewBackendState.Error -> OverviewDistributionState.Unknown
            is OverviewBackendState.Ready -> if (backend.capabilities.readyForDistribution) {
                OverviewDistributionState.Ready
            } else {
                OverviewDistributionState.Warning("The native host is not ready for distribution.")
            }
        }
        return OverviewUiState(
            backend = backend,
            capability = capability,
            capture = snapshot.capture,
            permission = snapshot.permission,
            distribution = distribution,
            history = snapshot.history.toHistoryState(),
            activity = snapshot.activity.toActivityState(today),
            recording = snapshot.recording,
        )
    }

    private fun OverviewLoadState<Long>.toHistoryState(): OverviewHistoryState = when (this) {
        OverviewLoadState.Loading -> OverviewHistoryState.Loading
        is OverviewLoadState.Loaded -> OverviewHistoryState.Loaded(value.coerceAtLeast(0L))
        is OverviewLoadState.Error -> OverviewHistoryState.Error(message, canRetry)
    }

    private fun OverviewLoadState<List<NativeActivityDay>>.toActivityState(today: String): OverviewActivityState = when (this) {
        OverviewLoadState.Loading -> OverviewActivityState.Loading
        is OverviewLoadState.Error -> OverviewActivityState.Error(message, canRetry)
        is OverviewLoadState.Loaded -> value.firstOrNull { it.date == today }?.let { day ->
            if (day.count !in 0..MAX_ACTIVITY_COUNT ||
                day.chars !in 0..MAX_ACTIVITY_CHARS ||
                day.durationMs !in 0..MAX_ACTIVITY_DURATION_MS
            ) {
                OverviewActivityState.Error("Today's activity is unavailable.", canRetry = false)
            } else {
                OverviewActivityState.Loaded(
                    OverviewActivityMetrics(day.count, day.chars, day.durationMs)
                )
            }
        } ?: OverviewActivityState.Empty
    }
}