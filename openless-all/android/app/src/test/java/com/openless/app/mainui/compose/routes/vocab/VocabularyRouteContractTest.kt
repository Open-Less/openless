package com.openless.app.mainui.compose.routes.vocab

import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiError
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.screens.NativeVocabulary
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class VocabularyRouteContractTest {
    private val rows = listOf(
        NativeVocabulary("automatic", "hello", "", enabled = true),
        NativeVocabulary("manual", "world", "user note", enabled = false),
    )

    @Test fun segmentedFiltersUseTypedVocabularyPresentationFields() {
        assertEquals(listOf("automatic"), filterVocabularyRows(rows, VocabularyFilter.AUTOMATIC).map { it.id })
        assertEquals(listOf("manual"), filterVocabularyRows(rows, VocabularyFilter.MANUAL).map { it.id })
        assertEquals(listOf("automatic", "manual"), filterVocabularyRows(rows, VocabularyFilter.ALL).map { it.id })
    }

    @Test fun rootActionsAndStateTagsRemainStable() {
        assertEquals("vocabulary.add", VocabularyRouteSemantics.ADD)
        assertEquals("vocabulary.menu", VocabularyRouteSemantics.MENU)
        assertEquals("vocabulary.filters", VocabularyRouteSemantics.FILTERS)
        assertEquals("vocabulary.loading", VocabularyRouteSemantics.LOADING)
        assertEquals("vocabulary.empty", VocabularyRouteSemantics.EMPTY)
        assertEquals("vocabulary.error", VocabularyRouteSemantics.ERROR)
        assertEquals("vocabulary.retry", VocabularyRouteSemantics.RETRY)
        assertTrue(VocabularyRouteSemantics.row("word").startsWith("vocabulary.row."))
    }

    @Test fun vocabularyLoadFailureKeepsTypedRefreshRecoveryForEmptyAndStaleRows() {
        val emptyFailure = Issue14UiState(
            connection = ConnectionState.READY,
            error = Issue14UiError.OperationFailed("load failed"),
        )
        val staleFailure = emptyFailure.copy(vocabulary = rows)
        val startupFailure = Issue14UiState(connection = ConnectionState.FAILED)

        assertEquals(Issue14UiIntent.RefreshVocabulary, vocabularyRecoveryIntent(emptyFailure))
        assertEquals(Issue14UiIntent.RefreshVocabulary, vocabularyRecoveryIntent(staleFailure))
        assertEquals(Issue14UiIntent.RetryStartup, vocabularyRecoveryIntent(startupFailure))
    }

    @Test fun showAllSelectionUpdatesRouteStateAndEmitsTypedIntent() {
        var activeFilter = VocabularyFilter.MANUAL
        var emitted: VocabularyRouteIntent? = null

        applyVocabularyFilterSelection(
            candidate = VocabularyFilter.ALL,
            setActiveFilter = { activeFilter = it },
            onIntent = { emitted = it },
        )

        assertEquals(VocabularyFilter.ALL, activeFilter)
        assertEquals(VocabularyRouteIntent.SetFilter(VocabularyFilter.ALL), emitted)
    }

    @Test
    fun overflowAndGlobalFabRemainDifferentTypedRoutes() {
        val source = locateComposeRoot().resolve("host/ComposeMochiShell.kt").readText()
        val mainHost = locateComposeRoot().resolve("host/ComposeMainHost.kt").readText()
        val host = locateComposeRoot().resolve("host/ComposeHostRoutes.kt").readText()
        assertTrue(source.contains("VocabularyRouteIntent.Menu"))
        assertTrue(source.contains("GlobalDockAndFab"))
        assertTrue(source.contains("FabPortal"))
        assertTrue(mainHost.contains("ComposeHostIntent.PrimaryNavigation"))
        assertTrue(host.contains("VocabularyRouteIntent.Menu"))
    }

    @Test
    fun filterSelectionIsRetainedByTheRouteOwnerAcrossStateProjection() {
        var activeFilter = VocabularyFilter.MANUAL
        var emitted: VocabularyRouteIntent? = null
        applyVocabularyFilterSelection(
            candidate = VocabularyFilter.MANUAL,
            setActiveFilter = { activeFilter = it },
            onIntent = { emitted = it },
        )

        val projected = Issue14UiState(vocabulary = rows, vocabularyLoading = false)
        assertEquals(VocabularyFilter.MANUAL, activeFilter)
        assertEquals(VocabularyRouteIntent.SetFilter(VocabularyFilter.MANUAL), emitted)
        assertEquals(listOf("manual"), filterVocabularyRows(projected.vocabulary, activeFilter).map { it.id })
    }

    @Test fun listSemanticsBindToTheRouteLazyColumnWithoutChangingItsLayout() {
        val source = locateComposeRoot().resolve("routes/vocab/VocabularyRoute.kt").readText()
        val list = source.substringAfter("LazyColumn(").substringBefore(") {")

        assertTrue(list.contains(".testTag(VocabularyRouteSemantics.LIST)"))
        assertTrue(list.contains("state = listState"))
        assertTrue(list.contains(".weight(1f)"))
        assertTrue(list.contains(".padding(horizontal = tokens.spacing.page)"))
        assertTrue(list.contains("contentPadding"))
        assertTrue(source.contains(".testTag(VocabularyRouteSemantics.ROOT)"))
        assertTrue(source.contains(".testTag(VocabularyRouteSemantics.LARGE_TITLE)"))
    }

    private fun locateComposeRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate Compose source root from $cwd")
    }
}
