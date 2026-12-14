package com.openless.app.mainui.compose.routes.styles

import com.openless.app.mainui.screens.NativeScreenData
import com.openless.app.mainui.screens.NativeStyle
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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
    fun reducerRejectsCraftedBuiltInRemovalButAllowsUserStyleRemoval() {
        val state = StyleRouteState(
            content = StyleRouteContent.Ready(
                StyleRoutePage(2, listOf(item("builtin.raw"), item("clean"))),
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

    @Test
    fun nativeActiveFlagOwnsTheActiveStyleIdentity() {
        val payload = JSONArray()
            .put(JSONObject().put("id", "builtin.raw").put("name", "Raw")
                .put("description", "").put("enabled", true).put("active", true))
            .put(JSONObject().put("id", "custom.one").put("name", "Custom")
                .put("description", "").put("enabled", true).put("active", false))
        val native = NativeScreenData.styles(payload)
        val page = StyleRoutePage.fromNative(native) ?: error("Style page was not admitted")

        assertEquals(listOf(true, false), page.items.map { it.active })
        val loaded = reduceStyleRoute(
            StyleRouteState.initial(),
            StyleRouteIntent.LoadSucceeded(0L, page),
        ).state
        assertEquals("builtin.raw", loaded.activeStyleId)
    }

    @Test
    fun missingNativeActiveFlagNeverClaimsAnActiveStyle() {
        val payload = JSONArray().put(
            JSONObject().put("id", "builtin.raw").put("name", "Raw")
                .put("description", "").put("enabled", true),
        )
        val page = StyleRoutePage.fromNative(NativeScreenData.styles(payload))
            ?: error("Style page was not admitted")

        assertFalse(page.items.single().active)
        assertNull(
            reduceStyleRoute(StyleRouteState.initial(), StyleRouteIntent.LoadSucceeded(0L, page))
                .state.activeStyleId,
        )
    }

    @Test
    fun selectingAStyleFailsClosedWithoutAnActivationPort() {
        val page = StyleRoutePage(
            2,
            listOf(
                StyleRouteItem(id = "builtin.raw", name = "Raw", description = "", enabled = true, active = true),
                StyleRouteItem(id = "custom.one", name = "Custom", description = "", enabled = true),
            ),
        )
        val loaded = reduceStyleRoute(
            StyleRouteState.initial(),
            StyleRouteIntent.LoadSucceeded(0L, page),
        ).state

        val rejected = reduceStyleRoute(loaded, StyleRouteIntent.SelectStyle("custom.one"))
        assertEquals("builtin.raw", rejected.state.activeStyleId)
        assertEquals(STYLE_ROUTE_SELECTION_UNAVAILABLE, rejected.state.selectionNotice)
        assertNull(rejected.effect)

        // The backend-reported active pack stays a no-op instead of an error.
        assertEquals(loaded, reduceStyleRoute(rejected.state, StyleRouteIntent.SelectStyle("builtin.raw")).state)
        // Unknown identities stay silent no-ops.
        assertEquals(loaded, reduceStyleRoute(loaded, StyleRouteIntent.SelectStyle("missing")).state)
    }

    @Test
    fun routeRendersTheFailClosedSelectionNotice() {
        val source = locateRouteRoot().resolve("styles/StyleRoute.kt").readText()
        assertTrue(source.contains("state.selectionNotice?.let"))
        assertTrue(source.contains("StyleRouteSemantics.NOTICE"))
    }

    @Test
    fun unavailableRemovalPreservesTheLoadedPageAndUsesNoticeFeedback() {
        val page = StyleRoutePage(2, listOf(item("builtin.raw"), item("clean")))
        val loaded = reduceStyleRoute(
            StyleRouteState.initial(),
            StyleRouteIntent.LoadSucceeded(0L, page),
        ).state
        assertEquals(StyleRouteContent.Ready(page), loaded.content)

        val rejected = reduceStyleRoute(loaded, StyleRouteIntent.RemovalUnavailable("clean"))
        assertEquals(loaded.content, rejected.state.content)
        assertEquals(loaded.activeStyleId, rejected.state.activeStyleId)
        assertEquals(STYLE_ROUTE_REMOVAL_UNAVAILABLE, rejected.state.selectionNotice)
        assertNull(rejected.effect)
        assertTrue(rejected.state.content !is StyleRouteContent.Error)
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
