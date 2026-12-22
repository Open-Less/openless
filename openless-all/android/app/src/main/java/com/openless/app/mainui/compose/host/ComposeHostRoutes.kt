package com.openless.app.mainui.compose.host

import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.history.HistoryIntent
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryUiState
import com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.navigation.toFabRouteOrNull
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewCapabilityState
import com.openless.app.mainui.compose.overview.OverviewDistributionState
import com.openless.app.mainui.compose.overview.MAX_HISTORY_COUNT
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteIntent
import com.openless.app.mainui.components.StyleSection
import java.util.Locale

/** Root routes that are rendered by the production Compose host. */
data class ComposeHostRouteRegistration(
    val id: PrimaryRouteId,
    val bridgeRoute: String,
)

object ComposeHostRouteRegistry {
    val registrations: List<ComposeHostRouteRegistration> = listOf(
        ComposeHostRouteRegistration(PrimaryRouteId.HOME, "overview"),
        ComposeHostRouteRegistration(PrimaryRouteId.HISTORY, "history"),
        ComposeHostRouteRegistration(PrimaryRouteId.VOCABULARY, "vocabulary"),
        ComposeHostRouteRegistration(PrimaryRouteId.SETTINGS, "settings"),
        ComposeHostRouteRegistration(PrimaryRouteId.STYLES, "style"),
    )

    fun registrationFor(route: String): ComposeHostRouteRegistration? =
        registrations.firstOrNull { it.bridgeRoute == route.trim().lowercase(Locale.ROOT) }
}

internal fun scrollPositionForRoute(state: Issue14UiState): ScrollPositionPx =
    ScrollPositionPx(state.scrollPositions["${state.route}:${state.section}"]?.coerceAtLeast(0) ?: 0)

internal fun scrollPositionRestoreIntent(
    state: Issue14UiState,
    position: ScrollPositionPx,
): Issue14UiIntent.Restore = Issue14UiIntent.Restore(
    Issue14Restoration(
        route = state.route,
        section = state.section,
        scrollPositions = state.scrollPositions + (
            "${state.route}:${state.section}" to position.value
        ),
        backStack = state.backStack,
        uncertainMutation = state.uncertainMutation,
    ),
)

internal fun historyIntentForOverviewIntent(intent: OverviewIntent): HistoryIntent? = when (intent) {
    OverviewIntent.RetryHistory -> HistoryIntent.Retry
    else -> null
}

internal fun bridgeIntentForOverviewIntent(
    intent: OverviewIntent,
    section: String = "my-styles",
): Issue14UiIntent? = when (intent) {
    OverviewIntent.OpenSettings -> Issue14UiIntent.Navigate(route = "settings", section = section)
    OverviewIntent.RetryStartup,
    OverviewIntent.RetryHistory,
    OverviewIntent.RetryActivity,
    OverviewIntent.RequestMicrophonePermission,
    OverviewIntent.StartRecording,
    OverviewIntent.StopRecording,
    OverviewIntent.CancelRecording,
    is OverviewIntent.CopyResult,
    OverviewIntent.OpenHistory -> null
}

internal fun bridgeIntentForVocabularyIntent(intent: VocabularyRouteIntent): Issue14UiIntent? = when (intent) {
    VocabularyRouteIntent.Refresh -> Issue14UiIntent.RefreshVocabulary
    is VocabularyRouteIntent.ToggleEnabled ->
        Issue14UiIntent.SetVocabularyEnabled(intent.row.id, intent.row.enabled.not())
    VocabularyRouteIntent.Add,
    VocabularyRouteIntent.Menu,
    is VocabularyRouteIntent.SetFilter -> null
}

// Home cannot use the host-only exception that restarts a stopped adapter after onStart failed.
internal val ComposeHostState.canRetryHomeStartup: Boolean
    get() = hostError == null && bridge.connection == ConnectionState.FAILED && canRetryConnection &&
        primaryNavigation.route.id == PrimaryRouteId.HOME &&
        ComposeHostRouteRegistry.registrationFor(bridge.route)?.id == PrimaryRouteId.HOME &&
        !primaryNavigation.fabMenuOpen && historySecondary == null

