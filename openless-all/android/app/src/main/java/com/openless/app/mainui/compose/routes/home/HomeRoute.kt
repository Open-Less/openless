package com.openless.app.mainui.compose.routes.home

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.testTag
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.overview.OverviewActivityState
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewCaptureState
import com.openless.app.mainui.compose.overview.OverviewDistributionState
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewRecordingCard
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.overview.overviewErrorDisplay

/** Stable semantics for the P01 overview root route. */
object HomeRouteSemantics {
    const val ROOT = "home.route"
    const val LARGE_TITLE = "home.large.title"
    const val COMPACT_TITLE = "home.compact.title"
    const val STATUS_CARD = "home.status.card"
    const val RECORDING_CARD = "home.recording.card"
    const val HISTORY_CARD = "home.history.card"
    const val ACTIVITY_CARD = "home.activity.card"
    const val RETRY_STARTUP = "home.retry.startup"
    const val RETRY_HISTORY = "home.retry.history"
    const val RETRY_ACTIVITY = "home.retry.activity"
}

@Composable
fun HomeRoute(
    state: OverviewUiState,
    onIntent: (OverviewIntent) -> Unit,
    initialScrollPosition: ScrollPositionPx = ScrollPositionPx(0),
    onScrollPositionChanged: (ScrollPositionPx) -> Unit = {},
    modifier: Modifier = Modifier,
    reserveDockClearance: Boolean = true,
) {
    val tokens = OpenLessTheme.tokens
    val scroll = rememberScrollState(initialScrollPosition.value)
    val currentScrollPositionChanged by rememberUpdatedState(onScrollPositionChanged)
    LaunchedEffect(scroll) {
        snapshotFlow { scroll.value }.collect { position ->
            currentScrollPositionChanged(ScrollPositionPx(position))
        }
    }
    val compactTitle by remember { derivedStateOf { scroll.value > 28 } }

    Box(
        modifier = modifier
            .fillMaxSize()
            .background(tokens.colors.canvas)
            .testTag(HomeRouteSemantics.ROOT),
    ) {
        Column(modifier = Modifier.fillMaxSize()) {
            if (compactTitle) {
                BasicText(
                    text = "Overview",
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(tokens.colors.glassContainer)
                        .testTag(HomeRouteSemantics.COMPACT_TITLE)
                        .semantics { heading() }
                        .padding(horizontal = tokens.spacing.page, vertical = 14.dp),
                    style = tokens.typography.navTitle,
                )
            }
            Column(
                modifier = Modifier
                    .weight(1f)
                    .verticalScroll(scroll)
                    .padding(horizontal = tokens.spacing.page, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.section),
            ) {
                BasicText(
                    text = "Overview",
                    modifier = Modifier
                        .testTag(HomeRouteSemantics.LARGE_TITLE)
                        .semantics { heading() },
                    style = tokens.typography.largeTitle,
                )
                HomeStatusCard(state, onIntent)
                OverviewRecordingCard(
                    state = state,
                    onIntent = onIntent,
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(tokens.colors.surface, tokens.shapes.card)
                        .border(1.dp, tokens.colors.outline, tokens.shapes.card)
                        .testTag(HomeRouteSemantics.RECORDING_CARD),
                )
                HomeHistoryCard(state.history, onIntent)
                HomeActivityCard(state.activity, onIntent)
                if (reserveDockClearance) Spacer(modifier = Modifier.height(tokens.spacing.dockClearance))
            }
        }
    }
}

internal fun homeStartupRetryIntent(backend: OverviewBackendState): OverviewIntent? =
    (backend as? OverviewBackendState.Error)
        ?.takeIf { it.canRetry }
        ?.let { OverviewIntent.RetryStartup }

