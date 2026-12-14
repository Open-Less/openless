package com.openless.app.mainui.compose.host

import android.content.Intent
import com.openless.app.settingsSaveFailureFor
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.navigation.GlobalDockContract
import com.openless.app.mainui.compose.navigation.GlobalDockItem
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState
import com.openless.app.mainui.compose.navigation.reducePrimaryNavigation
import com.openless.app.mainui.components.StyleSection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files
import java.nio.file.Path
import java.util.Locale
import kotlin.io.path.readText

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
