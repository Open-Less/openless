package com.openless.app.mainui.compose.routes.home

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.testTag
import com.openless.app.mainui.compose.designsystem.OpenLessBrandBar
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.overview.OverviewActivityState
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewCapabilityState
import com.openless.app.mainui.compose.overview.OverviewDistributionState
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.overview.overviewErrorDisplay

/** Stable semantics for the P01 overview root route. */
object HomeRouteSemantics {
    const val ROOT = "home.route"
    const val BRAND = "home.brand"
    const val HERO = "home.hero"
    const val STAGE = "home.hero.stage"
    const val PAGES = "home.hero.pages"
    const val AVAILABILITY = "home.availability"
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
    Column(modifier.fillMaxSize().testTag(HomeRouteSemantics.ROOT)) {
        OpenLessBrandBar(Modifier.testTag(HomeRouteSemantics.BRAND))
        Column(
            modifier = Modifier
                .weight(1f)
                .verticalScroll(scroll)
                .padding(top = 4.dp, bottom = 12.dp),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.section),
        ) {
            HomePosters()
            HomeAvailability(state, onIntent)
            HomeHistoryCard(state.history, onIntent)
            HomeActivityCard(state.activity, onIntent)
            if (reserveDockClearance) Spacer(modifier = Modifier.height(tokens.spacing.dockClearance))
        }
    }
}

internal fun homeStartupRetryIntent(backend: OverviewBackendState): OverviewIntent? =
    (backend as? OverviewBackendState.Error)
        ?.takeIf { it.canRetry }
        ?.let { OverviewIntent.RetryStartup }

/** Only actionable or degraded states belong here; the recording owner handles capture. */
@Composable
private fun HomeAvailability(state: OverviewUiState, onIntent: (OverviewIntent) -> Unit) {
    val startup = state.backend as? OverviewBackendState.Error
    val voice = state.capability as? OverviewCapabilityState.Unavailable
    val limited = state.distribution is OverviewDistributionState.Warning
    if (startup == null && voice == null && !limited) return

    val tokens = OpenLessTheme.tokens
    Column(
        Modifier.fillMaxWidth().testTag(HomeRouteSemantics.AVAILABILITY),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val warning = tokens.typography.footnote.copy(color = tokens.colors.error)
        if (startup != null) {
            val message = overviewErrorDisplay(startup.message, "请稍后再试。")
            BasicText("暂时无法加载概览：$message", style = warning)
            homeStartupRetryIntent(startup)?.let { retry ->
                OpenLessSemanticButton(
                    label = "重新加载概览",
                    modifier = Modifier.testTag(HomeRouteSemantics.RETRY_STARTUP),
                    onClick = { onIntent(retry) },
                )
            }
        }
        if (voice != null) {
            BasicText("语音输入不可用：${overviewErrorDisplay(voice.reason, "请检查语音设置。")}", style = warning)
        }
        if (limited) BasicText("此版本尚未就绪，部分功能可能不可用。", style = warning)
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