@Composable
private fun HomeStatusCard(
    state: OverviewUiState,
    onIntent: (OverviewIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val status = when (val backend = state.backend) {
        OverviewBackendState.Connecting -> "Connecting to native data service…"
        is OverviewBackendState.Error -> overviewErrorDisplay(
            backend.message,
            "Native data service unavailable.",
        )
        is OverviewBackendState.Ready -> when (val distribution = state.distribution) {
            OverviewDistributionState.Unknown -> "Native status is being checked…"
            OverviewDistributionState.Ready -> "Native presentation service is ready."
            is OverviewDistributionState.Warning -> distribution.message
        }
    }
    val capture = when (val value = state.capture) {
        OverviewCaptureState.Connected -> "Recording controller connected"
        is OverviewCaptureState.Unavailable -> overviewErrorDisplay(
            value.reason,
            "Recording controller unavailable.",
        )
    }
    val retryIntent = homeStartupRetryIntent(state.backend)
    HomeCard(
        tag = HomeRouteSemantics.STATUS_CARD,
        contentDescription = "Native status",
    ) {
        BasicText("Status", style = tokens.typography.headline)
        BasicText(status, style = tokens.typography.body)
        BasicText(capture, style = tokens.typography.footnote)
        if (retryIntent != null) {
            OpenLessSemanticButton(
                label = "Retry startup",
                state = OpenLessComponentState(contentDescription = "Retry startup"),
                modifier = Modifier.testTag(HomeRouteSemantics.RETRY_STARTUP),
                onClick = { onIntent(retryIntent) },
            )
        }
    }
}

@Composable
private fun HomeHistoryCard(
    state: OverviewHistoryState,
    onIntent: (OverviewIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    HomeCard(tag = HomeRouteSemantics.HISTORY_CARD, contentDescription = "Retained records") {
        BasicText("Retained records", style = tokens.typography.headline)
        when (state) {
            OverviewHistoryState.Loading -> BasicText("Loading…", style = tokens.typography.footnote)
            is OverviewHistoryState.Loaded -> {
                BasicText(state.count.toString(), style = tokens.typography.largeTitle)
                OpenLessSemanticButton(
                    label = "Open history",
                    state = OpenLessComponentState(),
                    onClick = { onIntent(OverviewIntent.OpenHistory) },
                )
            }
            is OverviewHistoryState.Error -> {
                BasicText(
                    overviewErrorDisplay(state.message, "Retained records are unavailable."),
                    style = tokens.typography.footnote.copy(color = tokens.colors.error),
                )
                if (state.canRetry) {
                    OpenLessSemanticButton(
                        label = "Retry history",
                        state = OpenLessComponentState(contentDescription = "Retry history"),
                        modifier = Modifier.testTag(HomeRouteSemantics.RETRY_HISTORY),
                        onClick = { onIntent(OverviewIntent.RetryHistory) },
                    )
                }
            }
        }
    }
}

@Composable
private fun HomeActivityCard(
    state: OverviewActivityState,
    onIntent: (OverviewIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    HomeCard(tag = HomeRouteSemantics.ACTIVITY_CARD, contentDescription = "Today's activity") {
        BasicText("Today", style = tokens.typography.headline)
        when (state) {
            OverviewActivityState.Loading -> BasicText("Loading…", style = tokens.typography.footnote)
            OverviewActivityState.Empty -> BasicText("No recorded activity today", style = tokens.typography.footnote)
            is OverviewActivityState.Loaded -> BasicText(
                "${state.metrics.count} records · ${state.metrics.chars} characters · ${state.metrics.durationMs / 1000}s",
                style = tokens.typography.body,
            )
            is OverviewActivityState.Error -> {
                BasicText(
                    overviewErrorDisplay(state.message, "Today's activity is unavailable."),
                    style = tokens.typography.footnote.copy(color = tokens.colors.error),
                )
                if (state.canRetry) {
                    OpenLessSemanticButton(
                        label = "Retry activity",
                        state = OpenLessComponentState(contentDescription = "Retry activity"),
                        modifier = Modifier.testTag(HomeRouteSemantics.RETRY_ACTIVITY),
                        onClick = { onIntent(OverviewIntent.RetryActivity) },
                    )
                }
            }
        }
    }
}

@Composable
private fun HomeCard(
    tag: String,
    contentDescription: String,
    content: @Composable ColumnScope.() -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(tokens.colors.surface, tokens.shapes.card)
            .border(1.dp, tokens.colors.outline, tokens.shapes.card)
            .testTag(tag)
            .semantics { this.contentDescription = contentDescription }
            .padding(tokens.spacing.card),
        verticalArrangement = Arrangement.spacedBy(10.dp),
        content = content,
    )
}
