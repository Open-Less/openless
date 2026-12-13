package com.openless.app.mainui.compose.host

import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.navigation.PrimaryRouteId
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.compose.routes.vocab.VocabularyFilter
import com.openless.app.mainui.compose.routes.vocab.VocabularyRouteIntent
import com.openless.app.mainui.compose.routes.vocab.accumulateRestoredScrollPosition
import com.openless.app.mainui.screens.NativeVocabulary
import java.nio.file.Files
import java.nio.file.Path
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import kotlin.io.path.readText
import org.junit.Test

class ComposeHostRouteContractTest {
    @Test
    fun registryOwnsOnlyM6HomeAndVocabularyRootRoutes() {
        assertEquals(
            listOf(PrimaryRouteId.HOME, PrimaryRouteId.VOCABULARY),
            ComposeHostRouteRegistry.registrations.map { it.id },
        )
        assertEquals(
            listOf("overview", "vocabulary"),
            ComposeHostRouteRegistry.registrations.map { it.bridgeRoute },
        )
        assertEquals(PrimaryRouteId.HOME, ComposeHostRouteRegistry.registrationFor("overview")?.id)
        assertEquals(PrimaryRouteId.VOCABULARY, ComposeHostRouteRegistry.registrationFor("VOCABULARY")?.id)
        assertNull(ComposeHostRouteRegistry.registrationFor("history"))
        assertNull(ComposeHostRouteRegistry.registrationFor("style"))
        assertNull(ComposeHostRouteRegistry.registrationFor("settings"))
        assertEquals(PrimaryRouteId.HOME, ComposeHostRouteRegistry.registrationFor(" overview ")?.id)
    }

    @Test
    fun homeCallbacksKeepOverviewIntentTypedAndDelegateSharedDestinationsToBridgeNavigation() {
        assertEquals(
            Issue14UiIntent.RetryStartup,
            bridgeIntentForOverviewIntent(OverviewIntent.RetryStartup),
        )
        assertEquals(
            Issue14UiIntent.Navigate("history", "translation"),
            bridgeIntentForOverviewIntent(OverviewIntent.OpenHistory, section = "translation"),
        )
        assertEquals(
            Issue14UiIntent.Navigate("settings", "marketplace"),
            bridgeIntentForOverviewIntent(OverviewIntent.OpenSettings, section = "marketplace"),
        )
        assertNull(bridgeIntentForOverviewIntent(OverviewIntent.StartRecording))
    }

    @Test
    fun vocabularyCallbacksKeepRouteIntentTypedAndUseTheExistingIssue14Boundary() {
        val row = NativeVocabulary("v1", "hello", "", enabled = true)
        assertEquals(
            Issue14UiIntent.RefreshVocabulary,
            bridgeIntentForVocabularyIntent(VocabularyRouteIntent.Refresh),
        )
        assertEquals(
            Issue14UiIntent.SetVocabularyEnabled("v1", false),
            bridgeIntentForVocabularyIntent(VocabularyRouteIntent.ToggleEnabled(row)),
        )
        assertNull(bridgeIntentForVocabularyIntent(VocabularyRouteIntent.Add))
        assertNull(bridgeIntentForVocabularyIntent(VocabularyRouteIntent.Menu))
        assertNull(bridgeIntentForVocabularyIntent(VocabularyRouteIntent.SetFilter(VocabularyFilter.ALL)))
    }

    @Test
    fun bridgeStateProjectsHomeStateWithoutChangingRouteIdentityOrCallingCapabilities() {
        val state = overviewUiStateForBridge(
            Issue14UiState(connection = ConnectionState.CONNECTING),
        )
        assertTrue(state.backend is com.openless.app.mainui.compose.overview.OverviewBackendState.Connecting)
        assertTrue(state.capability is com.openless.app.mainui.compose.overview.OverviewCapabilityState.Unknown)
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
        assertEquals(
            Issue14UiIntent.Restore(
                com.openless.app.mainui.compose.bridge.Issue14Restoration(
                    route = "overview",
                    section = "my-styles",
                    scrollPositions = mapOf("overview:my-styles" to 19, "vocabulary:my-styles" to 7),
                    backStack = listOf("overview:my-styles"),
                    uncertainMutation = false,
                ),
            ),
            scrollPositionRestoreIntent(state, ScrollPositionPx(19)),
        )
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
    fun hostChromeRemainsVisibleForRegisteredRoutes() {
        val source = locateComposeRoot().resolve("host/ComposeMochiShell.kt").readText()
        val routeBlock = source.substringAfter(
            "when (ComposeHostRouteRegistry.registrationFor(state.bridge.route)?.id)",
        ).substringBefore("ComposeHostChrome(state = state, onIntent = onIntent)")
        assertTrue(routeBlock.contains("PrimaryRouteId.HOME"))
        assertTrue(routeBlock.contains("PrimaryRouteId.VOCABULARY"))
        assertTrue(!routeBlock.contains("ComposeHostIntent.ReturnToViews"))
        assertTrue(!routeBlock.contains("ComposeHostIntent.DismissMigrationNotice"))
        assertTrue(source.indexOf("ComposeHostChrome(state = state, onIntent = onIntent)") < source.indexOf("OpenLessDock("))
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