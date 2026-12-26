package com.openless.app.mainui.compose.routes.home

import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.compose.assembly.SettingsEntry
import com.openless.app.mainui.compose.assembly.settingsDestinationUnavailableMessage
import com.openless.app.mainui.compose.assembly.settingsEntryForShortcut
import com.openless.app.mainui.compose.overview.OverviewActivityState
import com.openless.app.mainui.compose.overview.OverviewBackendState
import com.openless.app.mainui.compose.overview.OverviewCaptureState
import com.openless.app.mainui.compose.overview.OverviewDistributionState
import com.openless.app.mainui.compose.overview.OverviewHistoryState
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.overview.OverviewPermissionState
import com.openless.app.mainui.compose.overview.OverviewShortcutDestination
import com.openless.app.mainui.compose.overview.OverviewStatistics
import com.openless.app.mainui.compose.overview.OverviewStatisticsState
import com.openless.app.mainui.compose.overview.OverviewUiState
import com.openless.app.mainui.compose.overview.overviewStatisticsState
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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

    @Test fun routeSemanticsReserveStatisticsShortcutsAndDockClearance() {
        assertEquals("home.route", HomeRouteSemantics.ROOT)
        assertEquals("home.brand", HomeRouteSemantics.BRAND)
        assertEquals("home.hero", HomeRouteSemantics.HERO)
        assertEquals("home.statistics.card", HomeRouteSemantics.STATISTICS_CARD)
        assertEquals("home.statistics.empty", HomeRouteSemantics.STATISTICS_EMPTY)
        assertEquals("home.statistics.unavailable", HomeRouteSemantics.STATISTICS_UNAVAILABLE)
        assertEquals("home.shortcuts", HomeRouteSemantics.SHORTCUTS)
        assertEquals(
            listOf(
                "home.shortcut.speechMethod",
                "home.shortcut.keyboardPrefs",
                "home.shortcut.typingPrefs",
                "home.shortcut.installation",
            ),
            OverviewShortcutDestination.entries.map(HomeRouteSemantics::shortcut),
        )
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

    @Test fun statisticsUseOnlyTheAuthoritativeRetainedRecordSnapshot() {
        assertEquals(
            OverviewStatisticsState.Loaded(
                OverviewStatistics(totalChars = null, records = 7, savedMinutes = null),
            ),
            overviewStatisticsState(OverviewUiState(history = OverviewHistoryState.Loaded(7))),
        )
        assertEquals(
            OverviewStatisticsState.FirstUse,
            overviewStatisticsState(OverviewUiState(history = OverviewHistoryState.Loaded(0))),
        )
        assertEquals(
            OverviewStatisticsState.Loading,
            overviewStatisticsState(OverviewUiState(history = OverviewHistoryState.Loading)),
        )
        assertEquals(
            OverviewStatisticsState.Error("history unavailable", canRetry = false),
            overviewStatisticsState(
                OverviewUiState(history = OverviewHistoryState.Error("history unavailable", canRetry = false)),
            ),
        )
    }

    @Test fun fourShortcutsKeepWireframeIdsLabelsAndIndependentSettingsDestinations() {
        assertEquals(
            listOf("speechMethod", "keyboardPrefs", "typingPrefs", "installation"),
            OverviewShortcutDestination.entries.map { it.stableId },
        )
        assertEquals(
            listOf("语音设置", "键盘设置", "打字设置", "添加键盘"),
            OverviewShortcutDestination.entries.map(::homeShortcutLabel),
        )
        assertEquals(4, OverviewShortcutDestination.entries.map(::homeShortcutIcon).toSet().size)
        val destinations = OverviewShortcutDestination.entries.map(::settingsEntryForShortcut)
        assertEquals(4, destinations.toSet().size)
        assertEquals(
            listOf(SettingsEntry.Voice, SettingsEntry.Keyboard, SettingsEntry.Typing, SettingsEntry.Installation),
            destinations,
        )
        assertEquals(listOf(SettingsEntry.Voice, SettingsEntry.Keyboard, SettingsEntry.Developer), SettingsEntry.links)
        assertNull(settingsDestinationUnavailableMessage(SettingsEntry.Voice))
        assertNull(settingsDestinationUnavailableMessage(SettingsEntry.Keyboard))
        assertTrue(settingsDestinationUnavailableMessage(SettingsEntry.Typing) != null)
        assertTrue(settingsDestinationUnavailableMessage(SettingsEntry.Installation) != null)
    }

    @Test fun mountedHomeRouteRendersStatisticsCardAndFourIndependentShortcutCards() {
        val root = locateComposeRoot()
        val route = root.resolve("routes/home/HomeRoute.kt").readText()
        listOf(
            "overviewStatisticsState(state)",
            "onIntent(OverviewIntent.OpenHistory)",
            "onShortcut(OverviewShortcutDestination.Installation)",
            "HomeShortcutGrid(onShortcut, shortcutOwner)",
            "onAction = key(shortcutOwner) { rememberFirstUseAction(onShortcut) }",
            "OpenLessStatisticsCard(",
            "OpenLessHomeShortcutCard(",
            "OpenLessEmptyState(",
            "OverviewShortcutDestination.entries.chunked(2)",
            "HomeRouteSemantics.shortcut(destination)",
        ).forEach { assertTrue("HomeRoute is missing $it", route.contains(it)) }
        // Neither binding may satisfy the other one's foreground ownership contract.
        val empty = route.substringAfter("OverviewStatisticsState.FirstUse ->").substringBefore("is OverviewStatisticsState.Loaded")
        val shortcut = route.substringAfter("OpenLessHomeShortcutCard(").substringBefore("onClick = { onShortcut(destination) }")
        assertTrue(empty.contains("actionKey = shortcutOwner"))
        assertTrue(shortcut.contains("actionKey = shortcutOwner"))

        val shell = root.resolve("host/ComposeMochiShell.kt").readText()
        assertFalse(shell.contains("OverviewShortcuts("))
        val home = shell.substringAfter("PrimaryRouteId.HOME -> key(").substringBefore("PrimaryRouteId.HISTORY -> key(")
        assertTrue(home.contains("onShortcut = rememberHomeShortcut(state, primary, preferencesState, openSettings)"))
        assertTrue(shell.contains("else open(settingsEntryForShortcut(destination))"))
        assertTrue(shell.contains("slot.value = settingsEntryForShortcut(destination)"))

        val links = root.resolve("assembly/SettingsLinks.kt").readText()
        assertTrue(links.contains("fun settingsEntryForShortcut(destination: OverviewShortcutDestination): SettingsEntry"))
        assertTrue(links.contains("SettingsEntry.links.forEach"))

        val secondary = root.resolve("assembly/SecondarySettings.kt").readText()
        assertTrue(secondary.contains("settingsDestinationUnavailableMessage(entry)"))
        assertTrue(secondary.contains("OpenLessEmptyState("))
    }

    @Test fun lowerHalfProductionSourcesContainNoWireframeSampleNumbers() {
        val root = locateComposeRoot()
        val sources = listOf(
            "routes/home/HomeRoute.kt",
            "overview/OverviewStatistics.kt",
            "overview/OverviewUiModels.kt",
            "designsystem/OpenLessHomeCards.kt",
            "assembly/SettingsLinks.kt",
            "assembly/SecondarySettings.kt",
        ).associateWith { root.resolve(it).readText() }
        val samples = listOf("12,480", "184", "42")
        samples.forEach { sample ->
            sources.forEach { (path, source) ->
                assertFalse("$path contains wireframe sample $sample", containsWireframeSample(source, sample))
            }
        }
    }

    private fun containsWireframeSample(source: String, sample: String): Boolean {
        // Keep raw and escaped string literals intact, even when their text looks like a float.
        val quoted = """("{3}[\s\S]*?"{3}|"(?:[^"\\\r\n]++|\\.)*")"""
        val fraction = """(?<![\w.])0?\.\d+[fF]\b"""
        val searchable = Regex("$quoted|$fraction").replace(source) { match ->
            match.groups[1]?.value ?: " "
        }
        return searchable.contains(sample)
    }

    @Test fun sampleGuardAllowsFractionalMotionCoefficients() {
        assertFalse(containsWireframeSample("floatArrayOf(0f, .42f, .92f, 1f)", "42"))
        assertFalse(containsWireframeSample("val weight = 0.42f", "42"))
    }

    @Test fun sampleGuardStillRejectsNumbersAndDisplayTextAlongsideCoefficients() {
        for (sample in listOf("184", "42")) {
            assertTrue(containsWireframeSample("val count = $sample", sample))
            assertTrue(containsWireframeSample("val count = ${sample}L", sample))
            assertTrue(containsWireframeSample("val label = \"$sample\"", sample))
            assertTrue(containsWireframeSample("val label = \"${sample}分钟\"", sample))
        }
        assertTrue(containsWireframeSample("val label = \"12,480 字\"", "12,480"))
        assertTrue(containsWireframeSample("val scale = .42f; val minutes = 42L", "42"))
        assertTrue(containsWireframeSample("val scale = 0.42f; val label = \"42分钟\"", "42"))
        assertTrue(containsWireframeSample("val label = \".42f\"", "42"))
        assertTrue(containsWireframeSample("val label = \"\"\"0.42f\"\"\"", "42"))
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
