package com.openless.app.mainui.compose.host

import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryUiState
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.routes.vocab.accumulateRestoredScrollPosition
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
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
    }

    @Test
    fun homeCallbacksKeepOverviewIntentTyped() {
        assertEquals(Issue14UiIntent.RetryStartup, bridgeIntentForOverviewIntent(OverviewIntent.RetryStartup))
        assertEquals(null, bridgeIntentForOverviewIntent(OverviewIntent.OpenHistory))
    }

    @Test
    fun bridgeStateProjectsHomeStateWithoutChangingRouteIdentityOrCallingCapabilities() {
        val state = overviewUiStateForBridge(Issue14UiState(connection = ConnectionState.CONNECTING))
        assertTrue(state.backend is com.openless.app.mainui.compose.overview.OverviewBackendState.Connecting)
        assertTrue(state.capability is com.openless.app.mainui.compose.overview.OverviewCapabilityState.Unknown)
    }

    @Test
    fun hostOverviewHistoryStateRejectsHugeTotalsWithoutBreakingStateInvariants() {
        assertEquals(
            OverviewHistoryState.Error("Retained record count is unavailable.", canRetry = false),
            overviewUiStateForHost(
                Issue14UiState(connection = ConnectionState.CONNECTING),
                HistoryUiState(listPhase = HistoryListPhase.Ready, total = Int.MAX_VALUE),
            ).history,
        )
        assertEquals(
            OverviewHistoryState.Loaded(7),
            overviewUiStateForHost(
                Issue14UiState(connection = ConnectionState.CONNECTING),
                HistoryUiState(listPhase = HistoryListPhase.Ready, total = 7),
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

    private fun locateComposeRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate Compose source root from $cwd")
    }
}
