package com.openless.app.mainui.compose.routes.home

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessBrandBar
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessEmptyState
import com.openless.app.mainui.compose.designsystem.OpenLessGlyph
import com.openless.app.mainui.compose.designsystem.OpenLessHomeShortcutCard
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessStatistic
import com.openless.app.mainui.compose.designsystem.OpenLessStatisticsCard
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewCapabilityState
import com.openless.app.mainui.compose.overview.OverviewDistributionState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewShortcutDestination
import com.openless.app.mainui.compose.overview.OverviewStatisticsState
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.overview.overviewErrorDisplay
import com.openless.app.mainui.compose.overview.overviewStatisticsState

/** Stable semantics for the P01 overview root route. */
object HomeRouteSemantics {
    const val ROOT = "home.route"
    const val BRAND = "home.brand"
    const val HERO = "home.hero"
    const val STAGE = "home.hero.stage"
    const val PAGES = "home.hero.pages"
    const val AVAILABILITY = "home.availability"
    const val STATISTICS_CARD = "home.statistics.card"
    const val STATISTICS_EMPTY = "home.statistics.empty"
    const val STATISTICS_UNAVAILABLE = "home.statistics.unavailable"
    const val SHORTCUTS = "home.shortcuts"
    const val RETRY_STARTUP = "home.retry.startup"
    const val RETRY_HISTORY = "home.retry.history"

    fun shortcut(destination: OverviewShortcutDestination): String =
        "home.shortcut.${destination.stableId}"
}

