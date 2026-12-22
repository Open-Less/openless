package com.openless.app.mainui.compose.host

import android.content.Context
import com.openless.app.mainui.compose.bridge.GatewayIssue14NativePort
import com.openless.app.mainui.compose.bridge.Issue14LifecycleAdapter
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.LifecycleState
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.MutationState
import com.openless.app.mainui.compose.history.GatewayHistoryPort
import com.openless.app.mainui.compose.history.HistoryEffect
import com.openless.app.mainui.compose.history.HistoryIntent
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryRecordUi
import com.openless.app.mainui.compose.history.HistoryRestoration
import com.openless.app.mainui.compose.history.HistoryStateHolder
import com.openless.app.mainui.compose.history.HistoryUiState
import com.openless.app.mainui.compose.secondary.history.QUERY_CODE_POINT_LIMIT
import com.openless.app.mainui.compose.navigation.FabRoute
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState
import com.openless.app.mainui.compose.navigation.toFabRouteOrNull
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.routes.settings.SettingsRouteEffect
import com.openless.app.mainui.compose.routes.settings.SettingsRouteIntent
import com.openless.app.mainui.compose.routes.settings.SettingsRouteLoad
import com.openless.app.mainui.compose.routes.settings.SettingsRouteState
import com.openless.app.mainui.compose.routes.styles.StyleRouteEffect
import com.openless.app.mainui.compose.routes.styles.StyleRouteIntent
import com.openless.app.mainui.compose.routes.styles.StyleRouteState
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteIntent
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryEntry
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryEffect
import com.openless.app.mainui.compose.secondary.history.HistoryPeelOperation
import com.openless.app.mainui.compose.secondary.history.HistorySelectionOperation
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRouteContract
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryUiState
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRestoration
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute
import com.openless.app.mainui.compose.secondary.history.HistorySelectionState
import com.openless.app.mainui.compose.secondary.history.historyVisibleRecords
import com.openless.app.mainui.core.NativeUiGateway
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.mutableStateOf

sealed interface ComposeHostIntent {
    data object Retry : ComposeHostIntent
    data object ReturnToViews : ComposeHostIntent
    data object DismissMigrationNotice : ComposeHostIntent
    data class PrimaryNavigation(val value: com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent) : ComposeHostIntent
    data class Overview(val value: OverviewIntent) : ComposeHostIntent
    data class Vocabulary(val value: VocabularyRouteIntent) : ComposeHostIntent
    data class Style(val value: StyleRouteIntent) : ComposeHostIntent
    data class Settings(val value: SettingsRouteIntent) : ComposeHostIntent
    data class HistorySecondary(val value: com.openless.app.mainui.compose.secondary.history.HistorySecondaryIntent) : ComposeHostIntent
    data class History(val value: HistoryIntent) : ComposeHostIntent
    data class HistoryQueryChanged(val value: String) : ComposeHostIntent
    data class HistoryRecordOpened(val recordId: String) : ComposeHostIntent
    data class Bridge(val value: Issue14UiIntent) : ComposeHostIntent
}

sealed interface ComposeHostHistoryEffect {
    data class History(val value: HistoryEffect) : ComposeHostHistoryEffect
    data class PerformSelection(
        val operation: HistorySelectionOperation,
        val ids: Set<String>,
        val copyText: String? = null,
    ) : ComposeHostHistoryEffect
    data class PerformPeel(
        val operation: HistoryPeelOperation,
        val recordId: String,
        val copyText: String? = null,
    ) : ComposeHostHistoryEffect
}

internal fun composeHostHistoryEffectFor(
    effect: HistorySecondaryEffect,
    records: List<HistoryRecordUi> = emptyList(),
): ComposeHostHistoryEffect? = when (effect) {
    is HistorySecondaryEffect.PerformSelection -> ComposeHostHistoryEffect.PerformSelection(
        operation = effect.operation,
        ids = effect.ids,
        copyText = if (effect.operation == HistorySelectionOperation.COPY) {
            historyCopyText(effect.ids, records)
        } else null,
    )
    is HistorySecondaryEffect.PerformPeel -> ComposeHostHistoryEffect.PerformPeel(
        operation = effect.operation,
        recordId = effect.recordId,
        copyText = if (effect.operation == HistoryPeelOperation.COPY) {
            records.firstOrNull { it.id == effect.recordId }?.displayText?.takeIf(String::isNotEmpty)
        } else null,
    )
    is HistorySecondaryEffect.OpenDetail,
    HistorySecondaryEffect.NavigateBack -> null
}

