package com.openless.app.mainui.compose.routes.settings

import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsRouteContractTest {
    @Test
    fun saveRequestIsTypedAndRejectsInvalidRetentionInput() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = SettingsRouteState.ready(snapshot)
        val invalid = reduceSettingsRoute(edited, SettingsRouteIntent.SetRetentionDaysText("-1"))
        assertEquals(null, invalid.state.saveRequest())
        assertTrue(invalid.state.feedback is SettingsRouteFeedback.Idle)

        val valid = reduceSettingsRoute(
            edited,
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val effect = reduceSettingsRoute(valid.state, SettingsRouteIntent.Save).effect
        assertTrue(effect is SettingsRouteEffect.Save)
        assertEquals(4L, (effect as SettingsRouteEffect.Save).request.expectedRevision)
    }

    @Test
    fun saveCompletionInstallsTheAuthoritativeDraftAndExposesTypedFeedback() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saving = reduceSettingsRoute(edited.state, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save
        val authoritative = SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 45, true, 5L)

        val completed = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(effect.generation, authoritative),
        ).state

        assertEquals(SettingsRouteLoad.Ready(authoritative), completed.load)
        assertEquals(SettingsRouteDraft.from(authoritative), completed.draft)
        assertEquals(SettingsRouteFeedback.Saved(5L), completed.feedback)
        assertEquals(0L, completed.requestGeneration)
        assertEquals(null, completed.saveRequest())
    }

    @Test
    fun saveFailuresLeaveTypedEditableOrUncertainStatesAndIgnoreStaleCompletions() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saving = reduceSettingsRoute(edited.state, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save

        val error = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveFailed(effect.generation, SettingsRouteSaveFailure.Error("offline")),
        ).state
        assertTrue(error.feedback is SettingsRouteFeedback.Error)
        assertTrue(error.canEdit)
        assertEquals(saving.state.load, error.load)

        val conflict = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveFailed(
                effect.generation,
                SettingsRouteSaveFailure.Conflict(expectedRevision = 4L, actualRevision = 5L),
            ),
        ).state
        assertEquals(SettingsRouteFeedback.Conflict(4L, 5L), conflict.feedback)
        assertTrue(conflict.canEdit)

        val uncertain = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveFailed(effect.generation, SettingsRouteSaveFailure.Uncertain("unknown outcome")),
        ).state
        assertEquals(SettingsRouteFeedback.Uncertain("unknown outcome"), uncertain.feedback)
        assertFalse(uncertain.canEdit)

        val stale = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(effect.generation - 1L, SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 1, false, 6L)),
        )
        assertEquals(saving.state, stale.state)

        val duplicate = reduceSettingsRoute(
            error,
            SettingsRouteIntent.SaveSucceeded(effect.generation, SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 1, false, 6L)),
        )
        assertEquals(error, duplicate.state)
    }

    @Test
    fun staleLoadCannotJumpTheSettingsRouteAndVersionIsAStableRootContract() {
        val initial = SettingsRouteState.initial()
        val firstLoad = reduceSettingsRoute(initial, SettingsRouteIntent.RetryLoad)
        val firstReady = reduceSettingsRoute(
            firstLoad.state,
            SettingsRouteIntent.LoadSucceeded(firstLoad.state.requestGeneration, SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 1, false, 1L)),
        )
        assertEquals(firstLoad.state.requestGeneration, firstReady.state.requestGeneration)

        val secondLoad = reduceSettingsRoute(firstReady.state, SettingsRouteIntent.RetryLoad)
        val secondReady = reduceSettingsRoute(
            secondLoad.state,
            SettingsRouteIntent.LoadSucceeded(secondLoad.state.requestGeneration, SettingsRouteSnapshot(SettingsRouteTheme.DARK, 2, true, 2L)),
        )
        val stale = reduceSettingsRoute(
            secondReady.state,
            SettingsRouteIntent.LoadSucceeded(firstLoad.state.requestGeneration, SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 3, false, 3L)),
        )
        assertEquals(secondReady.state, stale.state)
        assertEquals("OpenLess 0.1.0", SETTINGS_ROUTE_VERSION)
    }

    @Test
    fun searchSectionsUseDisplayedValuesForVisibilityAndEmptyState() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)

        val appearance = settingsRouteSearchSections(snapshot, "System")
        assertTrue(appearance.appearance.isNotEmpty())
        assertTrue(appearance.hasVisibleSections)

        val retention = settingsRouteSearchSections(snapshot, "retention")
        assertTrue(retention.retention.isNotEmpty())
        assertTrue(retention.hasVisibleSections)
    }

    @Test
    fun routeSourceUsesLiquidSearchSectionsAndFullDockClearanceWithoutPlatformAccess() {
        val source = locateRouteRoot().resolve("settings/SettingsRoute.kt").readText()
        assertTrue(source.contains("OpenLessSearchField"))
        assertTrue(source.contains("Input & voice"))
        assertTrue(source.contains("Help & about"))
        assertTrue(source.contains("SETTINGS_ROUTE_VERSION"))
        assertTrue(source.contains("dockClearance"))
        assertTrue(!source.contains("android.content.Context"))
        assertTrue(!source.contains("Activity"))
        assertTrue(!source.contains("JNI"))
    }

    private fun locateRouteRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose/routes") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate route source root from $cwd")
    }
}
