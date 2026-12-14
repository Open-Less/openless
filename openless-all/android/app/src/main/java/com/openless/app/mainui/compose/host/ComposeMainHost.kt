package com.openless.app.mainui.compose.host

import android.content.Context
import com.openless.app.mainui.compose.bridge.GatewayIssue14NativePort
import com.openless.app.mainui.compose.bridge.Issue14LifecycleAdapter
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.LifecycleState
import com.openless.app.mainui.compose.bridge.MutationState
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState
import com.openless.app.mainui.compose.routes.settings.SettingsRouteEffect
import com.openless.app.mainui.compose.routes.settings.SettingsRouteIntent
import com.openless.app.mainui.compose.routes.settings.SettingsRouteState
import com.openless.app.mainui.compose.routes.settings.SettingsRouteLoad
import com.openless.app.mainui.compose.routes.styles.StyleRouteEffect
import com.openless.app.mainui.compose.routes.styles.StyleRouteIntent
import com.openless.app.mainui.compose.routes.styles.StyleRouteState
import com.openless.app.mainui.core.NativeUiGateway
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.mutableStateOf

sealed interface ComposeHostIntent {
    data object Retry : ComposeHostIntent
    data object ReturnToViews : ComposeHostIntent
    data object DismissMigrationNotice : ComposeHostIntent
    data class Overview(val value: OverviewIntent) : ComposeHostIntent
    data class Vocabulary(val value: VocabularyRouteIntent) : ComposeHostIntent
    data class PrimaryNavigation(val value: PrimaryNavigationIntent) : ComposeHostIntent
    data class Style(val value: StyleRouteIntent) : ComposeHostIntent
    data class Settings(val value: SettingsRouteIntent) : ComposeHostIntent
    data class Bridge(val value: Issue14UiIntent) : ComposeHostIntent
}

data class ComposeHostState(
    val bridge: Issue14UiState = Issue14UiState(),
    val overview: com.openless.app.mainui.compose.overview.OverviewUiState =
        overviewUiStateForBridge(bridge),
    val primaryNavigation: PrimaryNavigationState = PrimaryNavigationState.initial(),
    val style: StyleRouteState = StyleRouteState.initial(),
    val settings: SettingsRouteState = SettingsRouteState.initial(),
    val hostError: String? = null,
    val migrationNotice: String? = null,
    val nativeControlsUnavailableNotice: String =
        "Recording, microphone permission, and overlay controls are unavailable in this shell candidate. Return to Views for the existing native surface.",
)