private fun historyCopyText(ids: Set<String>, records: List<HistoryRecordUi>): String? =
    ids.mapNotNull { id ->
        records.firstOrNull { it.id == id }?.displayText?.takeIf(String::isNotEmpty)
    }.takeIf { it.isNotEmpty() }?.joinToString("\n")

data class ComposeHostState(
    val bridge: Issue14UiState = Issue14UiState(),
    val primaryNavigation: com.openless.app.mainui.compose.navigation.PrimaryNavigationState =
        com.openless.app.mainui.compose.navigation.PrimaryNavigationState.initial(),
    val historySecondary: HistorySecondaryUiState? = null,
    val history: com.openless.app.mainui.compose.history.HistoryUiState =
        com.openless.app.mainui.compose.history.HistoryUiState(),
    val vocabularyFilter: com.openless.app.mainui.compose.routes.vocab.VocabularyFilter =
        com.openless.app.mainui.compose.routes.vocab.VocabularyFilter.ALL,
    val style: StyleRouteState = StyleRouteState.initial(),
    val settings: SettingsRouteState = SettingsRouteState.initial(),
    val hostError: String? = null,
    val migrationNotice: String? = null,
    val nativeControlsUnavailableNotice: String =
        "Recording, microphone permission, and overlay controls are unavailable in this shell candidate. Return to Views for the existing native surface.",
    val recoveryClosed: Boolean = false,
)

