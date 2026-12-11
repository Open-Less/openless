package com.openless.app.mainui.compose.screens.style

import com.openless.app.mainui.components.StyleSection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StyleModelsTest {
    private fun item(index: Int) = StyleItem(
        id = "style-$index",
        name = "Style $index",
        description = "Description $index",
        enabled = index % 2 == 0,
    )

    @Test
    fun stylePagesAreBoundedAndDefensivelyCopied() {
        val source = MutableList(120, ::item)
        val page = StylePage.bounded(total = 120, items = source)
        source.clear()

        assertEquals(120, page.total)
        assertEquals(MAX_VISIBLE_STYLE_ITEMS, page.items.size)
        assertTrue(page.hasMore)
        assertEquals("style-0", page.items.first().id)
    }

    @Test
    fun publicStylePageConstructorCopiesAndSealsCallerList() {
        val source = MutableList(2, ::item)
        val page = StylePage(total = 2, items = source)

        source.clear()

        assertEquals(2, page.items.size)
        assertFalse(page.hasMore)
        try {
            @Suppress("UNCHECKED_CAST")
            (page.items as MutableList<StyleItem>).clear()
            throw AssertionError("StylePage items must be immutable")
        } catch (_: UnsupportedOperationException) {
            // Expected: the public boundary exposes an unmodifiable snapshot.
        }
    }

    @Test
    fun marketplaceAndTranslationAreExplicitlyUnavailable() {
        val marketplace = StyleUiState.forRoute(StyleRoute.MARKETPLACE)
        val translation = StyleUiState.forRoute(StyleRoute.TRANSLATION)

        assertTrue(marketplace.content is StyleContentState.Unavailable)
        assertTrue(translation.content is StyleContentState.Unavailable)
        assertFalse(reduceStyle(marketplace, StyleIntent.Retry).effect != null)
    }

    @Test
    fun myStylesOutcomeCoversEmptyErrorAndUnavailableStates() {
        val state = StyleUiState.initial()
        val empty = applyStyleLoadOutcome(
            state,
            StyleLoadOutcome.Success(StylePage.bounded(0, emptyList())),
        )
        assertEquals(StyleContentState.Empty(0), empty.content)

        val error = applyStyleLoadOutcome(state, StyleLoadOutcome.Failure("offline"))
        assertEquals(StyleContentState.Error("offline"), error.content)

        val unavailable = applyStyleLoadOutcome(
            state,
            StyleLoadOutcome.Unavailable("native port missing"),
        )
        assertEquals(StyleContentState.Unavailable("native port missing"), unavailable.content)
    }

    @Test
    fun routeSelectionReturnsATypedEffectOnlyForConnectedMyStyles() {
        val marketplace = reduceStyle(
            StyleUiState.initial(),
            StyleIntent.SelectRoute(StyleRoute.MARKETPLACE),
        )
        assertEquals(StyleRoute.MARKETPLACE, marketplace.state.route)
        assertEquals(null, marketplace.effect)

        val myStyles = reduceStyle(
            marketplace.state,
            StyleIntent.SelectRoute(StyleRoute.MY_STYLES),
        )
        assertEquals(StyleContentState.Loading, myStyles.state.content)
        assertEquals(StyleEffect.LoadMyStyles, myStyles.effect)
    }

    @Test
    fun unsupportedRouteNormalizesReadyContentToUnavailable() {
        val ready = StyleContentState.Ready(
            StylePage.bounded(total = 1, items = listOf(item(0))),
        )

        val state = StyleUiState(StyleRoute.MARKETPLACE, ready)

        assertTrue(state.content is StyleContentState.Unavailable)
        assertTrue(reduceStyle(state, StyleIntent.Refresh).state.content is StyleContentState.Unavailable)
    }

    @Test
    fun restorationUsesTheExistingTypedDockSectionIdentity() {
        assertEquals(StyleRoute.MY_STYLES, StyleRoute.fromSection(StyleSection.MY_STYLES))
        assertEquals(StyleRoute.MARKETPLACE, StyleRoute.fromSection(StyleSection.MARKETPLACE))
        assertEquals(StyleRoute.TRANSLATION, StyleRoute.fromSection(StyleSection.TRANSLATION))

        val state = StyleUiState.forRoute(StyleRoute.TRANSLATION)
        val restored = reduceStyle(
            StyleUiState.initial(),
            StyleIntent.Restore(state.saveRestoration()),
        )
        assertEquals(StyleRoute.TRANSLATION, restored.state.route)
        assertTrue(restored.state.content is StyleContentState.Unavailable)
        assertEquals(null, restored.effect)
    }
}