/** Owns only the Compose candidate's lifecycle-bound typed presentation adapter. */
class ComposeMainHost(
    context: Context,
    gateway: NativeUiGateway,
    private val initialRestoration: Issue14Restoration,
    private val initialStyleRestoration: ComposeActivityRestoration? = null,
    initialMigrationNotice: String? = null,
    private val onReturnToViews: (String) -> Unit,
    private val onOverviewIntent: (OverviewIntent) -> Unit = {},
    private val onVocabularyIntent: (VocabularyRouteIntent) -> Unit = {},
    private val onStyleIntent: (StyleRouteIntent) -> Unit = {},
    private val onSettingsIntent: (SettingsRouteIntent) -> Unit = {},
    private val onStyleEffect: (StyleRouteEffect) -> Unit = {},
    private val onSettingsEffect: (SettingsRouteEffect) -> Unit = {},
) : AutoCloseable {
    private val normalizedInitialRestoration = composeRestorationForInitialFrame(
        initialRestoration,
        initialStyleRestoration,
    )
    private val stateHolder: MutableState<ComposeHostState> = mutableStateOf(
        composeHostStateForInitialFrame(initialRestoration, initialMigrationNotice, normalizedInitialRestoration),
    )
    private val adapter = Issue14LifecycleAdapter(
        context = context.applicationContext,
        port = GatewayIssue14NativePort(gateway),
        stateSink = { next ->
            val previousBridge = stateHolder.value.bridge
            val previousRoute = previousBridge.route
            val previousSection = previousBridge.section
            val routeChanged = !previousRoute.equals(next.route, ignoreCase = true) ||
                !previousSection.equals(next.section, ignoreCase = true)
            stateHolder.value = stateHolder.value.copy(
                bridge = next,
                overview = overviewUiStateForBridge(next),
                primaryNavigation = stateHolder.value.primaryNavigation.copy(
                    route = primaryNavigationRouteForBridge(next),
                    backStack = next.backStack.map { key ->
                        val parts = key.split(':', limit = 2)
                        primaryNavigationRouteForBridge(
                            Issue14UiState(
                                route = parts.firstOrNull().orEmpty(),
                                section = parts.getOrNull(1).orEmpty(),
                            ),
                        )
                    },
                    fabMenuOpen = if (routeChanged) false else stateHolder.value.primaryNavigation.fabMenuOpen,
                ),

            )
            if (shouldActivateRegisteredRoute(previousBridge, next)) {
                activateRegisteredRoute(next.route)
            }
        },
    )
    private val restorationLedger = ComposeHostRestorationLedger(
        ComposeActivityRestoration.toCompose(
            Issue14Restoration(
                route = normalizedInitialRestoration.route.lowercase(),
                section = normalizedInitialRestoration.section.lowercase().replace('_', '-'),
                scrollPositions = normalizedInitialRestoration.scrollPositions.mapKeys { (key, _) ->
                    key.lowercase().replace('_', '-')
                },
                backStack = normalizedInitialRestoration.backStack.map { it.lowercase().replace('_', '-') },
                uncertainMutation = normalizedInitialRestoration.uncertainMutation,
            ),
        ),
    )
    private var started = false
    private var closed = false

    val state: ComposeHostState get() = stateHolder.value

    fun onStart() {
        if (closed || started) return
        started = true
        try {
            reconcileStoppedSettingsSave()
            adapter.onStart()
            adapter.dispatch(Issue14UiIntent.Restore(restorationLedger.forStart()))
            stateHolder.value = stateHolder.value.afterSuccessfulStart()
        } catch (error: Throwable) {
            val stopFailure = runCatching { adapter.onStop() }.exceptionOrNull()
            val closeFailure = if (stopFailure != null) closeAdapterWithFallback() else null
            started = false
            if (stopFailure != null) {
                restorationLedger.capture(restorationLedger.current.copy(uncertainMutation = true))
            }
            if (!canRetryAfterStartFailure(stopFailure)) closed = true
            stateHolder.value = stateHolder.value.copy(
                hostError = diagnostic(error, closeFailure ?: stopFailure),
            )
        }
    }

    fun onStop() {
        if (!started) return
        val restorationFailure = captureTrustedActiveRestoration()
        started = false
        try {
            adapter.onStop()
            restorationLedger.capture(snapshot())
        } catch (error: Throwable) {
            val closeFailure = closeAdapterWithFallback()
            restorationLedger.capture(restorationLedger.current.copy(uncertainMutation = true))
            if (shouldFailClosedAfterStopFailure(error)) closed = true
            stateHolder.value = stateHolder.value.copy(
                hostError = diagnostic(error, closeFailure, restorationFailure),
            )
        }
    }

    fun reconcileStoppedSettingsSave() {
        val settings = state.settings
        if (settings.feedback is com.openless.app.mainui.compose.routes.settings.SettingsRouteFeedback.Saving &&
            settings.pendingSave != null
        ) {
            dispatch(ComposeHostIntent.Settings(
                SettingsRouteIntent.SaveFailed(
                    generation = settings.pendingSave.generation,
                    failure = com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Uncertain(
                        "Settings save was interrupted before its outcome was delivered.",
                    ),
                ),
            ))
        }
    }

    /**
     * True while a dispatched settings save has no confirmed outcome: still saving, or
     * already reconciled as uncertain. A host switch must not read this boundary as
     * "nothing was ever written".
     */
    fun hasUnresolvedSettingsSave(): Boolean {
        val settings = state.settings
        return settings.pendingSave != null ||
            settings.feedback is com.openless.app.mainui.compose.routes.settings.SettingsRouteFeedback.Uncertain
    }

    fun dispatch(intent: ComposeHostIntent) {
        if (closed && !allowsClosedHostIntent(intent)) return
        when (intent) {
            ComposeHostIntent.Retry -> {
                stateHolder.value = stateHolder.value.copy(hostError = null)
                if (started) {
                    val restorationFailure = captureTrustedActiveRestoration()
                    try {
                        adapter.dispatch(Issue14UiIntent.RetryStartup)
                    } catch (error: Throwable) {
                        failClosedAfterAdapterFailure(error, restorationFailure)
                    }
                } else {
                    onStart()
                }
            }
            ComposeHostIntent.ReturnToViews -> onReturnToViews(state.hostError ?: "Explicit candidate rollback")
            ComposeHostIntent.DismissMigrationNotice -> stateHolder.value = stateHolder.value.copy(migrationNotice = null)
            is ComposeHostIntent.Overview -> {
                onOverviewIntent(intent.value)
                bridgeIntentForOverviewIntent(intent.value, state.bridge.section)?.let(adapter::dispatch)
            }
            is ComposeHostIntent.Vocabulary -> {
                onVocabularyIntent(intent.value)
                bridgeIntentForVocabularyIntent(intent.value)?.let(adapter::dispatch)
            }
            is ComposeHostIntent.PrimaryNavigation -> {
                val previous = state.primaryNavigation
                val reduction = com.openless.app.mainui.compose.navigation.reducePrimaryNavigation(
                    previous,
                    intent.value,
                )
                stateHolder.value = stateHolder.value.copy(primaryNavigation = reduction.state)
                if (reduction.consumed &&
                    (reduction.state.route != previous.route ||
                        intent.value is PrimaryNavigationIntent.Back)
                ) {
                    dispatchPrimaryRoute(reduction.state)
                }
            }
            is ComposeHostIntent.Style -> {
                onStyleIntent(intent.value)
                val reduction = com.openless.app.mainui.compose.routes.styles.reduceStyleRoute(
                    state.style,
                    intent.value,
                )
                stateHolder.value = stateHolder.value.copy(style = reduction.state)
                reduction.effect?.let(onStyleEffect)
            }
            is ComposeHostIntent.Settings -> {
                onSettingsIntent(intent.value)
                val reduction = com.openless.app.mainui.compose.routes.settings.reduceSettingsRoute(
                    state.settings,
                    intent.value,
                )
                stateHolder.value = stateHolder.value.copy(settings = reduction.state)
                reduction.effect?.let(onSettingsEffect)
            }
            is ComposeHostIntent.Bridge -> adapter.dispatch(intent.value)
        }
    }

    fun showMigrationNotice() {
        if (!closed) stateHolder.value = stateHolder.value.copy(
            migrationNotice = "Voice edit is being migrated. No external text will be read, replaced, or written.",
        )
    }

    /** External NativeEntryPoints replace the route without creating navigation history. */
    fun replaceRoute(route: String, section: String) {
        if (closed) return
        val current = state.bridge
        val replacement = Issue14Restoration(
            route = route,
            section = section,
            scrollPositions = current.scrollPositions,
            backStack = current.backStack,
            uncertainMutation = current.uncertainMutation,
        )
        if (started) {
            adapter.dispatch(Issue14UiIntent.Restore(replacement))
        } else {
            restorationLedger.capture(replacement)
        }
    }

    fun handleBack(): Boolean {
        if (state.bridge.mutation == MutationState.IN_FLIGHT) return true
        val currentNavigation = state.primaryNavigation
        val reduction = com.openless.app.mainui.compose.navigation.reducePrimaryNavigation(
            currentNavigation,
            PrimaryNavigationIntent.Back,
        )
        if (!reduction.consumed) return false
        val next = if (currentNavigation.backStack.isEmpty() &&
            currentNavigation.route is com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute.Styles
        ) {
            reduction.state.copy(
                route = com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute.Home,
            )
        } else {
            reduction.state
        }
        stateHolder.value = stateHolder.value.copy(primaryNavigation = next)
        val destinationStyleSection = (next.route as?
            com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute.Styles)?.section
        dispatchPrimaryRoute(next, destinationStyleSection?.let { styleSectionBridgeValue(it) })
        return true
    }

    fun saveRestoration(): Issue14Restoration {
        if (started) restorationLedger.capture(snapshot())
        return restorationLedger.current
    }

    fun savePresentationRestoration(): ComposeActivityRestoration {
        val bridgeRestoration = saveRestoration()
        return ComposeActivityRestoration.from(bridgeRestoration).copy(
            uncertainMutation = bridgeRestoration.uncertainMutation ||
                hasUnresolvedSettingsSave(),
            styleQuery = state.style.query,
            styleEditMode = state.style.editMode,
            activeStyleId = state.style.activeStyleId,
            settingsQuery = state.settings.query,
            settingsSnapshot = (state.settings.load as? com.openless.app.mainui.compose.routes.settings.SettingsRouteLoad.Ready)
                ?.snapshot,
            settingsDraft = state.settings.draft,
            settingsPendingSave = state.settings.pendingSave,
        )
    }

    override fun close() {
        if (closed) return
        val wasStarted = started
        started = false
        val closeFailure = closeAdapterWithFallback()
        val outcome = closeOutcome(wasStarted, closeFailure == null)
        closed = outcome.closed
        val snapshotFailure = if (outcome.captureSnapshot) {
            runCatching { restorationLedger.capture(snapshot()) }.exceptionOrNull()
        } else {
            null
        }
        (closeFailure ?: snapshotFailure)?.let {
            stateHolder.value = stateHolder.value.copy(
                hostError = "Compose host cleanup failed: ${it.message ?: it::class.java.simpleName}",
            )
        }
    }

    private fun diagnostic(
        error: Throwable,
        cleanupFailure: Throwable? = null,
        restorationFailure: Throwable? = null,
    ): String = buildString {
        append("Compose host initialization failed: ${error.message ?: error::class.java.simpleName}")
        cleanupFailure?.let {
            append("; cleanup failed: ${it.message ?: it::class.java.simpleName}")
        }
        restorationFailure?.let {
            append("; restoration capture failed: ${it.message ?: it::class.java.simpleName}")
        }
    }

    private fun failClosedAfterAdapterFailure(error: Throwable, restorationFailure: Throwable? = null) {
        val trusted = restorationLedger.current
        started = false
        val stopFailure = runCatching { adapter.onStop() }.exceptionOrNull()
        val closeFailure = closeAdapterWithFallback()
        val cleanupFailure = closeFailure ?: stopFailure
        if (shouldRetainTrustedRestoration(restorationFailure, cleanupFailure)) {
            restorationLedger.capture(trusted.copy(uncertainMutation = true))
        }
        closed = true
        stateHolder.value = stateHolder.value.copy(
            hostError = diagnostic(
                error,
                cleanupFailure = cleanupFailure,
                restorationFailure = restorationFailure,
            ),
        )
    }

    private fun captureTrustedActiveRestoration(): Throwable? = runCatching {
        check(adapter.state.lifecycle == LifecycleState.STARTED) {
            "Adapter state is not active during restoration capture"
        }
        check(adapter.state.mutation == MutationState.IDLE) {
            "Adapter mutation is uncertain during retry failure"
        }
        restorationLedger.capture(snapshot())
    }.exceptionOrNull()

    private fun closeAdapterWithFallback(): Throwable? {
        val firstFailure = runCatching { adapter.close() }.exceptionOrNull() ?: return null
        if (!shouldAttemptSecondClose(firstFailure)) return firstFailure
        val secondFailure = runCatching { adapter.close() }.exceptionOrNull()
        return secondFailure ?: firstFailure
    }

    private fun snapshot(): Issue14Restoration {
        val saved = adapter.saveRestoration()
        return if (adapter.state.mutation == MutationState.IN_FLIGHT) {
            saved.copy(uncertainMutation = true)
        } else {
            saved
        }
    }

    /** Keep the typed navigation reducer's bounded stack authoritative at the bridge boundary. */
    private fun dispatchPrimaryRoute(navigation: PrimaryNavigationState, sectionOverride: String? = null) {
        val navigate = bridgeIntentForPrimaryRoute(navigation.route) as Issue14UiIntent.Navigate
        val backStack = navigation.backStack.map { route ->
            val previous = bridgeIntentForPrimaryRoute(route) as Issue14UiIntent.Navigate
            "${previous.route}:${previous.section}"
        }
        val current = state.bridge
        adapter.dispatch(Issue14UiIntent.Restore(Issue14Restoration(
            route = navigate.route,
            section = sectionOverride ?: navigate.section,
            scrollPositions = current.scrollPositions,
            backStack = backStack,
            uncertainMutation = current.uncertainMutation,
        )))
    }

    private fun activateRegisteredRoute(route: String) {
        when (ComposeHostRouteRegistry.registrationFor(route)?.id) {
            com.openless.app.mainui.compose.navigation.PrimaryRouteId.STYLES ->
                dispatch(ComposeHostIntent.Style(StyleRouteIntent.Refresh))
            com.openless.app.mainui.compose.navigation.PrimaryRouteId.SETTINGS ->
                dispatchSettingsRouteIfLoading()
            else -> Unit
        }
    }

    private fun dispatchSettingsRouteIfLoading() {
        if (state.settings.load is SettingsRouteLoad.Loading) {
            dispatch(ComposeHostIntent.Settings(SettingsRouteIntent.RetryLoad))
        }
    }

    private fun styleSectionBridgeValue(section: com.openless.app.mainui.components.StyleSection): String = when (section) {
        com.openless.app.mainui.components.StyleSection.MY_STYLES -> "my-styles"
        com.openless.app.mainui.components.StyleSection.MARKETPLACE -> "marketplace"
        com.openless.app.mainui.components.StyleSection.TRANSLATION -> "translation"
    }
}