/** Owns only the Compose candidate's lifecycle-bound typed presentation adapter. */
class ComposeMainHost(
    context: Context,
    gateway: NativeUiGateway,
    private val initialRestoration: Issue14Restoration,
    private val initialStyleRestoration: ComposeActivityRestoration? = null,
    private val initialHistoryRestoration: HistoryRestoration = HistoryRestoration("history", 0L, null),
    private val initialHistorySecondaryRestoration: HistorySecondaryRestoration? = null,
    private val initialPrimaryFabMenuOpen: Boolean = false,
    private val initialHistorySecondaryMenuOpen: Boolean = false,
    private val initialHistorySecondaryLiftedRecordId: String? = null,
    private val initialHistorySecondarySelectionMode: Boolean = false,
    initialMigrationNotice: String? = null,
    private val onReturnToViews: (String) -> Unit,
    private val onOverviewIntent: (OverviewIntent) -> Unit = {},
    private val onVocabularyIntent: (VocabularyRouteIntent) -> Unit = {},
    private val onStyleIntent: (StyleRouteIntent) -> Unit = {},
    private val onSettingsIntent: (SettingsRouteIntent) -> Unit = {},
    private val onStyleEffect: (StyleRouteEffect) -> Unit = {},
    private val onSettingsEffect: (SettingsRouteEffect) -> Unit = {},
    private val onHistoryEffect: (ComposeHostHistoryEffect) -> Unit = {},
) : AutoCloseable {
    private val normalizedActivityRestoration = composeRestorationForInitialFrame(
        initialRestoration,
        initialStyleRestoration,
    )
    private val normalizedInitialRestoration = ComposeActivityRestoration.toCompose(
        Issue14Restoration(
            route = normalizedActivityRestoration.route,
            section = normalizedActivityRestoration.section,
            scrollPositions = normalizedActivityRestoration.scrollPositions,
            backStack = normalizedActivityRestoration.backStack,
            uncertainMutation = normalizedActivityRestoration.uncertainMutation,
        ),
    )
    private val stateHolder: MutableState<ComposeHostState> = mutableStateOf(
        composeHostStateForInitialFrame(
            restoration = normalizedInitialRestoration,
            migrationNotice = initialMigrationNotice,
            restored = normalizedActivityRestoration,
            historySecondaryRestoration = initialHistorySecondaryRestoration,
            primaryFabMenuOpen = initialPrimaryFabMenuOpen,
            historySecondaryMenuOpen = initialHistorySecondaryMenuOpen,
            historySecondaryLiftedRecordId = initialHistorySecondaryLiftedRecordId,
            historySecondarySelectionMode = initialHistorySecondarySelectionMode,
        ),
    )
    private val adapter = Issue14LifecycleAdapter(
        context = context.applicationContext,
        port = GatewayIssue14NativePort(gateway),
        stateSink = { next ->
            val previousBridge = stateHolder.value.bridge
            stateHolder.value = stateHolder.value.copy(
                bridge = next,
                primaryNavigation = primaryNavigationStateForBridge(next, stateHolder.value.primaryNavigation),
            )
            if (started) syncHistoryStateActivation()
            if (shouldActivateRegisteredRoute(previousBridge, next)) {
                activateRegisteredRoute(next.route)
            }
        },
    )
    private val historyHolder = HistoryStateHolder(
        port = GatewayHistoryPort(gateway),
        stateSink = { next ->
            val currentSecondary = stateHolder.value.historySecondary
            val reconciledSecondary = reconcileHistorySecondaryForHistoryState(currentSecondary, next)
            stateHolder.value = stateHolder.value.copy(
                history = next,
                historySecondary = reconciledSecondary,
            )
        },
        effectSink = { effect -> onHistoryEffect(ComposeHostHistoryEffect.History(effect)) },
    )
    private val restorationLedger = ComposeHostRestorationLedger(
        initial = normalizedInitialRestoration,
        initialHistory = initialHistoryRestoration,
        initialHistorySecondary = initialHistorySecondaryRestoration,
        initialPrimaryFabMenuOpen = initialPrimaryFabMenuOpen,
        initialHistorySecondaryMenuOpen = initialHistorySecondaryMenuOpen,
        initialHistorySecondaryLiftedRecordId = initialHistorySecondaryLiftedRecordId,
        initialHistorySecondarySelectionMode = initialHistorySecondarySelectionMode,
    )
    private var started = false
    private var closed = false
    private var historyRouteInstance = initialHistoryRestoration.routeInstance

    val state: ComposeHostState get() = stateHolder.value

    fun onStart() {
        if (closed || started) return
        started = true
        try {
            reconcileStoppedSettingsSave()
            adapter.onStart()
            val restored = restorationLedger.hostCurrent()
            historyHolder.dispatch(HistoryIntent.Restore(restored.history))
            historyHolder.dispatch(HistoryIntent.Start)
            adapter.dispatch(Issue14UiIntent.Restore(restored.bridge))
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
                recoveryClosed = closed,
            )
        }
    }

    fun onStop() {
        if (!started) return
        val restorationFailure = captureTrustedActiveRestoration()
        started = false
        try {
            val savedHistory = historyHolder.saveRestoration()
            val savedSecondary = state.historySecondary?.toHistorySecondaryRestoration()
            val savedPrimaryNavigation = state.primaryNavigation
            val savedHistorySecondaryState = state.historySecondary
            historyHolder.dispatch(HistoryIntent.Stop)
            adapter.onStop()
            restorationLedger.captureHost(
                composeHostRestorationForStop(
                    bridge = snapshot(),
                    history = savedHistory,
                    historySecondary = savedSecondary,
                    primaryNavigation = savedPrimaryNavigation,
                    historySecondaryState = savedHistorySecondaryState,
                ),
            )
        } catch (error: Throwable) {
            val closeFailure = closeAdapterWithFallback()
            restorationLedger.capture(restorationLedger.current.copy(uncertainMutation = true))
            if (shouldFailClosedAfterStopFailure(error)) closed = true
            stateHolder.value = stateHolder.value.copy(
                hostError = diagnostic(error, closeFailure, restorationFailure),
                recoveryClosed = closed,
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
        return state.settings.hasUnresolvedSaveFence
    }

    fun dispatch(intent: ComposeHostIntent) {
        if (closed && !allowsClosedHostIntent(intent)) return
        when (intent) {
            ComposeHostIntent.Retry -> {
                if (!state.canRetryConnection) return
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
            is ComposeHostIntent.PrimaryNavigation -> {
                if (intent.value is PrimaryNavigationIntent.OpenFabRoute &&
                    intent.value.route == FabRoute.HISTORY
                ) {
                    stateHolder.value = stateHolder.value.copy(
                        primaryNavigation = state.primaryNavigation.copy(fabMenuOpen = false),
                    )
                    openHistorySecondary(HistorySecondaryEntry.GLOBAL_FAB)
                } else {
                    val previousPrimaryRoute = state.primaryNavigation.route
                    val reduction = com.openless.app.mainui.compose.navigation.reducePrimaryNavigation(
                        state.primaryNavigation,
                        intent.value,
                    )
                    stateHolder.value = stateHolder.value.copy(primaryNavigation = reduction.state)
                    when {
                        shouldRestartHistoryRoute(previousPrimaryRoute, reduction.state.route) -> {
                            historyRouteInstance++
                            historyHolder.dispatch(
                                HistoryIntent.RouteActivated("history", historyRouteInstance),
                            )
                            historyHolder.dispatch(HistoryIntent.Start)
                        }
                        reduction.state.route !is com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute.History -> {
                            historyHolder.dispatch(HistoryIntent.Stop)
                        }
                    }
                    bridgeIntentForPrimaryRoute(reduction.state.route)?.let(adapter::dispatch)
                }
            }
            is ComposeHostIntent.Overview -> {
                if (intent.value == OverviewIntent.RetryStartup) {
                    if (started && state.canRetryHomeStartup) dispatch(ComposeHostIntent.Retry)
                    return
                }
                onOverviewIntent(intent.value)
                if (intent.value == OverviewIntent.OpenHistory) {
                    openHistorySecondary(HistorySecondaryEntry.STATISTIC_CARD)
                } else {
                    historyIntentForOverviewIntent(intent.value)?.let(historyHolder::dispatch)
                        ?: bridgeIntentForOverviewIntent(intent.value, state.bridge.section)?.let(adapter::dispatch)
                }
            }
            is ComposeHostIntent.Vocabulary -> {
                onVocabularyIntent(intent.value)
                val nextFilter = when (val value = intent.value) {
                    is VocabularyRouteIntent.SetFilter -> value.filter
                    else -> state.vocabularyFilter
                }
                stateHolder.value = stateHolder.value.copy(vocabularyFilter = nextFilter)
                when (intent.value) {
                    VocabularyRouteIntent.Refresh -> adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
                    is VocabularyRouteIntent.ToggleEnabled -> adapter.dispatch(
                        Issue14UiIntent.SetVocabularyEnabled(
                            intent.value.row.id,
                            intent.value.row.enabled.not(),
                        ),
                    )
                    VocabularyRouteIntent.Add,
                    VocabularyRouteIntent.Menu,
                    is VocabularyRouteIntent.SetFilter -> Unit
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
            is ComposeHostIntent.HistoryQueryChanged -> state.historySecondary?.let { current ->
                val next = constrainHistorySecondaryToVisibleRecords(
                    current.copy(query = truncateHistoryQuery(intent.value)),
                    state.history.items,
                )
                stateHolder.value = stateHolder.value.copy(historySecondary = next)
                if (current.route is HistorySecondaryRoute.Detail && next.route is HistorySecondaryRoute.List) {
                    historyHolder.dispatch(HistoryIntent.CloseDetail)
                }
            }
            is ComposeHostIntent.History -> {
                historyHolder.dispatch(intent.value)
                if (intent.value == HistoryIntent.CloseDetail || intent.value == HistoryIntent.Back) {
                    val current = state.historySecondary ?: return
                    stateHolder.value = stateHolder.value.copy(
                        historySecondary = current.copy(
                            route = HistorySecondaryRoute.List(current.route.entry),
                            detailOpen = false,
                        ),
                    )
                }
            }
            is ComposeHostIntent.HistoryRecordOpened -> {
                val current = state.historySecondary ?: return
                if (historyVisibleRecords(current, state.history.items).none { it.id == intent.recordId }) return
                stateHolder.value = stateHolder.value.copy(
                    historySecondary = current.copy(
                        route = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRouteContract.detail(
                            current.route.entry,
                            intent.recordId,
                        ),
                        detailOpen = true,
                    ),
                )
                historyHolder.dispatch(HistoryIntent.SelectRecord(intent.recordId))
            }
            is ComposeHostIntent.HistorySecondary -> {
                val current = reconcileHistorySecondaryForHistoryState(
                    state.historySecondary,
                    state.history,
                ) ?: return
                val reduced = com.openless.app.mainui.compose.secondary.history.reduceHistorySecondary(
                    current,
                    intent.value,
                    state.history.items,
                )
                stateHolder.value = stateHolder.value.copy(historySecondary = reduced.state)
                when (val effect = reduced.effect) {
                    is com.openless.app.mainui.compose.secondary.history.HistorySecondaryEffect.OpenDetail ->
                        dispatch(ComposeHostIntent.HistoryRecordOpened(effect.route.recordId))
                    com.openless.app.mainui.compose.secondary.history.HistorySecondaryEffect.NavigateBack -> handleBack()
                    is HistorySecondaryEffect.PerformSelection,
                    is HistorySecondaryEffect.PerformPeel -> composeHostHistoryEffectFor(
                        effect,
                        state.history.items,
                    )
                        ?.let(onHistoryEffect)
                    null -> Unit
                }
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
        val historyRouteActive = state.bridge.route.equals("history", ignoreCase = true)
        if (state.historySecondary != null || historyRouteActive) {
            stateHolder.value = stateHolder.value.copy(
                historySecondary = null,
                history = com.openless.app.mainui.compose.history.HistoryUiState(),
            )
            historyHolder.dispatch(HistoryIntent.Stop)
        }
        val current = state.bridge
        val replacement = Issue14Restoration(
            route = route,
            section = section,
            scrollPositions = current.scrollPositions,
            backStack = current.backStack,
            uncertainMutation = current.uncertainMutation,
        )
        if (started) {
            if (route.equals("history", ignoreCase = true)) {
                historyRouteInstance++
                historyHolder.dispatch(
                    HistoryIntent.RouteActivated("history", historyRouteInstance),
                )
            }
            adapter.dispatch(Issue14UiIntent.Restore(replacement))
            if (route.equals("history", ignoreCase = true)) historyHolder.dispatch(HistoryIntent.Start)
        } else {
            restorationLedger.capture(replacement)
        }
    }

    fun handleBack(): Boolean {
        val secondary = state.historySecondary
        if (secondary != null) {
            if (secondary.detailOpen) {
                stateHolder.value = stateHolder.value.copy(historySecondary = secondary.copy(
                    route = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute.List(secondary.route.entry),
                    detailOpen = false,
                ))
                historyHolder.dispatch(HistoryIntent.CloseDetail)
                return true
            }
            secondaryBackIntent(secondary)?.let {
                dispatch(ComposeHostIntent.HistorySecondary(it))
                return true
            }
            stateHolder.value = stateHolder.value.copy(historySecondary = null)
            syncHistoryStateActivation()
            return true
        }
        val current = state.bridge
        if (current.mutation == MutationState.IN_FLIGHT) return true
        if (current.route.equals("history", ignoreCase = true) &&
            state.history.detail != com.openless.app.mainui.compose.history.HistoryDetailPhase.Closed
        ) {
            historyHolder.dispatch(HistoryIntent.CloseDetail)
            return true
        }
        val currentNavigation = state.primaryNavigation
        val reduction = com.openless.app.mainui.compose.navigation.reducePrimaryNavigation(
            currentNavigation,
            PrimaryNavigationIntent.Back,
        )
        if (reduction.consumed) {
            val next = reduction.state
            stateHolder.value = stateHolder.value.copy(primaryNavigation = next)
            dispatchPrimaryRoute(next)
            return true
        }
        val previous = current.backStack.lastOrNull()
        if (previous != null) {
            val parts = previous.split(':', limit = 2)
            adapter.dispatch(Issue14UiIntent.Restore(Issue14Restoration(
                route = parts.firstOrNull().orEmpty().ifBlank { "overview" },
                section = parts.getOrNull(1).orEmpty().ifBlank { "my-styles" },
                scrollPositions = current.scrollPositions,
                backStack = current.backStack.dropLast(1),
                uncertainMutation = current.uncertainMutation,
            )))
            return true
        }
        if (current.route != "overview") {
            adapter.dispatch(Issue14UiIntent.Restore(restorationForOverviewBack(current)))
            return true
        }
        return false
    }

    fun saveRestoration(): Issue14Restoration = saveHostRestoration().bridge

    fun saveHostRestoration(): ComposeHostRestoration {
        if (started) restorationLedger.captureHost(hostSnapshot())
        return restorationLedger.hostCurrent()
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
            settingsSnapshot = (state.settings.load as? SettingsRouteLoad.Ready)?.snapshot,
            settingsDraft = state.settings.draft,
            settingsPendingSave = state.settings.pendingSave,
        )
    }

    override fun close() {
        if (closed) return
        val wasStarted = started
        started = false
        val closeFailure = closeAdapterWithFallback()
        historyHolder.close()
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
                recoveryClosed = closed,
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
            recoveryClosed = closed,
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
    private fun dispatchPrimaryRoute(navigation: PrimaryNavigationState) {
        val navigate = bridgeIntentForPrimaryRoute(navigation.route) as Issue14UiIntent.Navigate
        val backStack = navigation.backStack.map { route ->
            val previous = bridgeIntentForPrimaryRoute(route) as Issue14UiIntent.Navigate
            "${previous.route}:${previous.section}"
        }
        val current = state.bridge
        adapter.dispatch(Issue14UiIntent.Restore(Issue14Restoration(
            route = navigate.route,
            section = primaryRouteBackSection(navigation.route, current.section),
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

    private fun hostSnapshot(): ComposeHostRestoration = composeHostRestorationForStop(
        bridge = snapshot(),
        history = historyHolder.saveRestoration(),
        historySecondary = state.historySecondary?.toHistorySecondaryRestoration(),
        primaryNavigation = state.primaryNavigation,
        historySecondaryState = state.historySecondary,
    )

    private fun syncHistoryStateActivation() {
        if (!started) return
        val current = stateHolder.value
        val historyStateShouldBeActive = historyStateShouldBeActive(
            current.historySecondary,
            current.bridge.route,
        )
        if (historyStateShouldBeActive) historyHolder.dispatch(HistoryIntent.Start)
        else historyHolder.dispatch(HistoryIntent.Stop)
    }

    private fun openHistorySecondary(entry: HistorySecondaryEntry) {
        val route = when (entry) {
            HistorySecondaryEntry.GLOBAL_FAB -> HistorySecondaryRouteContract.fromFab()
            HistorySecondaryEntry.STATISTIC_CARD -> HistorySecondaryRouteContract.fromStatisticCard()
        }
        historyRouteInstance++
        stateHolder.value = stateHolder.value.copy(historySecondary = HistorySecondaryUiState(route = route))
        historyHolder.dispatch(HistoryIntent.RouteActivated(route.stableId, historyRouteInstance))
        historyHolder.dispatch(HistoryIntent.Start)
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

internal fun truncateHistoryQuery(value: String): String {
    if (value.codePointCount(0, value.length) <= QUERY_CODE_POINT_LIMIT) return value
    val end = value.offsetByCodePoints(0, QUERY_CODE_POINT_LIMIT)
    return value.substring(0, end)
}

internal fun composeHostRestorationForStop(
    bridge: Issue14Restoration,
    history: HistoryRestoration,
    historySecondary: HistorySecondaryRestoration?,
    primaryNavigation: com.openless.app.mainui.compose.navigation.PrimaryNavigationState,
    historySecondaryState: HistorySecondaryUiState?,
): ComposeHostRestoration = ComposeHostRestoration(
    bridge = bridge,
    history = history,
    historySecondary = historySecondary,
    primaryFabMenuOpen = primaryNavigation.fabMenuOpen,
    historySecondaryMenuOpen = historySecondaryState?.menuOpen == true,
    historySecondaryLiftedRecordId = historySecondaryState?.liftedRecordId,
    historySecondarySelectionMode = historySecondaryState?.selection?.isSelecting == true,
)

internal fun shouldRestartHistoryRoute(
    previous: com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute,
    next: com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute,
): Boolean = next is com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute.History &&
    previous != next

internal fun historyStateShouldBeActive(
    historySecondary: HistorySecondaryUiState?,
    route: String,
): Boolean = historySecondary != null ||
    route.equals("overview", ignoreCase = true) ||
    route.equals("history", ignoreCase = true)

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

/**
 * Back to overview keeps the active bridge section, matching [restorationForOverviewBack],
 * while a Style destination still dispatches its own subsection.
 */
internal fun primaryRouteBackSection(
    destination: com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute,
    currentSection: String,
): String = when (destination) {
    com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute.Home -> currentSection
    is com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute.Styles ->
        styleSectionBridgeValue(destination.section)
    else -> (bridgeIntentForPrimaryRoute(destination) as Issue14UiIntent.Navigate).section
}

private fun styleSectionBridgeValue(
    section: com.openless.app.mainui.components.StyleSection,
): String = when (section) {
    com.openless.app.mainui.components.StyleSection.MY_STYLES -> "my-styles"
    com.openless.app.mainui.components.StyleSection.MARKETPLACE -> "marketplace"
    com.openless.app.mainui.components.StyleSection.TRANSLATION -> "translation"
}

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
    historySecondaryRestoration: HistorySecondaryRestoration? = null,
    primaryFabMenuOpen: Boolean = false,
    historySecondaryMenuOpen: Boolean = false,
    historySecondaryLiftedRecordId: String? = null,
    historySecondarySelectionMode: Boolean = false,
): ComposeHostState {
    val normalized = restored ?: composeRestorationForInitialFrame(restoration)
    val normalizedBridge = ComposeActivityRestoration.toCompose(
        Issue14Restoration(
            route = normalized.route,
            section = normalized.section,
            scrollPositions = normalized.scrollPositions,
            backStack = normalized.backStack,
            uncertainMutation = normalized.uncertainMutation,
        ),
    )
    val styleRestored = com.openless.app.mainui.compose.routes.styles.reduceStyleRoute(
        StyleRouteState.initial(),
        StyleRouteIntent.Restore(normalized.styleQuery, normalized.styleEditMode, normalized.activeStyleId),
    ).state
    val settingsRestored = com.openless.app.mainui.compose.routes.settings.reduceSettingsRoute(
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
            connection = ConnectionState.IDLE,
            uncertainMutation = normalizedBridge.uncertainMutation,
            route = normalizedBridge.route,
            section = normalizedBridge.section,
            scrollPositions = normalizedBridge.scrollPositions.toMap(),
            backStack = normalizedBridge.backStack.toList(),
        ),
        primaryNavigation = primaryNavigationStateForBridge(
            Issue14UiState(
                route = normalizedBridge.route,
                section = normalizedBridge.section,
                backStack = normalizedBridge.backStack,
            ),
            PrimaryNavigationState.initial().copy(
                fabMenuOpen = primaryFabMenuOpen,
            ),
        ),
        historySecondary = historySecondaryRestoration?.toHistorySecondaryUiState(
            menuOpen = historySecondaryMenuOpen,
            liftedRecordId = historySecondaryLiftedRecordId,
            selectionMode = historySecondarySelectionMode,
        ),
        style = styleRestored,
        settings = settingsRestored,
        migrationNotice = migrationNotice,
    )
}

internal fun constrainHistorySecondaryToVisibleRecords(
    state: HistorySecondaryUiState,
    records: List<HistoryRecordUi>,
): HistorySecondaryUiState {
    val visibleIds = historyVisibleRecords(state, records).mapTo(linkedSetOf()) { it.id }
    val visibleRoute = when (val route = state.route) {
        is HistorySecondaryRoute.Detail -> if (route.recordId in visibleIds) route
        else HistorySecondaryRoute.List(route.source)
        is HistorySecondaryRoute.List -> route
    }
    return state.copy(
        route = visibleRoute,
        selection = state.selection.copy(selectedIds = state.selection.selectedIds intersect visibleIds),
        liftedRecordId = state.liftedRecordId?.takeIf { it in visibleIds },
        detailOpen = state.detailOpen && visibleRoute is HistorySecondaryRoute.Detail,
    )
}

internal fun reconcileHistorySecondaryForHistoryState(
    secondary: HistorySecondaryUiState?,
    history: HistoryUiState,
): HistorySecondaryUiState? = if (
    secondary != null && (
        history.listPhase == HistoryListPhase.Empty ||
            (history.listPhase == HistoryListPhase.Ready && !history.hasMore) ||
            (history.listPhase is HistoryListPhase.Error && !history.listPhase.retryable)
        )
) {
    constrainHistorySecondaryToVisibleRecords(secondary, history.items)
} else {
    secondary
}

internal fun secondaryBackIntent(
    state: HistorySecondaryUiState,
): com.openless.app.mainui.compose.secondary.history.HistorySecondaryIntent? = when {
    state.liftedRecordId != null -> com.openless.app.mainui.compose.secondary.history.HistorySecondaryIntent.DismissPeel
    state.menuOpen -> com.openless.app.mainui.compose.secondary.history.HistorySecondaryIntent.ToggleMenu
    state.selection.isSelecting -> com.openless.app.mainui.compose.secondary.history.HistorySecondaryIntent.ExitSelection
    else -> null
}

internal fun HistorySecondaryRestoration.toHistorySecondaryUiState(
    menuOpen: Boolean = false,
    liftedRecordId: String? = null,
    selectionMode: Boolean = false,
): HistorySecondaryUiState =
    HistorySecondaryUiState(
        route = route,
        query = truncateHistoryQuery(query),
        menuOpen = menuOpen,
        selection = HistorySelectionState(
            selectedIds = selectedIds,
            isSelecting = selectionMode || selectedIds.isNotEmpty(),
        ),
        liftedRecordId = liftedRecordId,
        detailOpen = route is HistorySecondaryRoute.Detail,
    )

private fun HistorySecondaryUiState.toHistorySecondaryRestoration(): HistorySecondaryRestoration =
    HistorySecondaryRestoration(
        route = route,
        query = query,
        selectedIds = selection.selectedIds,
    )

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
internal class ComposeHostRestorationLedger(
    initial: Issue14Restoration,
    initialHistory: HistoryRestoration = HistoryRestoration("history", 0L, null),
    initialHistorySecondary: HistorySecondaryRestoration? = null,
    initialPrimaryFabMenuOpen: Boolean = false,
    initialHistorySecondaryMenuOpen: Boolean = false,
    initialHistorySecondaryLiftedRecordId: String? = null,
    initialHistorySecondarySelectionMode: Boolean = false,
) {
    var current: Issue14Restoration = initial
        private set
    private var history: HistoryRestoration = initialHistory
    private var historySecondary: HistorySecondaryRestoration? = initialHistorySecondary
    private var primaryFabMenuOpen: Boolean = initialPrimaryFabMenuOpen
    private var historySecondaryMenuOpen: Boolean = initialHistorySecondaryMenuOpen
    private var historySecondaryLiftedRecordId: String? = initialHistorySecondaryLiftedRecordId
    private var historySecondarySelectionMode: Boolean = initialHistorySecondarySelectionMode

    fun capture(value: Issue14Restoration) {
        current = value
    }

    fun captureHost(value: ComposeHostRestoration) {
        current = value.bridge
        history = value.history
        historySecondary = value.historySecondary
        primaryFabMenuOpen = value.primaryFabMenuOpen
        historySecondaryMenuOpen = value.historySecondaryMenuOpen
        historySecondaryLiftedRecordId = value.historySecondaryLiftedRecordId
        historySecondarySelectionMode = value.historySecondarySelectionMode
    }

    fun forStart(): Issue14Restoration = current

    fun hostCurrent(): ComposeHostRestoration = ComposeHostRestoration(
        bridge = current,
        history = history,
        historySecondary = historySecondary,
        primaryFabMenuOpen = primaryFabMenuOpen,
        historySecondaryMenuOpen = historySecondaryMenuOpen,
        historySecondaryLiftedRecordId = historySecondaryLiftedRecordId,
        historySecondarySelectionMode = historySecondarySelectionMode,
    )
}