internal fun overviewUiStateForHost(host: ComposeHostState, primary: Boolean): OverviewUiState {
    val state = host.bridge
    val backend = when (state.connection) {
        ConnectionState.READY -> state.capabilities?.let { OverviewBackendState.Ready(it) }
            ?: OverviewBackendState.Error("无法获取服务能力。", canRetry = false)
        ConnectionState.FAILED -> OverviewBackendState.Error(
            message = when (host.connectionNotice) {
                HostConnectionNotice.INCOMPATIBLE -> "当前服务不支持此操作。"
                HostConnectionNotice.UNCERTAIN -> "更改结果尚未确认，请重新连接后核对。"
                HostConnectionNotice.CLOSED -> "无法继续，请返回原界面。"
                else -> "数据服务暂时不可用。"
            },
            canRetry = primary && host.canRetryHomeStartup,
        )
        ConnectionState.IDLE,
        ConnectionState.CONNECTING -> OverviewBackendState.Connecting
    }
    val capability = (backend as? OverviewBackendState.Ready)?.let {
        if (it.capabilities.voice) OverviewCapabilityState.Available
        else OverviewCapabilityState.Unavailable("In-app dictation is unavailable.")
    } ?: OverviewCapabilityState.Unknown
    val distribution = (backend as? OverviewBackendState.Ready)?.let {
        if (it.capabilities.readyForDistribution) OverviewDistributionState.Ready
        else OverviewDistributionState.Warning("The native host is not ready for distribution.")
    } ?: OverviewDistributionState.Unknown
    return OverviewUiState(
        backend = backend,
        capability = capability,
        distribution = distribution,
        history = overviewHistoryStateForHost(host.history),
    )
}

private fun overviewHistoryStateForHost(history: HistoryUiState): OverviewHistoryState =
    when (val phase = history.listPhase) {
        HistoryListPhase.InitialLoading,
        is HistoryListPhase.PageLoading,
        is HistoryListPhase.Retrying -> OverviewHistoryState.Loading
        HistoryListPhase.Empty,
        HistoryListPhase.Ready -> overviewHistoryStateForHostTotal(history.total)
        is HistoryListPhase.Error -> OverviewHistoryState.Error(
            message = phase.message,
            canRetry = phase.retryable,
        )
    }

internal fun overviewHistoryStateForHostTotal(total: Int): OverviewHistoryState {
    val count = total.toLong()
    return if (count in 0..MAX_HISTORY_COUNT) {
        OverviewHistoryState.Loaded(count)
    } else {
        OverviewHistoryState.Error("Retained record count is unavailable.", canRetry = false)
    }
}

internal fun primaryNavigationRouteForBridge(state: Issue14UiState): PrimaryNavigationRoute = when {
    state.route.equals("overview", ignoreCase = true) -> PrimaryNavigationRoute.Home
    state.route.equals("history", ignoreCase = true) -> PrimaryNavigationRoute.History(
        section = styleSectionForBridge(state.section),
    )
    state.route.equals("vocabulary", ignoreCase = true) -> PrimaryNavigationRoute.Vocabulary
    state.route.equals("settings", ignoreCase = true) -> PrimaryNavigationRoute.Settings
    state.route.equals("style", ignoreCase = true) -> PrimaryNavigationRoute.Styles(
        section = styleSectionForBridge(state.section),
    )
    else -> PrimaryNavigationRoute.Home
}

internal fun primaryNavigationStateForBridge(
    bridge: Issue14UiState,
    current: com.openless.app.mainui.compose.navigation.PrimaryNavigationState,
): com.openless.app.mainui.compose.navigation.PrimaryNavigationState {
    val route = primaryNavigationRouteForBridge(bridge)
    return current.copy(
        route = route,
        activeFabRoute = route.toFabRouteOrNull(),
        fabMenuOpen = current.fabMenuOpen,
        backStack = bridge.backStack.mapNotNull(::primaryNavigationRouteForBridgeKey),
    )
}

private fun primaryNavigationRouteForBridgeKey(key: String): PrimaryNavigationRoute? {
    val parts = key.split(':', limit = 2)
    val route = parts.firstOrNull()?.trim()?.lowercase(Locale.ROOT) ?: return null
    if (route !in setOf("overview", "history", "vocabulary", "settings", "style")) return null
    return primaryNavigationRouteForBridge(
        Issue14UiState(
            route = route,
            section = parts.getOrNull(1)?.trim()?.lowercase(Locale.ROOT) ?: "my-styles",
        ),
    )
}

internal fun bridgeIntentForPrimaryRoute(route: PrimaryNavigationRoute): Issue14UiIntent? = when (route) {
    PrimaryNavigationRoute.Home -> Issue14UiIntent.Navigate("overview")
    is PrimaryNavigationRoute.History -> Issue14UiIntent.Navigate("history", route.section.bridgeValue())
    PrimaryNavigationRoute.Vocabulary -> Issue14UiIntent.Navigate("vocabulary")
    PrimaryNavigationRoute.Settings -> Issue14UiIntent.Navigate("settings")
    is PrimaryNavigationRoute.Styles -> Issue14UiIntent.Navigate("style", route.section.bridgeValue())
}

private fun styleSectionForBridge(value: String): StyleSection = when (value.lowercase(Locale.ROOT)) {
    "marketplace" -> StyleSection.MARKETPLACE
    "translation" -> StyleSection.TRANSLATION
    else -> StyleSection.MY_STYLES
}

private fun StyleSection.bridgeValue(): String = when (this) {
    StyleSection.MY_STYLES -> "my-styles"
    StyleSection.MARKETPLACE -> "marketplace"
    StyleSection.TRANSLATION -> "translation"
}
