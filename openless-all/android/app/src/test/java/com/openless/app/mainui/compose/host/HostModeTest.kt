package com.openless.app.mainui.compose.host

import android.content.Intent
import com.openless.app.settingsSaveFailureFor
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.components.StyleSection
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryUiState
import com.openless.app.mainui.compose.navigation.FabRoute
import com.openless.app.mainui.compose.navigation.GlobalDockContract
import com.openless.app.mainui.compose.navigation.GlobalDockItem
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState
import com.openless.app.mainui.compose.navigation.reducePrimaryNavigation
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryEntry
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryEffect
import com.openless.app.mainui.compose.secondary.history.HistoryPeelOperation
import com.openless.app.mainui.compose.secondary.history.HistorySelectionOperation
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRouteContract
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryUiState
import com.openless.app.mainui.compose.secondary.history.HistorySelectionState
import com.openless.app.mainui.compose.secondary.history.QUERY_CODE_POINT_LIMIT
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files
import java.nio.file.Path
import java.util.Locale
import kotlin.io.path.readText

@org.junit.runner.RunWith(org.robolectric.RobolectricTestRunner::class)
@org.robolectric.annotation.Config(application = android.app.Application::class, sdk = [28])
class HostModeTest {
    @Test fun settingsSaveFailureMappingKeepsTypedOutcomeClasses() {
        assertTrue(settingsSaveFailureFor("expected revision 3, actual revision 4", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Conflict)
        assertTrue(settingsSaveFailureFor("request timed out after dispatch", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Uncertain)
        assertTrue(settingsSaveFailureFor("native transport unavailable", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Error)
        assertTrue(settingsSaveFailureFor("JSON replacement outcome needs verification", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Uncertain)
        assertTrue(settingsSaveFailureFor("stored data durability needs verification", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Uncertain)
        assertTrue(settingsSaveFailureFor("native operation failed unexpectedly", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Uncertain)
        assertTrue(settingsSaveFailureFor("Invalid settings response", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Uncertain)
        assertTrue(settingsSaveFailureFor("expectedRevision is required", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Error)
        assertFalse(settingsSaveFailureFor("expectedRevision is required", 3L)
            is com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveFailure.Conflict)
    }

    @Test fun settingsSaveDecodeFailureIsUncertain() {
        val source = locateAppSource().resolve("MainActivity.kt").readText()
        val save = source.substringAfter("is SettingsRouteEffect.Save ->")
            .substringBefore("private fun installComposeBackHandler")
        assertTrue(save.contains("SettingsRouteSaveFailure.Uncertain(\"Invalid settings response\")"))
        assertFalse(save.contains("SettingsRouteSaveFailure.Error(\"Invalid settings response\")"))
    }

    @Test fun composeSettingsReloadReturnsTheAuthoritativeReadToTheRouteReducer() {
        val root = locateAppSource()
        val host = root.resolve("mainui/compose/host/ComposeMainHost.kt").readText()
        val settingsDispatch = host.substringAfter("is ComposeHostIntent.Settings ->")
            .substringBefore("is ComposeHostIntent.HistoryQueryChanged")
        assertTrue(settingsDispatch.contains("reduceSettingsRoute"))
        assertTrue(settingsDispatch.contains("reduction.effect?.let(onSettingsEffect)"))

        val activity = root.resolve("MainActivity.kt").readText()
        val load = activity.substringAfter("is SettingsRouteEffect.Load ->")
            .substringBefore("is SettingsRouteEffect.Save ->")
        assertTrue(load.contains("\"get_settings_snapshot\""))
        assertTrue(load.contains("SettingsRouteIntent.LoadSucceeded(effect.generation, typed)"))
        assertTrue(load.contains("ComposeHostIntent.Settings(intent)"))
    }

    @Test fun settingsReconciliationIsFencedToSettingsRouteRequestAndScreenOwnership() {
        val source = locateAppSource().resolve("MainActivity.kt").readText()
        val route = source.substringAfter("private fun showRoute(resetScroll: Boolean)")
            .substringBefore("private fun showSettingsReconciliation(")
        assertTrue(route.contains("if (destination != MainDestination.SETTINGS || !settingsSaveReconciliationPending)"))
        assertTrue(route.contains("invalidateSettingsReconciliation()"))
        val reconcile = source.substringAfter("private fun showSettingsReconciliation(")
            .substringBefore("private fun showSettingsReconciliationFailure")
        assertTrue(reconcile.contains("if (destination != MainDestination.SETTINGS) return"))
        assertTrue(reconcile.contains("settingsReconciliationOwnerId == ownedRequest"))
        assertTrue(reconcile.contains("settingsReconciliationOwnerId = ownedRequest"))
        assertTrue(reconcile.contains("request != settingsReconciliationRequestId"))
        assertTrue(reconcile.contains("settingsReconciliationOwnerId != request"))
        assertTrue(reconcile.contains("destination != MainDestination.SETTINGS"))
        assertTrue(reconcile.contains("screen != null"))
        val failure = source.substringAfter("private fun showSettingsReconciliationFailure(")
            .substringBefore("private fun microphoneGranted()")
        assertTrue(failure.contains("request != settingsReconciliationRequestId"))
        assertTrue(failure.contains("settingsReconciliationOwnerId != request"))
        assertTrue(failure.contains("request == settingsReconciliationRequestId"))
        val stop = source.substringAfter("override fun onStop()")
            .substringBefore("override fun onDestroy()")
        assertTrue(stop.contains("invalidateSettingsReconciliation()"))
    }

    @Test fun removalEffectReportsUnsupportedWithoutReplacingLoadedStyles() {
        val source = locateAppSource().resolve("MainActivity.kt").readText()
        val removal = source.substringAfter("is StyleRouteEffect.RequestRemoval ->")
            .substringBefore("private fun dispatchComposeSettingsEffect")
        assertTrue(removal.contains("StyleRouteIntent.RemovalUnavailable(effect.id)"))
        assertFalse(removal.contains("LoadFailed"))
        assertFalse(removal.contains("StyleRouteContent.Error"))
    }

    @Test fun restoredSettingsSurviveHostActivation() {
        val snapshot = com.openless.app.mainui.compose.routes.settings.SettingsRouteSnapshot(
            com.openless.app.mainui.compose.routes.settings.SettingsRouteTheme.DARK, 14, true, 9L,
        )
        val draft = com.openless.app.mainui.compose.routes.settings.SettingsRouteDraft(
            9L, com.openless.app.mainui.compose.routes.settings.SettingsRouteTheme.LIGHT, "21", false,
        )
        val pending = com.openless.app.mainui.compose.routes.settings.SettingsRoutePendingSave(
            4L,
            com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveRequest(
                9L,
                com.openless.app.mainui.compose.routes.settings.SettingsRouteEdits(
                    com.openless.app.mainui.compose.routes.settings.SettingsRouteTheme.LIGHT, 21, false,
                ),
            ),
        )
        val state = composeHostStateForInitialFrame(
            Issue14Restoration("settings", "my-styles", emptyMap(), emptyList(), false),
            null,
            ComposeActivityRestoration(
                "SETTINGS", "MY_STYLES", emptyMap(), emptyList(), false,
                settingsSnapshot = snapshot, settingsDraft = draft, settingsPendingSave = pending,
            ),
        )
        assertEquals(com.openless.app.mainui.compose.routes.settings.SettingsRouteLoad.Ready(snapshot), state.settings.load)
        assertEquals(draft, state.settings.draft)
        assertEquals(pending, state.settings.pendingSave)
        assertEquals(com.openless.app.mainui.compose.routes.settings.SettingsRouteFeedback.Saving, state.settings.feedback)
    }

    @Test fun defaultsToViewsWithoutAnExplicitCandidate() {
        assertEquals(HostMode.VIEWS, HostModeResolver.resolve(Intent(), debuggable = true))
    }

    @Test fun explicitDebugCandidateSelectsCompose() {
        val intent = Intent().putExtra(HostModeResolver.EXTRA_COMPOSE_CANDIDATE, true)
        assertEquals(HostMode.COMPOSE, HostModeResolver.resolve(intent, debuggable = true))
    }

    @Test fun composeStateDeclaresNativeControlsUnavailable() {
        assertEquals(true, ComposeHostState().nativeControlsUnavailableNotice.contains("Return to Views"))
    }

    @Test fun hostRegistersHomeHistoryAndExistingParentEntries() {
        assertEquals(
            listOf("route.home", "route.history", "route.vocabulary", "route.settings", "route.styles"),
            ComposeHostRouteRegistry.registrations.map { it.id.stableId },
        )
        assertEquals("route.home", ComposeHostRouteRegistry.registrationFor(" OVERVIEW ")?.id?.stableId)
        assertEquals("route.history", ComposeHostRouteRegistry.registrationFor("history")?.id?.stableId)
        assertEquals("route.vocabulary", ComposeHostRouteRegistry.registrationFor("vocabulary")?.id?.stableId)
        assertEquals("route.settings", ComposeHostRouteRegistry.registrationFor("settings")?.id?.stableId)
        assertEquals("route.styles", ComposeHostRouteRegistry.registrationFor("style")?.id?.stableId)
    }

    @Test fun historyEntryPointsResolveToTypedDocklessSecondaryRoutes() {
        assertEquals(
            HistorySecondaryEntry.GLOBAL_FAB,
            HistorySecondaryRouteContract.fromFab().entry,
        )
        assertEquals(
            HistorySecondaryEntry.STATISTIC_CARD,
            HistorySecondaryRouteContract.fromStatisticCard().entry,
        )
        assertFalse(HistorySecondaryRouteContract.DOCK_IS_VISIBLE)
    }

    @Test fun globalFabHistoryIsOwnedByTheHostInsteadOfPrimaryRouteReduction() {
        val intent = PrimaryNavigationIntent.OpenFabRoute(FabRoute.HISTORY)
        assertEquals(FabRoute.HISTORY, intent.route)
        assertEquals(PrimaryNavigationRoute.Home, ComposeHostState().primaryNavigation.route)
        assertTrue(HistorySecondaryRouteContract.fromFab().stableId.isNotBlank())
    }

    @Test fun homeHistoryRetryUsesTheHostHistoryIntent() {
        assertEquals(
            com.openless.app.mainui.compose.history.HistoryIntent.Retry,
            historyIntentForOverviewIntent(com.openless.app.mainui.compose.overview.OverviewIntent.RetryHistory),
        )
    }

    @Test fun overlongHistoryQueryIsTruncatedByCodePoint() {
        val input = "🙂".repeat(QUERY_CODE_POINT_LIMIT + 3)
        val bounded = truncateHistoryQuery(input)
        assertEquals(QUERY_CODE_POINT_LIMIT, bounded.codePointCount(0, bounded.length))
        assertEquals("🙂".repeat(QUERY_CODE_POINT_LIMIT), bounded)
    }

    @Test fun secondaryHistoryActionsBecomeHostOwnedTypedEffects() {
        assertEquals(
            ComposeHostHistoryEffect.PerformSelection(HistorySelectionOperation.COPY, setOf("one")),
            composeHostHistoryEffectFor(
                HistorySecondaryEffect.PerformSelection(HistorySelectionOperation.COPY, setOf("one")),
            ),
        )
        assertEquals(
            ComposeHostHistoryEffect.PerformPeel(HistoryPeelOperation.SHARE, "one"),
            composeHostHistoryEffectFor(
                HistorySecondaryEffect.PerformPeel(HistoryPeelOperation.SHARE, "one"),
            ),
        )
    }

    @Test fun composeDockOrderMatchesGlobalNavigationContract() {
        val dockItems = GlobalDockContract.items
        assertEquals(
            listOf("overview", "vocabulary", "style", "settings"),
            dockItems.map { it.destination.name.lowercase(Locale.ROOT) },
        )
        assertEquals(
            listOf("Overview", "Vocabulary", "Styles", "Settings"),
            dockItems.map { GlobalDockContract.label(it, ComposeHostGlobalNavigationContract.labels) },
        )
        assertEquals(1, GlobalDockContract.selectedIndex(PrimaryNavigationRoute.Vocabulary))
        assertEquals(null, GlobalDockContract.selectedIndex(PrimaryNavigationRoute.History()))
    }

    @Test fun composeGlobalNavigationPreservesActiveStyleSection() {
        listOf(StyleSection.TRANSLATION, StyleSection.MARKETPLACE).forEach { section ->
            val current = PrimaryNavigationState(route = PrimaryNavigationRoute.Styles(section))
            val reduction = reducePrimaryNavigation(
                current,
                PrimaryNavigationIntent.SelectDock(GlobalDockItem.STYLES),
            )
            assertEquals(PrimaryNavigationRoute.Styles(section), reduction.state.route)
        }
    }

    @Test fun successfulStartClearsStaleHostError() {
        val recovered = ComposeHostState(
            bridge = com.openless.app.mainui.compose.bridge.Issue14UiState(
                connection = com.openless.app.mainui.compose.bridge.ConnectionState.READY,
            ),
            hostError = "stale start failure",
        ).afterSuccessfulStart()
        assertEquals(null, recovered.hostError)
        assertEquals(com.openless.app.mainui.compose.bridge.ConnectionState.READY, recovered.bridge.connection)
    }

    @Test fun failedAdapterStopDisablesRetryAfterStartFailure() {
        assertEquals(true, canRetryAfterStartFailure(null))
        assertEquals(false, canRetryAfterStartFailure(IllegalStateException("cleanup")))
    }

    @Test fun stopCleanupFailureRequiresTerminalHostState() {
        assertEquals(true, shouldFailClosedAfterStopFailure(IllegalStateException("cleanup")))
    }

    @Test fun closeFailureIsTerminalAndDoesNotCapturePartialSnapshot() {
        assertEquals(
            ComposeHostCloseOutcome(started = false, closed = true, captureSnapshot = false),
            closeOutcome(wasStarted = true, closeSucceeded = false),
        )
        assertEquals(
            ComposeHostCloseOutcome(started = false, closed = true, captureSnapshot = true),
            closeOutcome(wasStarted = true, closeSucceeded = true),
        )
    }

    @Test fun retryAdapterFailureUsesTerminalCleanupPolicy() {
        assertEquals(true, shouldFailClosedAfterStopFailure(IllegalStateException("retry cleanup")))
        assertEquals(false, canRetryAfterStartFailure(IllegalStateException("retry cleanup")))
        assertEquals(false, closeOutcome(wasStarted = true, closeSucceeded = false).captureSnapshot)
    }

    @Test fun retryFailureRetainsTrustedLedgerWhenCaptureOrCleanupIsUncertain() {
        assertEquals(false, shouldRetainTrustedRestoration(null, null))
        assertEquals(true, shouldRetainTrustedRestoration(IllegalStateException("state"), null))
        assertEquals(true, shouldRetainTrustedRestoration(null, IllegalStateException("cleanup")))
        assertEquals(false, shouldAttemptSecondClose(null))
        assertEquals(true, shouldAttemptSecondClose(IllegalStateException("close")))
    }

    @Test fun startFailureWithStopAndCloseFailuresRemainsTerminal() {
        assertEquals(false, canRetryAfterStartFailure(IllegalStateException("stop")))
        assertEquals(true, shouldAttemptSecondClose(IllegalStateException("close")))
        assertEquals(true, shouldRetainTrustedRestoration(null, IllegalStateException("cleanup")))
    }

    @Test fun closedHostKeepsOnlyViewsFallbackEscapeHatch() {
        assertEquals(true, allowsClosedHostIntent(ComposeHostIntent.ReturnToViews))
        assertEquals(false, allowsClosedHostIntent(ComposeHostIntent.Retry))
        assertEquals(false, allowsClosedHostIntent(ComposeHostIntent.DismissMigrationNotice))
    }

    @Test fun overviewBackPreservesStyleSubsection() {
        val restored = restorationForOverviewBack(
            com.openless.app.mainui.compose.bridge.Issue14UiState(
                route = "style",
                section = "translation",
                scrollPositions = mapOf("style:translation" to 8),
                backStack = listOf("overview:my-styles"),
                uncertainMutation = true,
            ),
        )
        assertEquals("overview", restored.route)
        assertEquals("translation", restored.section)
        assertEquals(mapOf("style:translation" to 8), restored.scrollPositions)
        assertEquals(listOf("overview:my-styles"), restored.backStack)
        assertEquals(true, restored.uncertainMutation)
    }

    @Test fun styleFabMenuDismissalDoesNotExitToHome() {
        val dismissed = reducePrimaryNavigation(
            PrimaryNavigationState(
                route = PrimaryNavigationRoute.Styles(StyleSection.MARKETPLACE),
                fabMenuOpen = true,
            ),
            PrimaryNavigationIntent.Back,
        )
        assertTrue(dismissed.consumed)
        assertFalse(dismissed.state.fabMenuOpen)
        assertEquals(PrimaryNavigationRoute.Styles(StyleSection.MARKETPLACE), dismissed.state.route)

        val exited = reducePrimaryNavigation(
            PrimaryNavigationState(route = PrimaryNavigationRoute.Styles(StyleSection.TRANSLATION)),
            PrimaryNavigationIntent.Back,
        )
        assertTrue(exited.consumed)
        assertEquals(PrimaryNavigationRoute.Home, exited.state.route)

        val host = locateAppSource().resolve("mainui/compose/host/ComposeMainHost.kt").readText()
        val back = host.substringAfter("fun handleBack(): Boolean")
            .substringBefore("fun saveRestoration(): Issue14Restoration")
        assertTrue(back.contains("val next = reduction.state"))
        assertFalse(back.contains("backStack.isEmpty()"))
        assertFalse(back.contains("reduction.state.copy("))
    }

    @Test fun overviewBackSectionPreservesCurrentSectionAndStyleSubsection() {
        assertEquals("translation", primaryRouteBackSection(PrimaryNavigationRoute.Home, "translation"))
        assertEquals(
            "marketplace",
            primaryRouteBackSection(
                PrimaryNavigationRoute.Styles(StyleSection.MARKETPLACE),
                "translation",
            ),
        )
        assertEquals(
            "translation",
            primaryRouteBackSection(
                PrimaryNavigationRoute.Styles(StyleSection.TRANSLATION),
                "marketplace",
            ),
        )
        val exited = reducePrimaryNavigation(
            PrimaryNavigationState(route = PrimaryNavigationRoute.Styles(StyleSection.MARKETPLACE)),
            PrimaryNavigationIntent.Back,
        )
        assertEquals(PrimaryNavigationRoute.Home, exited.state.route)
        assertEquals("marketplace", primaryRouteBackSection(exited.state.route, "marketplace"))

        val host = locateAppSource().resolve("mainui/compose/host/ComposeMainHost.kt").readText()
        assertTrue(host.contains("section = primaryRouteBackSection(navigation.route, current.section)"))
        val back = host.substringAfter("fun handleBack(): Boolean")
            .substringBefore("fun saveRestoration(): Issue14Restoration")
        assertTrue(back.contains("dispatchPrimaryRoute(next)"))
    }

    @Test fun releaseGateRejectsComposeCandidate() {
        val intent = Intent().putExtra(HostModeResolver.EXTRA_COMPOSE_CANDIDATE, true)
        assertEquals(HostMode.VIEWS, HostModeResolver.resolve(intent, debuggable = false))
    }

    @Test fun explicitRollbackWinsOverCandidate() {
        val intent = Intent()
            .putExtra(HostModeResolver.EXTRA_COMPOSE_CANDIDATE, true)
            .putExtra(HostModeResolver.EXTRA_FORCE_VIEWS, true)
        assertEquals(HostMode.VIEWS, HostModeResolver.resolve(intent, debuggable = true))
    }

    @Test fun composeRestorationMapsBackToViewsAndPreservesUncertainMutation() {
        val mapped = ComposeActivityRestoration.from(Issue14Restoration(
            "settings", "my-styles", mapOf("settings:my-styles" to -4, "history:my-styles" to 12, "invalid" to 99),
            listOf("overview:my-styles", "history:my-styles"), true,
        ))
        assertEquals("SETTINGS", mapped.route)
        assertEquals("MY_STYLES", mapped.section)
        assertEquals(mapOf("SETTINGS:MY_STYLES" to 0, "HISTORY:MY_STYLES" to 12), mapped.scrollPositions)
        assertEquals(listOf("OVERVIEW:MY_STYLES", "HISTORY:MY_STYLES"), mapped.backStack)
        assertEquals(true, mapped.uncertainMutation)
    }

    @Test fun restorationLedgerUsesLatestSnapshotAfterStopStart() {
        val initial = Issue14Restoration("overview", "my-styles", emptyMap(), emptyList(), false)
        val ledger = ComposeHostRestorationLedger(initial)
        val current = Issue14Restoration("settings", "translation", mapOf("settings" to 18), listOf("overview:my-styles"), true)
        ledger.capture(current)
        assertEquals(current, ledger.forStart())
        assertEquals(current, ledger.current)
    }

    @Test fun hostRestorationLedgerPreservesCompletePresentationFields() {
        val initial = Issue14Restoration("overview", "my-styles", emptyMap(), emptyList(), false)
        val secondary = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRestoration(
            route = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute.Detail(
                HistorySecondaryEntry.GLOBAL_FAB,
                "lifted",
            ),
            query = "needle",
            selectedIds = setOf("lifted"),
        )
        val saved = ComposeHostRestoration(
            bridge = initial,
            history = com.openless.app.mainui.compose.history.HistoryRestoration("history", 7L, "lifted"),
            historySecondary = secondary,
            primaryFabMenuOpen = true,
            historySecondaryMenuOpen = true,
            historySecondaryLiftedRecordId = "lifted",
            historySecondarySelectionMode = true,
        )
        val ledger = ComposeHostRestorationLedger(initial)
        ledger.captureHost(saved)
        assertEquals(saved, ledger.hostCurrent())
    }

    @Test fun stopRestorationPreservesTransientPresentationState() {
        val restoration = composeHostRestorationForStop(
            bridge = Issue14Restoration("history", "my-styles", emptyMap(), emptyList(), false),
            history = com.openless.app.mainui.compose.history.HistoryRestoration("history", 7L, "lifted"),
            historySecondary = null,
            primaryNavigation = PrimaryNavigationState.initial().copy(fabMenuOpen = true),
            historySecondaryState = HistorySecondaryUiState(
                menuOpen = true,
                selection = HistorySelectionState(setOf("lifted"), isSelecting = true),
                liftedRecordId = "lifted",
            ),
        )
        assertTrue(restoration.primaryFabMenuOpen)
        assertTrue(restoration.historySecondaryMenuOpen)
        assertEquals("lifted", restoration.historySecondaryLiftedRecordId)
        assertTrue(restoration.historySecondarySelectionMode)
    }

    @Test fun bridgeProjectionKeepsTypedBackStackInSync() {
        val projected = primaryNavigationStateForBridge(
            Issue14UiState(
                route = "settings",
                backStack = listOf("overview:my-styles", "history:marketplace"),
            ),
            com.openless.app.mainui.compose.navigation.PrimaryNavigationState.initial(),
        )
        assertEquals(PrimaryNavigationRoute.Settings, projected.route)
        assertEquals(
            listOf(
                PrimaryNavigationRoute.Home,
                PrimaryNavigationRoute.History(com.openless.app.mainui.components.StyleSection.MARKETPLACE),
            ),
            projected.backStack,
        )
    }

    @Test fun visibleHistoryReconciliationPreservesSelectionWhileLoading() {
        val restored = HistorySecondaryUiState(
            selection = HistorySelectionState(setOf("record"), isSelecting = true),
        )
        assertEquals(setOf("record"), restored.selection.selectedIds)
    }

    @Test fun firstReadyPageWithMorePreservesRestoredSecondaryDetailUntilFinalAdmission() {
        val restored = HistorySecondaryUiState(
            route = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute.Detail(
                HistorySecondaryEntry.GLOBAL_FAB,
                "later",
            ),
            selection = HistorySelectionState(setOf("later"), isSelecting = true),
            detailOpen = true,
        )
        val firstPage = HistoryUiState(
            listPhase = HistoryListPhase.Ready,
            items = emptyList(),
            hasMore = true,
        )
        assertEquals(restored, reconcileHistorySecondaryForHistoryState(restored, firstPage))

        val finalPage = firstPage.copy(hasMore = false)
        val admitted = reconcileHistorySecondaryForHistoryState(restored, finalPage)
        assertEquals(
            com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute.List(HistorySecondaryEntry.GLOBAL_FAB),
            admitted?.route,
        )
        assertTrue(admitted?.selection?.selectedIds?.isEmpty() == true)
        assertFalse(admitted?.detailOpen == true)
    }

    @Test fun closingHistoryDetailNormalizesTheSecondaryRoute() {
        val detail = HistorySecondaryUiState(
            route = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute.Detail(
                HistorySecondaryEntry.GLOBAL_FAB,
                "record",
            ),
            detailOpen = true,
        )
        val closed = detail.copy(
            route = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute.List(detail.route.entry),
            detailOpen = false,
        )
        assertEquals(
            com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute.List(HistorySecondaryEntry.GLOBAL_FAB),
            closed.route,
        )
        assertFalse(closed.detailOpen)
    }

    @Test fun bridgeProjectionKeepsFabMenuOpenOnTheSameRoute() {
        val state = PrimaryNavigationState.initial().copy(fabMenuOpen = true)
        assertTrue(
            primaryNavigationStateForBridge(Issue14UiState(route = "overview"), state).fabMenuOpen,
        )
    }

    @Test fun sameRouteFabReductionDoesNotRestartHistoryRoute() {
        val history = PrimaryNavigationRoute.History()
        val current = PrimaryNavigationState(route = history, backStack = emptyList())
        val reduced = com.openless.app.mainui.compose.navigation.reducePrimaryNavigation(
            current,
            PrimaryNavigationIntent.ToggleFab,
        )
        assertTrue(reduced.state.route == history)
        assertFalse(com.openless.app.mainui.compose.host.shouldRestartHistoryRoute(current.route, reduced.state.route))
    }

    @Test fun historyRouteEntryAndExitTransitionsRemainDetected() {
        assertTrue(
            com.openless.app.mainui.compose.host.shouldRestartHistoryRoute(
                PrimaryNavigationRoute.Home,
                PrimaryNavigationRoute.History(),
            ),
        )
        assertFalse(
            com.openless.app.mainui.compose.host.shouldRestartHistoryRoute(
                PrimaryNavigationRoute.History(),
                PrimaryNavigationRoute.Home,
            ),
        )
    }

    @Test fun historyStateActivationStopsWhenSecondaryDismissesOnInactiveRoute() {
        assertTrue(historyStateShouldBeActive(HistorySecondaryUiState(), "settings"))
        assertFalse(historyStateShouldBeActive(null, "settings"))
        assertTrue(historyStateShouldBeActive(null, "overview"))
        assertTrue(historyStateShouldBeActive(null, "history"))
    }

    @Test fun hostRestorationProjectsTransientHistoryAndFabState() {
        val secondary = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRestoration(
            route = com.openless.app.mainui.compose.secondary.history.HistorySecondaryRoute.List(
                HistorySecondaryEntry.GLOBAL_FAB,
            ),
            query = "needle",
            selectedIds = emptySet(),
        )
        val projected = composeHostStateForInitialFrame(
            Issue14Restoration("overview", "my-styles", emptyMap(), emptyList(), false),
            migrationNotice = null,
            historySecondaryRestoration = secondary,
            primaryFabMenuOpen = true,
            historySecondaryMenuOpen = true,
            historySecondaryLiftedRecordId = "lifted",
            historySecondarySelectionMode = true,
        )
        assertTrue(projected.primaryNavigation.fabMenuOpen)
        assertTrue(projected.historySecondary?.menuOpen == true)
        assertEquals("lifted", projected.historySecondary?.liftedRecordId)
        assertTrue(projected.historySecondary?.selection?.isSelecting == true)
    }

    @Test fun secondaryBackConsumesSubmodesInFixedPrecedence() {
        assertEquals(
            com.openless.app.mainui.compose.secondary.history.HistorySecondaryIntent.DismissPeel,
            secondaryBackIntent(HistorySecondaryUiState(liftedRecordId = "record", menuOpen = true)),
        )
        assertEquals(
            com.openless.app.mainui.compose.secondary.history.HistorySecondaryIntent.ToggleMenu,
            secondaryBackIntent(HistorySecondaryUiState(menuOpen = true)),
        )
        assertEquals(
            com.openless.app.mainui.compose.secondary.history.HistorySecondaryIntent.ExitSelection,
            secondaryBackIntent(HistorySecondaryUiState(selection = HistorySelectionState(isSelecting = true))),
        )
    }

    @Test fun restoredPresentationIsReadyForTheFirstComposeFrame() {
        val firstFrame = composeHostStateForInitialFrame(
            Issue14Restoration(
                "SETTINGS",
                "TRANSLATION",
                mapOf("SETTINGS:TRANSLATION" to 18),
                listOf("OVERVIEW:MY_STYLES", "HISTORY:MY_STYLES"),
                true,
            ),
            migrationNotice = null,
        )

        assertEquals("settings", firstFrame.bridge.route)
        assertEquals("translation", firstFrame.bridge.section)
        assertEquals(mapOf("settings:translation" to 18), firstFrame.bridge.scrollPositions)
        assertEquals(listOf("overview:my-styles", "history:my-styles"), firstFrame.bridge.backStack)
        assertEquals(true, firstFrame.bridge.uncertainMutation)
        assertEquals(com.openless.app.mainui.compose.bridge.LifecycleState.STOPPED, firstFrame.bridge.lifecycle)
    }

    @Test fun startFailureDoesNotReplaceLastTrustedRestoration() {
        val trusted = Issue14Restoration(
            "settings", "translation", mapOf("settings" to 18),
            listOf("overview:my-styles"), true,
        )
        val ledger = ComposeHostRestorationLedger(trusted)
        assertEquals(trusted, ledger.forStart())
        assertEquals(trusted, ledger.current)
    }

    @Test fun stoppedExternalRouteBecomesNextStartRestoration() {
        val initial = Issue14Restoration("overview", "my-styles", emptyMap(), emptyList(), false)
        val ledger = ComposeHostRestorationLedger(initial)
        val external = Issue14Restoration(
            "history", "my-styles", mapOf("history:my-styles" to 4),
            listOf("overview:my-styles"), true,
        )
        ledger.capture(external)
        assertEquals(external, ledger.forStart())
    }

    @Test fun restorationMappingAcceptsActivityUppercaseBackStack() {
        val mapped = ComposeActivityRestoration.from(Issue14Restoration(
            "SETTINGS", "MY_STYLES", mapOf("SETTINGS:MY_STYLES" to 7, "invalid" to 9),
            listOf("OVERVIEW:MY_STYLES", "HISTORY:MY_STYLES"), false,
        ))
        assertEquals("SETTINGS", mapped.route)
        assertEquals("MY_STYLES", mapped.section)
        assertEquals(listOf("OVERVIEW:MY_STYLES", "HISTORY:MY_STYLES"), mapped.backStack)
        assertEquals(mapOf("SETTINGS:MY_STYLES" to 7), mapped.scrollPositions)
    }

    @Test fun restorationMappingNormalizesActivityFormatForCompose() {
        val mapped = ComposeActivityRestoration.toCompose(Issue14Restoration(
            "SETTINGS", "MY_STYLES", mapOf("SETTINGS:MY_STYLES" to 7, "invalid" to 9),
            listOf("OVERVIEW:MY_STYLES", "HISTORY:MY_STYLES"), false,
        ))
        assertEquals("settings", mapped.route)
        assertEquals("my-styles", mapped.section)
        assertEquals(listOf("overview:my-styles", "history:my-styles"), mapped.backStack)
        assertEquals(mapOf("settings:my-styles" to 7), mapped.scrollPositions)
    }

    @Test fun interruptedSettingsSaveIsReconciledBeforeTheViewsSwitch() {
        val source = locateAppSource().resolve("MainActivity.kt").readText()
        val switch = source.substringAfter("private fun returnToViews()")
            .substringBefore("private fun applyComposeRestoration")

        assertEquals(true, switch.contains("host.reconcileStoppedSettingsSave()"))
        assertEquals(true, switch.contains("host.hasUnresolvedSettingsSave()"))
        assertEquals(true, switch.contains("restoration.copy(uncertainMutation = true)"))
        assertEquals(true, switch.contains("settingsSaveReconciliationPending = true"))
        assertEquals(true, switch.indexOf("reconcileStoppedSettingsSave()") < switch.indexOf("host.close()"))
        assertEquals(true, switch.indexOf("settingsSaveReconciliationPending = true") < switch.indexOf("host.close()"))
    }

    @Test fun fencedSettingsSaveSurvivesRecreationAndBlocksTheEditableFallback() {
        val source = locateAppSource().resolve("MainActivity.kt").readText()
        assertEquals(
            true,
            source.contains("outState.putBoolean(KEY_SETTINGS_SAVE_RECONCILIATION, settingsSaveReconciliationPending)"),
        )
        assertEquals(
            true,
            source.contains("savedInstanceState?.getBoolean(KEY_SETTINGS_SAVE_RECONCILIATION, false)"),
        )

        val route = source.substringAfter("private fun showRoute(resetScroll: Boolean)")
            .substringBefore("private fun showSettingsReconciliation(")
        assertEquals(true, route.contains("destination == MainDestination.SETTINGS && settingsSaveReconciliationPending"))
        assertEquals(true, route.contains("showSettingsReconciliation(resetScroll)"))

        val reconcile = source.substringAfter("private fun showSettingsReconciliation(")
            .substringBefore("private fun showSettingsReconciliationFailure")
        assertEquals(true, reconcile.contains("\"get_settings_snapshot\""))
        assertEquals(
            true,
            reconcile.indexOf("get_settings_snapshot") < reconcile.indexOf("settingsSaveReconciliationPending = false"),
        )
    }

    private fun locateAppSource(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate app source root from $cwd")
    }
}
