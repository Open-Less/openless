package com.openless.app.mainui.compose.routes.styles

import com.openless.app.mainui.screens.NativeStyle
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StyleRouteContractTest {
    @Test
    fun staleLoadCannotReplaceTheCurrentStyleRouteGeneration() {
        val initial = StyleRouteState.initial()
        val started = reduceStyleRoute(initial, StyleRouteIntent.Refresh)
        val current = started.state.requestGeneration
        val stale = reduceStyleRoute(
            started.state,
            StyleRouteIntent.LoadSucceeded(0L, page("stale")),
        )
        assertEquals(started.state, stale.state)

        val ready = reduceStyleRoute(
            started.state,
            StyleRouteIntent.LoadSucceeded(current, page("clean")),
        ).state
        assertEquals("clean", (ready.content as StyleRouteContent.Ready).page.items.single().id)
    }

    @Test
    fun editModeExposesRemovalOnlyForRemovableCardsAndPreservesBuiltInCard() {
        val state = StyleRouteState(
            content = StyleRouteContent.Ready(
                StyleRoutePage(2, listOf(item("builtin.raw", removable = false), item("clean"))),
            ),
            editMode = true,
        )
        assertTrue(reduceStyleRoute(state, StyleRouteIntent.RequestRemoveStyle("builtin.raw")).effect == null)
        assertTrue(
            reduceStyleRoute(state, StyleRouteIntent.RequestRemoveStyle("clean")).effect is StyleRouteEffect.RequestRemoval,
        )
    }

    @Test
    fun nativeBuiltInStyleIdsRemainProtectedWithoutProtectingUserStyles() {
        listOf(
            "builtin.raw",
            "builtin.light",
            "builtin.structured",
            "builtin.formal",
            "openless.intent-reconstruction",
        ).forEach { id ->
            assertFalse(StyleRouteItem.fromNative(NativeStyle(id, id, "description", true)).removable)
        }
        assertTrue(StyleRouteItem.fromNative(NativeStyle("raw", "raw", "description", true)).removable)
        assertTrue(StyleRouteItem.fromNative(NativeStyle("builtin.custom", "custom", "description", true)).removable)
        assertTrue(StyleRouteItem.fromNative(NativeStyle("user.custom", "custom", "description", true)).removable)
    }

    @Test
    fun nativeStyleIdentityIsPreservedBeyondDisplayTextLimit() {
        val id = "style-${"x".repeat(STYLE_ROUTE_MAX_ERROR_LENGTH + 1)}"

        assertEquals(id, StyleRouteItem.fromNative(NativeStyle(id, "name", "description", true)).id)
    }

    @Test
    fun routeSourceUsesOwnedSearchAndReservesDockTailWithoutPlatformAccess() {
        val source = locateRouteRoot().resolve("styles/StyleRoute.kt").readText()
        assertTrue(source.contains("OpenLessSearchField"))
        assertTrue(source.contains("dockClearance"))
        assertTrue(source.contains("StyleRouteSemantics.DOCK_CLEARANCE"))
        assertTrue(!source.contains("android.content.Context"))
        assertTrue(!source.contains("JNI"))
    }

    private fun item(id: String, removable: Boolean = true) = StyleRouteItem(
        id = id,
        name = id,
        description = "description",
        enabled = true,
        removable = removable,
    )

    private fun page(id: String) = StyleRoutePage(1, listOf(item(id)))

    private fun locateRouteRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose/routes") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate route source root from $cwd")
    }
}