/**
 * Route feature effects may use the native gateway only after the bridge has completed
 * initialization and capability loading. A restored route can arrive while the bridge is
 * still connecting, so activation is retried by the first READY state publication.
 */
internal fun shouldActivateRegisteredRoute(
    previous: Issue14UiState,
    next: Issue14UiState,
): Boolean {
    if (
        next.lifecycle != LifecycleState.STARTED ||
        next.connection != ConnectionState.READY ||
        next.capabilities == null
    ) return false

    return previous.connection != ConnectionState.READY ||
        previous.capabilities == null ||
        !previous.route.equals(next.route, ignoreCase = true)
}

internal fun canRetryAfterStartFailure(stopFailure: Throwable?): Boolean = stopFailure == null

internal fun shouldFailClosedAfterStopFailure(stopFailure: Throwable?): Boolean = stopFailure != null

internal fun shouldAttemptSecondClose(firstFailure: Throwable?): Boolean = firstFailure != null

internal fun shouldRetainTrustedRestoration(
    restorationFailure: Throwable?,
    cleanupFailure: Throwable?,
): Boolean = restorationFailure != null || cleanupFailure != null

internal fun restorationForOverviewBack(current: Issue14UiState): Issue14Restoration =
    Issue14Restoration(
        route = "overview",
        section = current.section,
        scrollPositions = current.scrollPositions,
        backStack = current.backStack,
        uncertainMutation = current.uncertainMutation,
    )

