package com.openless.app.mainui.compose.overview

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.foundation.OpenLessComponentState
import com.openless.app.mainui.compose.foundation.OpenLessSemanticAction
import com.openless.app.mainui.compose.foundation.OpenLessTheme

@Composable
fun OverviewScreen(
    state: OverviewUiState,
    onIntent: (OverviewIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(tokens.colors.canvas)
            .padding(tokens.spacing.page)
            .testTag("overview.screen"),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.section),
    ) {
        BasicText(
            "Overview",
            modifier = Modifier.semantics { heading() },
            style = tokens.typography.heading,
        )
        when (val backend = state.backend) {
            OverviewBackendState.Connecting -> OverviewCard { BasicText("Connecting to native data service…", style = tokens.typography.body) }
            is OverviewBackendState.Error -> OverviewCard {
                BasicText(
                    overviewErrorDisplay(backend.message, "Native data service unavailable."),
                    style = tokens.typography.body,
                )
                if (backend.canRetry) Action("Retry startup", "overview.retry.startup", onIntent, OverviewIntent.RetryStartup)
            }
            is OverviewBackendState.Ready -> {
                when (val distribution = state.distribution) {
                    OverviewDistributionState.Unknown, OverviewDistributionState.Ready -> Unit
                    is OverviewDistributionState.Warning -> OverviewCard {
                        BasicText(distribution.message, style = tokens.typography.secondary)
                    }
                }
            }
        }
        OverviewRecordingCard(state = state, onIntent = onIntent, modifier = Modifier
            .background(tokens.colors.surface, tokens.shapes.card)
            .border(1.dp, tokens.colors.outline, tokens.shapes.card))
        OverviewHistory(state.history, onIntent)
        OverviewActivity(state.activity, onIntent)
        if (state.backend is OverviewBackendState.Ready && state.capability is OverviewCapabilityState.Unavailable) {
            OverviewCard {
                BasicText(
                    overviewErrorDisplay(state.capability.reason, "In-app dictation is unavailable."),
                    style = tokens.typography.secondary,
                )
            }
        }
    }
}

@Composable
private fun OverviewHistory(state: OverviewHistoryState, onIntent: (OverviewIntent) -> Unit) {
    val tokens = OpenLessTheme.tokens
    OverviewCard {
        BasicText("Retained records", style = tokens.typography.body)
        when (state) {
            OverviewHistoryState.Loading -> BasicText("Loading…", style = tokens.typography.secondary)
            is OverviewHistoryState.Loaded -> {
                BasicText(state.count.toString(), style = tokens.typography.heading)
                Action("Open history", "overview.open.history", onIntent, OverviewIntent.OpenHistory)
            }
            is OverviewHistoryState.Error -> {
                BasicText(
                    overviewErrorDisplay(state.message, "Retained records are unavailable."),
                    style = tokens.typography.secondary,
                )
                if (state.canRetry) Action("Retry history", "overview.retry.history", onIntent, OverviewIntent.RetryHistory)
            }
        }
    }
}

@Composable
private fun OverviewActivity(state: OverviewActivityState, onIntent: (OverviewIntent) -> Unit) {
    val tokens = OpenLessTheme.tokens
    OverviewCard {
        BasicText("Today", style = tokens.typography.body)
        when (state) {
            OverviewActivityState.Loading -> BasicText("Loading…", style = tokens.typography.secondary)
            OverviewActivityState.Empty -> BasicText("No recorded activity today", style = tokens.typography.secondary)
            is OverviewActivityState.Loaded -> BasicText(
                "${state.metrics.count} records · ${state.metrics.chars} characters · ${state.metrics.durationMs / 1000}s",
                style = tokens.typography.secondary,
            )
            is OverviewActivityState.Error -> {
                BasicText(
                    overviewErrorDisplay(state.message, "Today's activity is unavailable."),
                    style = tokens.typography.secondary,
                )
                if (state.canRetry) Action("Retry activity", "overview.retry.activity", onIntent, OverviewIntent.RetryActivity)
            }
        }
    }
}

@Composable
private fun OverviewCard(content: @Composable ColumnScope.() -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(tokens.colors.surface, tokens.shapes.card)
            .border(1.dp, tokens.colors.outline, tokens.shapes.card)
            .padding(tokens.spacing.card),
        verticalArrangement = Arrangement.spacedBy(10.dp),
        content = content,
    )
}

@Composable
private fun Action(
    label: String,
    tag: String,
    onIntent: (OverviewIntent) -> Unit,
    intent: OverviewIntent,
) {
    OpenLessSemanticAction(
        label = label,
        state = OpenLessComponentState(),
        modifier = Modifier.testTag(tag),
        onClick = { onIntent(intent) },
    )
}