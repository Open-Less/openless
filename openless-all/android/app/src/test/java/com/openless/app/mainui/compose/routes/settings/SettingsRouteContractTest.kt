package com.openless.app.mainui.compose.routes.settings

import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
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
    fun staleLoadCannotJumpTheSettingsRouteAndVersionIsAStableRootContract() {
        val initial = SettingsRouteState.initial()
        val started = reduceSettingsRoute(initial, SettingsRouteIntent.RetryLoad)
        val stale = reduceSettingsRoute(
            started.state,
            SettingsRouteIntent.LoadSucceeded(0L, SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 1, false, 1L)),
        )
        assertEquals(started.state, stale.state)
        assertEquals("OpenLess 0.1.0", SETTINGS_ROUTE_VERSION)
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