internal fun allowsClosedHostIntent(intent: ComposeHostIntent): Boolean =
    intent == ComposeHostIntent.ReturnToViews

internal data class ComposeHostCloseOutcome(
    val started: Boolean,
    val closed: Boolean,
    val captureSnapshot: Boolean,
)

internal fun closeOutcome(wasStarted: Boolean, closeSucceeded: Boolean): ComposeHostCloseOutcome =
    ComposeHostCloseOutcome(started = false, closed = true, captureSnapshot = wasStarted && closeSucceeded)

internal fun ComposeHostState.afterSuccessfulStart(): ComposeHostState = copy(hostError = null)

/**
 * The Activity creates the Compose tree before onStart(). Seed the presentation
 * state from the restored snapshot so the first frame already has the restored
 * route, section, scroll positions, and back stack. The lifecycle adapter may
 * refresh that state later, but it must not introduce a visible overview frame.
 */
internal fun composeHostStateForInitialFrame(
    restoration: Issue14Restoration,
    migrationNotice: String?,
    restored: ComposeActivityRestoration? = null,
): ComposeHostState {
    val normalized = restored ?: composeRestorationForInitialFrame(restoration)
    val styleRestored = reduceStyleRoute(
        StyleRouteState.initial(),
        StyleRouteIntent.Restore(normalized.styleQuery, normalized.styleEditMode, normalized.activeStyleId),
    ).state
    val settingsRestored = reduceSettingsRoute(
        SettingsRouteState.initial(),
        SettingsRouteIntent.Restore(
            query = normalized.settingsQuery,
            draft = normalized.settingsDraft,
            snapshot = normalized.settingsSnapshot,
            pendingSave = normalized.settingsPendingSave,
            uncertain = normalized.uncertainMutation,
        ),
    ).state
    return ComposeHostState(
        bridge = Issue14UiState(
            lifecycle = LifecycleState.STOPPED,
            connection = com.openless.app.mainui.compose.bridge.ConnectionState.IDLE,
            uncertainMutation = normalized.uncertainMutation,
            route = normalized.route,
            section = normalized.section,
            scrollPositions = normalized.scrollPositions.toMap(),
            backStack = normalized.backStack.toList(),
        ),
        primaryNavigation = PrimaryNavigationState(
            route = primaryNavigationRouteForBridge(
                Issue14UiState(route = normalized.route, section = normalized.section),
            ),
            backStack = normalized.backStack.map { key ->
                val parts = key.split(':', limit = 2)
                primaryNavigationRouteForBridge(
                    Issue14UiState(
                        route = parts.firstOrNull().orEmpty(),
                        section = parts.getOrNull(1).orEmpty(),
                    ),
                )
            },
        ),
        style = styleRestored,
        settings = settingsRestored,
        migrationNotice = migrationNotice,
    )
}

