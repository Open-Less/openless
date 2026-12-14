package com.openless.app.mainui.compose.host

import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiError
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewCapabilityState
import com.openless.app.mainui.compose.overview.OverviewDistributionState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteIntent
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute
import com.openless.app.mainui.components.StyleSection
import java.util.Locale
/** The typed root routes owned by the Compose host; other destinations stay on the shell fallback. */
data class ComposeHostRouteRegistration(
    val id: PrimaryRouteId,
    val bridgeRoute: String,
)

object ComposeHostRouteRegistry {
    val registrations: List<ComposeHostRouteRegistration> = listOf(
        ComposeHostRouteRegistration(PrimaryRouteId.HOME, "overview"),
        ComposeHostRouteRegistration(PrimaryRouteId.VOCABULARY, "vocabulary"),
        ComposeHostRouteRegistration(PrimaryRouteId.STYLES, "style"),
        ComposeHostRouteRegistration(PrimaryRouteId.SETTINGS, "settings"),
    )

    fun registrationFor(route: String): ComposeHostRouteRegistration? =
        registrations.firstOrNull { it.bridgeRoute == route.trim().lowercase(Locale.ROOT) }
}



internal fun bridgeIntentForOverviewIntent(
    intent: OverviewIntent,
    section: String = "my-styles",
): Issue14UiIntent? = when (intent) {
    OverviewIntent.RetryStartup -> Issue14UiIntent.RetryStartup
    OverviewIntent.OpenHistory -> Issue14UiIntent.Navigate(route = "history", section = section)
    OverviewIntent.OpenSettings -> Issue14UiIntent.Navigate(route = "settings", section = section)
    OverviewIntent.RetryHistory,
    OverviewIntent.RetryActivity,
    OverviewIntent.RequestMicrophonePermission,
    OverviewIntent.StartRecording,
    OverviewIntent.StopRecording,
    OverviewIntent.CancelRecording,
    is OverviewIntent.CopyResult -> null
}

internal fun bridgeIntentForVocabularyIntent(intent: VocabularyRouteIntent): Issue14UiIntent? = when (intent) {
    VocabularyRouteIntent.Refresh -> Issue14UiIntent.RefreshVocabulary
    is VocabularyRouteIntent.ToggleEnabled ->
        Issue14UiIntent.SetVocabularyEnabled(intent.row.id, intent.row.enabled.not())
    VocabularyRouteIntent.Add,
    VocabularyRouteIntent.Menu,
    is VocabularyRouteIntent.SetFilter -> null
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

/** Maps the bridge's typed state into the HomeRoute's independent typed state. */
internal fun overviewUiStateForBridge(state: Issue14UiState): OverviewUiState {
    val backend = when (state.connection) {
        ConnectionState.READY -> state.capabilities?.let { OverviewBackendState.Ready(it) }
            ?: OverviewBackendState.Error("Native capabilities are unavailable.")
        ConnectionState.FAILED -> OverviewBackendState.Error(issue14ErrorMessage(state.error))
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
    )
}

private fun issue14ErrorMessage(error: Issue14UiError?): String = when (error) {
    Issue14UiError.NativeUnavailable -> "Native data service unavailable."
    is Issue14UiError.ContractViolation -> error.detail
    is Issue14UiError.ExecutorRejected -> error.detail
    is Issue14UiError.OperationFailed -> error.detail
    Issue14UiError.MutationUncertain -> "Refresh before retrying an uncertain mutation."
    null -> "Native data service unavailable."
}
/** Maps the complete bridge route surface to the typed primary-navigation identity. */
internal fun primaryNavigationRouteForBridge(state: Issue14UiState): PrimaryNavigationRoute = when {
    state.route.equals("settings", ignoreCase = true) -> PrimaryNavigationRoute.Settings
    state.route.equals("style", ignoreCase = true) -> PrimaryNavigationRoute.Styles(
        styleSectionForBridge(state.section),
    )
    state.route.equals("history", ignoreCase = true) -> PrimaryNavigationRoute.History(
        styleSectionForBridge(state.section),
    )
    state.route.equals("vocabulary", ignoreCase = true) -> PrimaryNavigationRoute.Vocabulary
    else -> PrimaryNavigationRoute.Home
}

/** Serialize a typed navigation result only at the host/bridge boundary. */
internal fun bridgeIntentForPrimaryRoute(route: PrimaryNavigationRoute): Issue14UiIntent = when (route) {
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