@Composable
fun HomeRoute(
    state: OverviewUiState,
    onIntent: (OverviewIntent) -> Unit,
    onShortcut: (OverviewShortcutDestination) -> Unit = {},
    initialScrollPosition: ScrollPositionPx = ScrollPositionPx(0),
    onScrollPositionChanged: (ScrollPositionPx) -> Unit = {},
    modifier: Modifier = Modifier,
    reserveDockClearance: Boolean = true,
    shortcutOwner: Any? = Unit,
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
            HomeStatistics(state, onIntent, onShortcut, shortcutOwner)
            // Both clickable and ButtonCore dispatch through mutable callbacks. Retained
            // actions must keep their old nodes, not follow a new foreground binding.
            key(shortcutOwner) { HomeShortcutGrid(onShortcut) }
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
            val message = overviewErrorDisplay(startup.message, "数据服务不可用。")
            BasicText("无法加载概览：$message", style = warning)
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

/**
 * P01 lower half: one statistics card with three equal columns. Only the retained-record
 * column has an authoritative snapshot; lifetime characters and saved time stay visibly
 * unavailable rather than borrowing today's row or the wireframe sample values.
 */
@Composable
private fun HomeStatistics(
    state: OverviewUiState,
    onIntent: (OverviewIntent) -> Unit,
    onShortcut: (OverviewShortcutDestination) -> Unit,
    shortcutOwner: Any?,
) {
    when (val statistics = overviewStatisticsState(state)) {
        OverviewStatisticsState.Loading -> OpenLessStatisticsCard(
            statistics = homeStatisticsColumns(null, loading = true),
            onClick = { onIntent(OverviewIntent.OpenHistory) },
            modifier = Modifier.testTag(HomeRouteSemantics.STATISTICS_CARD),
        )
        is OverviewStatisticsState.Error -> HomeStatisticsUnavailable(statistics, onIntent)
        OverviewStatisticsState.FirstUse -> {
            // The fork grows from zero on entry. Keep the measured space across a
            // button rebind so a transient smaller scroll range cannot clamp HOME.
            val space = remember(LocalDensity.current, OpenLessTheme.tokens.typography) {
                var width = -1
                var height = 0
                Modifier.layout { measurable, constraints ->
                    val child = measurable.measure(constraints)
                    if (width != constraints.maxWidth) height = 0
                    width = constraints.maxWidth
                    height = maxOf(height, child.height).coerceAtMost(constraints.maxHeight)
                    layout(child.width, height) { child.place(0, 0) }
                }
            }
            key(shortcutOwner) {
                OpenLessEmptyState(
                    title = "还没有输入数据",
                    iconName = "chart-column",
                    actionLabel = "开始使用",
                    onAction = rememberFirstUseAction(onShortcut),
                    modifier = space.testTag(HomeRouteSemantics.STATISTICS_EMPTY),
                )
            }
        }
        is OverviewStatisticsState.Loaded -> OpenLessStatisticsCard(
            statistics = homeStatisticsColumns(statistics.statistics.records),
            onClick = { onIntent(OverviewIntent.OpenHistory) },
            modifier = Modifier.testTag(HomeRouteSemantics.STATISTICS_CARD),
        )
    }
}

// The grid's Installation action remains valid when the empty state disappears.
@Composable
internal fun rememberFirstUseAction(onShortcut: (OverviewShortcutDestination) -> Unit): () -> Unit {
    val current = remember { mutableStateOf(true) }
    DisposableEffect(current) { onDispose { current.value = false } }
    return { if (current.value) onShortcut(OverviewShortcutDestination.Installation) }
}

private fun homeStatisticsColumns(records: Long?, loading: Boolean = false): List<OpenLessStatistic> = listOf(
    OpenLessStatistic(label = "输入总字数", value = null, unit = "字", loading = loading),
    OpenLessStatistic(label = "累计记录", value = records, unit = "条", loading = loading),
    OpenLessStatistic(label = "节省时间", value = null, unit = "分钟", loading = loading),
)

@Composable
private fun HomeStatisticsUnavailable(
    state: OverviewStatisticsState.Error,
    onIntent: (OverviewIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        Modifier.fillMaxWidth().testTag(HomeRouteSemantics.STATISTICS_UNAVAILABLE),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        BasicText(
            overviewErrorDisplay(state.message, "统计数据暂不可用。"),
            style = tokens.typography.footnote.copy(color = tokens.colors.error),
        )
        if (state.canRetry) {
            OpenLessSemanticButton(
                label = "重新加载统计",
                state = OpenLessComponentState(contentDescription = "重新加载统计"),
                modifier = Modifier.testTag(HomeRouteSemantics.RETRY_HISTORY),
                onClick = { onIntent(OverviewIntent.RetryHistory) },
            )
        }
    }
}

/** P01 settings group: four independent shortcut cards in a two-column grid. */
@Composable
private fun HomeShortcutGrid(onShortcut: (OverviewShortcutDestination) -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(
        Modifier.fillMaxWidth().testTag(HomeRouteSemantics.SHORTCUTS),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        BasicText(
            "设置",
            style = tokens.typography.subhead.copy(
                color = tokens.colors.contentSecondary,
                fontWeight = FontWeight.Medium,
            ),
            modifier = Modifier.padding(start = 6.dp),
        )
        OverviewShortcutDestination.entries.chunked(2).forEach { row ->
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                row.forEach { destination ->
                    OpenLessHomeShortcutCard(
                        label = homeShortcutLabel(destination),
                        icon = { tint -> OpenLessGlyph(homeShortcutIcon(destination), 24.dp, tint) },
                        onClick = { onShortcut(destination) },
                        modifier = Modifier.weight(1f).testTag(HomeRouteSemantics.shortcut(destination)),
                    )
                }
            }
        }
    }
}

internal fun homeShortcutLabel(destination: OverviewShortcutDestination): String = when (destination) {
    OverviewShortcutDestination.SpeechMethod -> "语音设置"
    OverviewShortcutDestination.KeyboardPrefs -> "键盘设置"
    OverviewShortcutDestination.TypingPrefs -> "打字设置"
    OverviewShortcutDestination.Installation -> "添加键盘"
}

/** Fork Lucide ids for the wireframe shortcut glyphs; keyboardPlus resolves to add-circle. */
internal fun homeShortcutIcon(destination: OverviewShortcutDestination): String = when (destination) {
    OverviewShortcutDestination.SpeechMethod -> "mic"
    OverviewShortcutDestination.KeyboardPrefs -> "keyboard"
    OverviewShortcutDestination.TypingPrefs -> "pencil"
    OverviewShortcutDestination.Installation -> "circle-plus"
}
