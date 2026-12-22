package com.openless.app.mainui.compose.host

import androidx.compose.runtime.mutableStateOf
import com.openless.app.mainui.compose.assembly.SettingsEntry
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiError
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.LifecycleState
import com.openless.app.mainui.compose.bridge.MutationState
import com.openless.app.mainui.compose.history.HistoryIntent
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryUiState
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.routes.home.homeStartupRetryIntent
import com.openless.app.mainui.compose.routes.vocab.accumulateRestoredScrollPosition
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import com.openless.app.mainui.compose.navigation.GlobalDockItem
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.navigation.PrimaryNavigationRoute
import com.openless.app.mainui.compose.navigation.PrimaryNavigationState
import com.openless.app.mainui.compose.routes.settings.SettingsRouteEffect
import com.openless.app.mainui.compose.routes.settings.SettingsRouteIntent
import com.openless.app.mainui.compose.routes.settings.SettingsRouteSnapshot
import com.openless.app.mainui.compose.routes.settings.SettingsRouteState
import com.openless.app.mainui.compose.routes.settings.SettingsRouteTheme
import com.openless.app.mainui.compose.routes.styles.StyleRouteEffect
import com.openless.app.mainui.compose.routes.styles.StyleRouteIntent
import com.openless.app.mainui.compose.routes.styles.StyleRouteState
import com.openless.app.mainui.screens.NativeMainCapabilities
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ComposeHostRouteContractTest {
    @Test
    fun registryOwnsAllProductionComposeRootRoutes() {
        assertEquals(
            listOf(PrimaryRouteId.HOME, PrimaryRouteId.HISTORY, PrimaryRouteId.VOCABULARY, PrimaryRouteId.SETTINGS, PrimaryRouteId.STYLES),
            ComposeHostRouteRegistry.registrations.map { it.id },
        )
        assertEquals(
            listOf("overview", "history", "vocabulary", "settings", "style"),
            ComposeHostRouteRegistry.registrations.map { it.bridgeRoute },
        )
        assertEquals(PrimaryRouteId.HOME, ComposeHostRouteRegistry.registrationFor(" OVERVIEW ")?.id)
        assertEquals(PrimaryRouteId.HISTORY, ComposeHostRouteRegistry.registrationFor("history")?.id)
        assertEquals(PrimaryRouteId.VOCABULARY, ComposeHostRouteRegistry.registrationFor("VOCABULARY")?.id)
        assertEquals(PrimaryRouteId.SETTINGS, ComposeHostRouteRegistry.registrationFor("settings")?.id)
        assertEquals(PrimaryRouteId.STYLES, ComposeHostRouteRegistry.registrationFor("style")?.id)
        assertEquals(PrimaryRouteId.HOME, ComposeHostRouteRegistry.registrationFor(" overview ")?.id)
    }

    @Test
    fun homeCallbacksKeepOverviewIntentTyped() {
        assertNull(bridgeIntentForOverviewIntent(OverviewIntent.RetryStartup))
        assertNull(historyIntentForOverviewIntent(OverviewIntent.RetryStartup))
        assertNull(bridgeIntentForOverviewIntent(OverviewIntent.RetryHistory))
        assertEquals(HistoryIntent.Retry, historyIntentForOverviewIntent(OverviewIntent.RetryHistory))
        assertEquals(null, bridgeIntentForOverviewIntent(OverviewIntent.OpenHistory))
    }

    @Test fun homeProjectsSafeStartupCopyAndKeepsHistoryIndependent() {
        val diagnostic = "diagnostic-sentinel"
        val failed = Issue14UiState(lifecycle = LifecycleState.STARTED, connection = ConnectionState.FAILED)
        val state = ComposeHostState(
            bridge = failed.copy(error = Issue14UiError.ContractViolation(diagnostic)),
            history = HistoryUiState(listPhase = HistoryListPhase.Error(0, "history")),
        )
        val incompatible = overviewUiStateForHost(state, primary = true)
        assertEquals(OverviewBackendState.Error("当前服务不支持此操作。", canRetry = false), incompatible.backend)
        assertNull(homeStartupRetryIntent(incompatible.backend))
        assertEquals(OverviewHistoryState.Error("history", canRetry = true), incompatible.history)
        for (error in listOf(Issue14UiError.NativeUnavailable, Issue14UiError.ExecutorRejected(diagnostic),
            Issue14UiError.OperationFailed(diagnostic), null)) {
            val live = state.copy(bridge = failed.copy(error = error),
                history = HistoryUiState(listPhase = HistoryListPhase.Error(0, "rejected", retryable = false)))
            val home = overviewUiStateForHost(live, primary = true)
            assertEquals(OverviewBackendState.Error("数据服务暂时不可用。", canRetry = true), home.backend)
            assertEquals(OverviewIntent.RetryStartup, homeStartupRetryIntent(home.backend))
            assertEquals(OverviewHistoryState.Error("rejected", canRetry = false), home.history)
            assertNull(homeStartupRetryIntent(overviewUiStateForHost(live, primary = false).backend))
        }
        for (blocked in listOf(
            state.copy(bridge = failed.copy(mutation = MutationState.IN_FLIGHT)),
            state.copy(bridge = failed.copy(lifecycle = LifecycleState.STOPPED)),
            state.copy(bridge = failed, hostError = diagnostic),
            state.copy(bridge = failed, recoveryClosed = true),
            state.copy(bridge = failed.copy(route = "unknown")),
            state.copy(bridge = failed, primaryNavigation = state.primaryNavigation.copy(route = PrimaryNavigationRoute.Settings)),
        )) assertNull(homeStartupRetryIntent(overviewUiStateForHost(blocked, primary = true).backend))
    }

    @Test fun shortcutOpeningBeforeRecompositionBlocksAnOldHomeCallback() {
        val preferences = mutableStateOf<SettingsEntry?>(null)
        val sent = mutableListOf<ComposeHostIntent>()
        val retry = ComposeHostIntent.Overview(OverviewIntent.RetryStartup)
        val click = { forwardPrimaryIntent(retry, preferences) { sent.add(it) } }
        preferences.value = SettingsEntry.Voice
        click()
        assertTrue(sent.isEmpty())
        preferences.value = null
        click()
        assertEquals(listOf(retry), sent)
    }

    @Test
    fun bridgeStateProjectsHomeStateWithoutChangingRouteIdentityOrCallingCapabilities() {
        val state = overviewUiStateForHost(
            ComposeHostState(bridge = Issue14UiState(connection = ConnectionState.CONNECTING)), primary = true,
        )
        assertTrue(state.backend is com.openless.app.mainui.compose.overview.OverviewBackendState.Connecting)
        assertTrue(state.capability is com.openless.app.mainui.compose.overview.OverviewCapabilityState.Unknown)
    }

    @Test
    fun hostOverviewHistoryStateRejectsHugeTotalsWithoutBreakingStateInvariants() {
        assertEquals(
            OverviewHistoryState.Error("Retained record count is unavailable.", canRetry = false),
            overviewUiStateForHost(
                ComposeHostState(history = HistoryUiState(listPhase = HistoryListPhase.Ready, total = Int.MAX_VALUE)),
                primary = true,
            ).history,
        )
        assertEquals(
            OverviewHistoryState.Loaded(7),
            overviewUiStateForHost(
                ComposeHostState(history = HistoryUiState(listPhase = HistoryListPhase.Ready, total = 7)),
                primary = true,
            ).history,
        )
    }

    @Test
    fun routeScrollSnapshotsUseTheExistingIssue14RestorationMap() {
        val state = Issue14UiState(
            route = "overview",
            section = "my-styles",
            scrollPositions = mapOf("overview:my-styles" to 12, "vocabulary:my-styles" to 7),
            backStack = listOf("overview:my-styles"),
        )
        assertEquals(ScrollPositionPx(12), scrollPositionForRoute(state))
        val restored = scrollPositionRestoreIntent(state, ScrollPositionPx(19))
        assertEquals(19, restored.value.scrollPositions["overview:my-styles"])
        assertEquals(state.backStack, restored.value.backStack)
    }

    @Test
    fun vocabularyRestorationUsesPixelOffsetsRatherThanItemIndexes() {
        val restored = scrollPositionRestoreIntent(
            Issue14UiState(route = "vocabulary", section = "my-styles"),
            ScrollPositionPx(640),
        )
        assertEquals(640, restored.value.scrollPositions["vocabulary:my-styles"])
    }

    @Test
    fun productionShellRendersThroughTheRegistryAndWiresParentScrollState() {
        val source = locateComposeRoot().resolve("host/ComposeMochiShell.kt").readText()
        assertTrue(source.contains("ComposeHostRouteRegistry.registrationFor(state.bridge.route)"))
        assertTrue(source.contains("initialScrollPosition = scrollPositionForRoute(state.bridge)"))
        assertTrue(source.contains("onScrollPositionChanged = { position ->"))
        assertTrue(source.contains("scrollPositionRestoreIntent(state.bridge, position)"))
        assertTrue(source.contains("PrimaryRouteId.HOME"))
        assertTrue(source.contains("PrimaryRouteId.VOCABULARY"))
        val routeBlock = source.substringAfter(
            "when (ComposeHostRouteRegistry.registrationFor(state.bridge.route)?.id)",
        ).substringBefore("ComposeHostChrome(state = state, onIntent = onIntent)")
        assertTrue(routeBlock.contains("PrimaryRouteId.HOME"))
        assertTrue(routeBlock.contains("state = overviewUiStateForHost(state, primary)"))
        assertTrue(source.contains("forwardPrimaryIntent(it, latestPreferences, onIntent)"))
        assertTrue(routeBlock.contains("PrimaryRouteId.VOCABULARY"))
        assertTrue(!routeBlock.contains("ComposeHostIntent.ReturnToViews"))
        assertTrue(!routeBlock.contains("ComposeHostIntent.DismissMigrationNotice"))
        assertTrue(source.indexOf("ComposeHostChrome(state = state, onIntent = onIntent)") < source.indexOf("GlobalDockAndFab("))
    }

    @Test
    fun dockOwnsOnlyOneRootTailOutsideRoutesAndChrome() {
        val root = locateComposeRoot()
        val shell = root.resolve("host/ComposeMochiShell.kt").readText()
        val page = root.resolve("components/dock/DockRootPage.kt").readText()
        val owner = shell.indexOf("DockRootPage(state.primaryNavigation.selectedDockItem.takeIf { primary })")
        assertTrue(owner in 0 until shell.indexOf("key(state.bridge.route"))
        assertTrue(shell.indexOf("floating = { if (primary) FloatingChrome(") in 0 until owner)
        assertEquals(1, page.split(".padding(bottom = PrimaryDockLayout.clearance)").size - 1)
        assertTrue(page.indexOf("if (item == null)") in 0 until page.indexOf("PrimaryDockLayout.clearance"))
        assertTrue(page.contains("pages.SaveableStateProvider(item.stableId)"))
        assertTrue(page.contains("if (reduced) progress.snapTo(1f)"))
        assertTrue(page.contains("translationX = PrimaryDockLayout.pageShift"))
        assertTrue(page.contains("alpha = 0.45f"))
        val body = shell.substringAfter("private fun PrimaryContent(").substringBefore("private fun FloatingChrome(")
        assertEquals(1, body.split("tokens.spacing.dockClearance").size - 1)
        assertTrue(body.contains("if (registeredRoute == PrimaryRouteId.HISTORY) tokens.spacing.dockClearance else 0.dp"))
        assertEquals(1, Regex("""\bbottom\s*=""").findAll(body).count())
        assertTrue(body.contains("bottom = if (registeredRoute == PrimaryRouteId.HISTORY)"))
        for ((folder, route) in listOf("styles" to "StyleRoute", "settings" to "SettingsRoute",
            "home" to "HomeRoute", "vocab" to "VocabularyRoute")) {
            assertTrue(body.contains("$route("))
            val branch = body.substringAfter("$route(")
            assertTrue(branch.substringBefore("state =").contains("reserveDockClearance = false"))
            assertTrue(branch.contains("ComposeHostChrome(state = state, onIntent = onIntent)"))
            val standalone = root.resolve("routes/$folder/$route.kt").readText()
            assertTrue(standalone.contains("reserveDockClearance: Boolean = true"))
            assertTrue(standalone.indexOf("if (reserveDockClearance)") in 0 until standalone.indexOf("tokens.spacing.dockClearance"))
        }
    }

    @Test
    fun floatingDockForwardsNavigationIndependentlyOfTheFabPortal() {
        val shell = locateComposeRoot().resolve("host/ComposeMochiShell.kt").readText()
        val chrome = shell.substringAfter("private fun FloatingChrome(", "").substringBefore("\n}", "")
        // Stop at the call's matching indentation, before the portal's separate dispatch.
        val dock = Regex("""(?ms)^([ \t]+)GlobalDockAndFab\((.*?)^\1\)""")
            .find(chrome.substringBefore("FabPortal(", ""))?.groupValues?.get(2)
            ?: error("Missing GlobalDockAndFab call before FabPortal")
        val arguments = dock.lines().map { it.trim() }
        assertTrue("onIntent = { value -> onIntent(ComposeHostIntent.PrimaryNavigation(value)) }," in arguments)
        assertTrue(".align(Alignment.BottomCenter)" in arguments)
        assertTrue("start = PrimaryDockLayout.side," in arguments)
        assertTrue("end = PrimaryDockLayout.side," in arguments)
        assertTrue("bottom = PrimaryDockLayout.bottom," in arguments)
    }

    @Test
    fun hostStopAndHistoryDispatchWiringPreservesTransientHistoryState() {
        val source = locateComposeRoot().resolve("host/ComposeMainHost.kt").readText()
        assertTrue(source.contains("composeHostRestorationForStop("))
        assertTrue(source.contains("previousPrimaryRoute = state.primaryNavigation.route"))
        assertTrue(source.contains("shouldRestartHistoryRoute(previousPrimaryRoute, reduction.state.route)"))
        assertTrue(
            Regex("""historySecondary\s*=\s*null[\s\S]{0,120}syncHistoryStateActivation\(\)""")
                .containsMatchIn(source),
        )
    }

    @Test
    fun vocabularyScrollTrackingUsesSavedOffsetAndForwardConsumption() {
        val source = locateComposeRoot().resolve("routes/vocab/VocabularyRoute.kt").readText()
        assertTrue(source.contains("mutableIntStateOf(0)"))
        assertTrue(source.contains("scrollPosition.intValue + consumed.y.roundToInt()"))
        assertTrue(source.contains("scrollPosition.intValue + consumed"))
    }

    @Test
    fun deferredVocabularyRestorationReportsActualOffsetAcrossShortListPasses() {
        var reportedOffset = 0
        var pendingOffset = 640
        listOf(256, 384).forEach { consumed ->
            reportedOffset = accumulateRestoredScrollPosition(reportedOffset, consumed)
            pendingOffset = (pendingOffset - consumed).coerceAtLeast(0)
        }
        assertEquals(640, reportedOffset)
        assertEquals(0, pendingOffset)
        assertEquals(640, accumulateRestoredScrollPosition(0, 640))
    }

    @Test
    fun registryRegistersStyleAndSettingsRootsWithoutReplacingSiblingRoutes() {
        assertEquals(
            listOf(PrimaryRouteId.HOME, PrimaryRouteId.HISTORY, PrimaryRouteId.VOCABULARY, PrimaryRouteId.SETTINGS, PrimaryRouteId.STYLES),
            ComposeHostRouteRegistry.registrations.map { it.id },
        )
        assertEquals(
            listOf("overview", "history", "vocabulary", "settings", "style"),
            ComposeHostRouteRegistry.registrations.map { it.bridgeRoute },
        )
        assertEquals(PrimaryRouteId.HOME, ComposeHostRouteRegistry.registrationFor("overview")?.id)
        assertEquals(PrimaryRouteId.HISTORY, ComposeHostRouteRegistry.registrationFor("history")?.id)
        assertEquals(PrimaryRouteId.VOCABULARY, ComposeHostRouteRegistry.registrationFor("vocabulary")?.id)
        assertEquals(PrimaryRouteId.STYLES, ComposeHostRouteRegistry.registrationFor(" STYLE ")?.id)
        assertEquals(PrimaryRouteId.SETTINGS, ComposeHostRouteRegistry.registrationFor("SETTINGS")?.id)
        assertNull(ComposeHostRouteRegistry.registrationFor("unknown"))
    }

    @Test
    fun hostStateAndIntentKeepBothFeatureContractsTyped() {
        val state = ComposeHostState()
        assertEquals(StyleRouteState.initial(), state.style)
        assertEquals(SettingsRouteState.initial(), state.settings)
        assertTrue(ComposeHostIntent.Style(StyleRouteIntent.Refresh) is ComposeHostIntent.Style)
        assertTrue(ComposeHostIntent.Settings(SettingsRouteIntent.RetryLoad) is ComposeHostIntent.Settings)
    }

    @Test
    fun styleAndSettingsCallbacksPreserveReducerEffects() {
        val style = StyleRouteState.initial()
        val styleEffect = com.openless.app.mainui.compose.routes.styles.reduceStyleRoute(
            style,
            StyleRouteIntent.Refresh,
        ).effect
        assertEquals(StyleRouteEffect.Load(1L), styleEffect)

        val settings = SettingsRouteState.ready(
            SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L),
        )
        val edited = com.openless.app.mainui.compose.routes.settings.reduceSettingsRoute(
            settings,
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        ).state
        val settingsEffect = com.openless.app.mainui.compose.routes.settings.reduceSettingsRoute(
            edited,
            SettingsRouteIntent.Save,
        ).effect
        assertTrue(settingsEffect is SettingsRouteEffect.Save)
    }

    @Test
    fun primaryNavigationReachesBothRegisteredRootsAndPreservesSiblingRoutes() {
        val style = com.openless.app.mainui.compose.navigation.reducePrimaryNavigation(
            PrimaryNavigationState.initial(),
            PrimaryNavigationIntent.SelectDock(GlobalDockItem.STYLES),
        ).state
        assertEquals(PrimaryNavigationRoute.Styles(), style.route)

        val settings = com.openless.app.mainui.compose.navigation.reducePrimaryNavigation(
            style,
            PrimaryNavigationIntent.SelectDock(GlobalDockItem.SETTINGS),
        ).state
        assertEquals(PrimaryNavigationRoute.Settings, settings.route)
        assertEquals(listOf(PrimaryNavigationRoute.Home, PrimaryNavigationRoute.Styles()), settings.backStack)

        val back = com.openless.app.mainui.compose.navigation.reducePrimaryNavigation(
            settings,
            PrimaryNavigationIntent.Back,
        )
        assertTrue(back.consumed)
        assertEquals(PrimaryNavigationRoute.Styles(), back.state.route)
        assertEquals(listOf(PrimaryNavigationRoute.Home), back.state.backStack)
    }

    @Test
    fun bridgeRouteAdapterKeepsTypedStyleSectionsAndSiblingIdentity() {
        assertEquals(
            PrimaryNavigationRoute.Styles(com.openless.app.mainui.components.StyleSection.TRANSLATION),
            primaryNavigationRouteForBridge(
                com.openless.app.mainui.compose.bridge.Issue14UiState(
                    route = "style",
                    section = "translation",
                ),
            ),
        )
        assertEquals(
            com.openless.app.mainui.compose.bridge.Issue14UiIntent.Navigate("settings", "my-styles"),
            bridgeIntentForPrimaryRoute(PrimaryNavigationRoute.Settings),
        )
        assertEquals(
            PrimaryNavigationRoute.History(),
            primaryNavigationRouteForBridge(
                com.openless.app.mainui.compose.bridge.Issue14UiState(route = "history"),
            ),
        )
    }

    @Test
    fun productionHostSourceRendersRegisteredRoutesAndForwardsTypedCallbacks() {
        val root = locateComposeRoot()
        val host = root.resolve("host/ComposeMainHost.kt").readText()
        val shell = root.resolve("host/ComposeMochiShell.kt").readText()
        assertTrue(host.contains("data class Style(val value: StyleRouteIntent)"))
        assertTrue(host.contains("data class Settings(val value: SettingsRouteIntent)"))
        assertTrue(host.contains("onStyleIntent(intent.value)"))
        assertTrue(host.contains("onSettingsIntent(intent.value)"))
        assertTrue(host.contains("onStyleEffect"))
        assertTrue(host.contains("onSettingsEffect"))
        assertTrue(host.contains("SettingsRouteSaveFailure.Uncertain("))
        assertTrue(host.contains("Settings save was interrupted before its outcome was delivered."))
        assertTrue(shell.contains("StyleRoute("))
        assertTrue(shell.contains("SettingsRoute("))
        assertTrue(shell.contains("ComposeHostIntent.Style(value)"))
        assertTrue(shell.contains("ComposeHostIntent.Settings(value)"))
        assertTrue(shell.contains("GlobalDockAndFab("))
        assertTrue(shell.contains("ComposeHostIntent.PrimaryNavigation(value)"))
        assertTrue(!shell.contains("get_native_capabilities"))
    }

    @Test
    fun hostExposesTheUnresolvedSettingsSaveFence() {
        val host = locateComposeRoot().resolve("host/ComposeMainHost.kt").readText()
        assertTrue(host.contains("fun hasUnresolvedSettingsSave(): Boolean"))
        assertTrue(host.contains("state.settings.hasUnresolvedSaveFence"))
        assertTrue(
            host.indexOf("fun reconcileStoppedSettingsSave()") <
                host.indexOf("fun hasUnresolvedSettingsSave(): Boolean"),
        )
    }

    @Test
    fun restoredFeatureRoutesWaitForBridgeReadinessBeforeActivation() {
        val connecting = Issue14UiState(
            lifecycle = LifecycleState.STARTED,
            connection = ConnectionState.CONNECTING,
            route = "settings",
        )
        assertTrue(!shouldActivateRegisteredRoute(connecting, connecting))
        assertTrue(!shouldActivateRegisteredRoute(connecting, connecting.copy(connection = ConnectionState.READY)))

        val ready = connecting.copy(
            connection = ConnectionState.READY,
            capabilities = NativeMainCapabilities(
                commands = setOf("list_vocab", "set_vocab_enabled"),
                voice = false,
                overlay = false,
                readyForDistribution = false,
            ),
        )
        assertTrue(shouldActivateRegisteredRoute(connecting, ready))
        assertTrue(!shouldActivateRegisteredRoute(ready, ready))
        assertTrue(shouldActivateRegisteredRoute(ready, ready.copy(route = "style")))
    }

    @Test
    fun productionStartDoesNotActivateRestoredRouteBeforeTheReadyStateSink() {
        val host = locateComposeRoot().resolve("host/ComposeMainHost.kt").readText()
        val start = host.substringAfter("fun onStart()").substringBefore("fun onStop()")
        assertTrue(start.contains("adapter.onStart()"))
        assertTrue(start.contains("adapter.dispatch(Issue14UiIntent.Restore"))
        assertTrue(!start.contains("activateRegisteredRoute("))
        assertTrue(host.contains("shouldActivateRegisteredRoute(previousBridge, next)"))
    }

    private fun locateComposeRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate Compose source root from $cwd")
    }
}