private fun composeRestorationForInitialFrame(
    restoration: Issue14Restoration,
    restored: ComposeActivityRestoration? = null,
): ComposeActivityRestoration {
    val source = restored ?: ComposeActivityRestoration.from(restoration)
    val normalized = ComposeActivityRestoration.toCompose(
        Issue14Restoration(
            route = source.route,
            section = source.section,
            scrollPositions = source.scrollPositions,
            backStack = source.backStack,
            uncertainMutation = source.uncertainMutation,
        ),
    )
    return ComposeActivityRestoration(
        route = normalized.route,
        section = normalized.section,
        scrollPositions = normalized.scrollPositions,
        backStack = normalized.backStack,
        uncertainMutation = normalized.uncertainMutation,
        styleQuery = source.styleQuery,
        styleEditMode = source.styleEditMode,
        activeStyleId = source.activeStyleId,
        settingsQuery = source.settingsQuery,
        settingsSnapshot = source.settingsSnapshot,
        settingsDraft = source.settingsDraft,
        settingsPendingSave = source.settingsPendingSave,
    )
}

/** Latest presentation snapshot across Activity stop/start; not a backend or UI state owner. */
internal class ComposeHostRestorationLedger(initial: Issue14Restoration) {
    var current: Issue14Restoration = initial
        private set

    fun capture(value: Issue14Restoration) {
        current = value
    }

    fun forStart(): Issue14Restoration = current
}
