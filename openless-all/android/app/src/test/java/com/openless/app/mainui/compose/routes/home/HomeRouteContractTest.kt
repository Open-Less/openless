package com.openless.app.mainui.compose.routes.home

import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.compose.overview.OverviewActivityState
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewCaptureState
import com.openless.app.mainui.compose.overview.OverviewDistributionState
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewPermissionState
import com.openless.app.mainui.compose.overview.OverviewUiState
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HomeRouteContractTest {
    @Test fun overviewStatesRemainVisibleAtRouteBoundary() {
        val state = OverviewUiState(
            backend = OverviewBackendState.Ready(
                com.openless.app.mainui.screens.NativeMainCapabilities(
                    commands = emptySet(),
                    voice = true,
                    overlay = false,
                    readyForDistribution = true,
                ),
            ),
            capture = OverviewCaptureState.Connected,
            permission = OverviewPermissionState.Granted,
            distribution = OverviewDistributionState.Ready,
            history = OverviewHistoryState.Loaded(4),
            activity = OverviewActivityState.Empty,
            recording = MainRecordingState(available = true),
        )

        assertEquals(4, (state.history as OverviewHistoryState.Loaded).count)
        assertEquals(OverviewActivityState.Empty, state.activity)
        assertTrue(state.capture is OverviewCaptureState.Connected)
        assertTrue(state.recording.available)
    }

    @Test fun routeSemanticsReserveCardsAndDockClearance() {
        assertEquals("home.route", HomeRouteSemantics.ROOT)
        assertEquals("home.brand", HomeRouteSemantics.BRAND)
        assertEquals("home.hero", HomeRouteSemantics.HERO)
        assertEquals("home.history.card", HomeRouteSemantics.HISTORY_CARD)
        assertEquals("home.activity.card", HomeRouteSemantics.ACTIVITY_CARD)
    }

    @Test fun recoverableBackendErrorUsesTypedStartupRetryOnlyWhenAllowed() {
        assertEquals(
            OverviewIntent.RetryStartup,
            homeStartupRetryIntent(OverviewBackendState.Error("startup failed", canRetry = true)),
        )
        assertEquals(
            null,
            homeStartupRetryIntent(OverviewBackendState.Error("native unavailable", canRetry = false)),
        )
    }

    @Test fun recordingCardResolvesTheSameDesignSystemThemeAsTheRoute() {
        val root = locateComposeRoot()
        val routeSource = root.resolve("routes/home/HomeRoute.kt").readText()
        val cardSource = root.resolve("overview/OverviewRecordingCard.kt").readText()

        assertFalse(routeSource.contains("OverviewRecordingCard("))
        assertFalse(routeSource.contains("HomeStatusCard("))
        assertTrue(root.resolve("overview/OverviewScreen.kt").readText().contains("OverviewRecordingCard("))
        assertTrue(routeSource.contains("OpenLessBrandBar("))
        assertTrue(routeSource.contains("HomePosters()"))
        assertTrue(routeSource.contains("rememberScrollState(initialScrollPosition.value)"))
        assertTrue(routeSource.contains("tokens.spacing.dockClearance"))
        assertTrue(routeSource.contains("homeStartupRetryIntent(startup)"))
        val posters = root.resolve("designsystem/OpenLessPosters.kt").readText()
        assertTrue(posters.contains("PosterCarousel(pager,"))
        assertTrue(posters.contains("PosterPageControl("))
        assertTrue(posters.contains("maxOf(224.dp.roundToPx(), tallest)"))
        assertTrue(posters.contains("captions.maxOf { it.height }"))
        assertTrue(posters.contains("tokens.motion.reduced"))
        assertFalse(routeSource.contains("com.openless.app.mainui.compose.foundation."))
        assertTrue(cardSource.contains("import com.openless.app.mainui.compose.designsystem.OpenLessTheme"))
        assertFalse(cardSource.contains("com.openless.app.mainui.compose.foundation."))
    }

    private fun locateComposeRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate Compose source root from $cwd")
    }
}
