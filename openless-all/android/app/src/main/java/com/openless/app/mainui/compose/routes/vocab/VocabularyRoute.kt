package com.openless.app.mainui.compose.routes.vocab

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.geometry.Offset
import kotlin.math.roundToInt
import kotlinx.coroutines.flow.first

import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiError
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.MutationState
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.designsystem.OpenLessTokens
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.screens.NativeVocabulary

internal fun accumulateRestoredScrollPosition(currentPosition: Int, consumed: Int): Int =
    (currentPosition + consumed).coerceAtLeast(0)

@Immutable
enum class VocabularyFilter(val label: String) {
    ALL("All"),
    AUTOMATIC("Automatic"),
    MANUAL("Manual"),
}

sealed interface VocabularyRouteIntent {
    data object Add : VocabularyRouteIntent
    data object Menu : VocabularyRouteIntent
    data object Refresh : VocabularyRouteIntent
    data class SetFilter(val filter: VocabularyFilter) : VocabularyRouteIntent
    data class ToggleEnabled(val row: NativeVocabulary) : VocabularyRouteIntent
}

/** Stable semantics for the P02 vocabulary root route. */
object VocabularyRouteSemantics {
    const val ROOT = "vocabulary.route"
    const val LARGE_TITLE = "vocabulary.large.title"
    const val COMPACT_TITLE = "vocabulary.compact.title"
    const val ADD = "vocabulary.add"
    const val MENU = "vocabulary.menu"
    const val FILTERS = "vocabulary.filters"
    const val LIST = "vocabulary.list"
    const val LOADING = "vocabulary.loading"
    const val EMPTY = "vocabulary.empty"
    const val ERROR = "vocabulary.error"
    const val RETRY = "vocabulary.retry"
    fun row(id: String) = "vocabulary.row.$id"
    fun toggle(id: String) = "vocabulary.toggle.$id"
}

internal fun vocabularyRecoveryIntent(state: Issue14UiState): Issue14UiIntent? = when {
    state.vocabularyLoading -> null
    state.connection == ConnectionState.FAILED -> Issue14UiIntent.RetryStartup
    state.connection == ConnectionState.READY && state.error != null -> Issue14UiIntent.RefreshVocabulary
    else -> null
}

internal fun applyVocabularyFilterSelection(
    candidate: VocabularyFilter,
    setActiveFilter: (VocabularyFilter) -> Unit,
    onIntent: (VocabularyRouteIntent) -> Unit,
) {
    setActiveFilter(candidate)
    onIntent(VocabularyRouteIntent.SetFilter(candidate))
}

@Composable
fun VocabularyRoute(
    state: Issue14UiState,
    filter: VocabularyFilter = VocabularyFilter.ALL,
    onIntent: (VocabularyRouteIntent) -> Unit,
    onBridgeIntent: (Issue14UiIntent) -> Unit,
    initialScrollPosition: ScrollPositionPx = ScrollPositionPx(0),
    onScrollPositionChanged: (ScrollPositionPx) -> Unit = {},
    modifier: Modifier = Modifier,
    reserveDockClearance: Boolean = true,
) {
    val tokens = OpenLessTheme.tokens
    var activeFilter by remember(filter) { mutableStateOf(filter) }
    val selectFilter: (VocabularyFilter) -> Unit = { candidate ->
        applyVocabularyFilterSelection(candidate, { activeFilter = it }, onIntent)
    }
    val visibleRows = remember(state.vocabulary, activeFilter) {
        filterVocabularyRows(state.vocabulary, activeFilter)
    }
    val listState = rememberLazyListState()
    val scrollPosition = remember {
        mutableIntStateOf(0)
    }
    var pendingRestoration by remember {
        mutableIntStateOf(initialScrollPosition.value)
    }
    val scrollCallback = rememberUpdatedState(onScrollPositionChanged)
    val restorationInProgress = remember { mutableStateOf(false) }
    val scrollConnection = remember {
        object : NestedScrollConnection {
            override fun onPostScroll(
                consumed: Offset,
                available: Offset,
                source: NestedScrollSource,
            ): Offset {
                if (restorationInProgress.value) return Offset.Zero
                val next = (scrollPosition.intValue + consumed.y.roundToInt()).coerceAtLeast(0)
                if (next != scrollPosition.intValue) {
                    scrollPosition.intValue = next
                    scrollCallback.value(ScrollPositionPx(next))
                }
                return Offset.Zero
            }
        }
    }
    LaunchedEffect(visibleRows, state.vocabularyLoading, pendingRestoration) {
        // Keep the saved pixel offset pending while the async vocabulary page
        // is empty or too short. Applying it to an empty/short list would
        // consume it through clamping, and a LazyColumn index is not a pixel
        // offset. Re-apply only when the rows actually change.
        val pending = pendingRestoration
        if (pending > 0 && !state.vocabularyLoading && visibleRows.isNotEmpty()) {
            snapshotFlow { listState.layoutInfo.totalItemsCount }
                .first { count -> count >= 2 + visibleRows.size }
            restorationInProgress.value = true
            val consumed = try {
                listState.scrollBy(pending.toFloat()).roundToInt().coerceAtLeast(0)
            } finally {
                restorationInProgress.value = false
            }
            val restoredPosition = accumulateRestoredScrollPosition(scrollPosition.intValue, consumed)
            if (restoredPosition != scrollPosition.intValue) {
                scrollPosition.intValue = restoredPosition
                scrollCallback.value(ScrollPositionPx(restoredPosition))
            }
            pendingRestoration = (pending - consumed).coerceAtLeast(0)
        }
    }

    val compactTitle by remember {
        derivedStateOf {
            listState.firstVisibleItemIndex > 0 || listState.firstVisibleItemScrollOffset > 28
        }
    }
    Column(
        modifier = modifier
            .fillMaxSize()
            .background(tokens.colors.canvas)
            .testTag(VocabularyRouteSemantics.ROOT),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = tokens.spacing.page, vertical = 8.dp),
            horizontalArrangement = Arrangement.End,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            VocabularyTopButton(
                label = "+",
                description = "Add new word",
                tag = VocabularyRouteSemantics.ADD,
                onClick = { onIntent(VocabularyRouteIntent.Add) },
                accent = true,
            )
            Spacer(modifier = Modifier.size(8.dp))
            VocabularyTopButton(
                label = "···",
                description = "Vocabulary menu",
                tag = VocabularyRouteSemantics.MENU,
                onClick = { onIntent(VocabularyRouteIntent.Menu) },
            )
        }

        if (compactTitle) {
            BasicText(
                text = "Vocabulary",
                modifier = Modifier
                    .fillMaxWidth()
                    .background(tokens.colors.glassContainer)
                    .testTag(VocabularyRouteSemantics.COMPACT_TITLE)
                    .semantics { heading() }
                    .padding(horizontal = tokens.spacing.page, vertical = 14.dp),
                style = tokens.typography.navTitle,
            )
        }
        LazyColumn(
            state = listState,
            modifier = Modifier
                .weight(1f)
                .padding(horizontal = tokens.spacing.page)
                .testTag(VocabularyRouteSemantics.LIST)
                .nestedScroll(scrollConnection),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
            contentPadding = androidx.compose.foundation.layout.PaddingValues(
                bottom = if (reserveDockClearance) tokens.spacing.dockClearance else 0.dp,
            ),
        ) {
            item {
                BasicText(
                    text = "Vocabulary",
                    modifier = Modifier
                        .testTag(VocabularyRouteSemantics.LARGE_TITLE)
                        .semantics { heading() },
                    style = tokens.typography.largeTitle,
                )
            }
            item {
                VocabularyFilters(
                    activeFilter = activeFilter,
                    onFilterSelected = selectFilter,
                )
            }
            vocabularyContentItems(
                state = state,
                rows = visibleRows,
                filter = activeFilter,
                tokens = tokens,
                onIntent = onIntent,
                onBridgeIntent = onBridgeIntent,
                onFilterSelected = selectFilter,
            )
        }
    }
}

private fun LazyListScope.vocabularyContentItems(
    state: Issue14UiState,
    rows: List<NativeVocabulary>,
    filter: VocabularyFilter,
    tokens: OpenLessTokens,
    onIntent: (VocabularyRouteIntent) -> Unit,
    onBridgeIntent: (Issue14UiIntent) -> Unit,
    onFilterSelected: (VocabularyFilter) -> Unit,
) {
    val recoveryIntent = vocabularyRecoveryIntent(state)
    when {
        state.connection == ConnectionState.CONNECTING || state.vocabularyLoading -> {
            item {
                BasicText(
                    text = "Loading vocabulary…",
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(VocabularyRouteSemantics.LOADING),
                    style = tokens.typography.body,
                )
            }
        }
        recoveryIntent != null -> {
            item {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(VocabularyRouteSemantics.ERROR),
                    verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
                ) {
                    BasicText(
                        text = vocabularyError(state.error),
                        style = tokens.typography.body.copy(color = tokens.colors.error),
                    )
                    OpenLessSemanticButton(
                        label = "Retry",
                        state = OpenLessComponentState(
                            contentDescription = "Retry",
                        ),
                        modifier = Modifier.testTag(VocabularyRouteSemantics.RETRY),
                        onClick = { onBridgeIntent(recoveryIntent) },
                    )
                }
            }
            if (rows.isNotEmpty()) vocabularyRows(rows, state, onIntent)
        }
        rows.isEmpty() -> {
            item {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(VocabularyRouteSemantics.EMPTY),
                    verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
                ) {
                    BasicText(
                        text = if (state.vocabulary.isEmpty()) "No vocabulary yet" else "No ${filter.label.lowercase()} words",
                        style = tokens.typography.body,
                    )
                    if (state.vocabulary.isNotEmpty()) {
                        OpenLessSemanticButton(
                            label = "Show all",
                            state = OpenLessComponentState(),
                            onClick = { onFilterSelected(VocabularyFilter.ALL) },
                        )
                    }
                }
            }
        }
        else -> {
            vocabularyRows(rows, state, onIntent)
        }
    }
}

private fun LazyListScope.vocabularyRows(
    rows: List<NativeVocabulary>,
    state: Issue14UiState,
    onIntent: (VocabularyRouteIntent) -> Unit,
) {
    items(rows, key = { it.id }) { row ->
        VocabularyCard(
            row = row,
            busy = state.mutation == MutationState.IN_FLIGHT,
            onToggle = { onIntent(VocabularyRouteIntent.ToggleEnabled(row)) },
        )
    }
}

@Composable
private fun VocabularyFilters(
    activeFilter: VocabularyFilter,
    onFilterSelected: (VocabularyFilter) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(tokens.colors.surfaceMuted, tokens.shapes.pill)
            .testTag(VocabularyRouteSemantics.FILTERS)
            .semantics { contentDescription = "Vocabulary filters" }
            .padding(4.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        VocabularyFilter.entries.forEach { candidate ->
            Box(
                modifier = Modifier
                    .weight(1f)
                    .background(
                        if (activeFilter == candidate) tokens.colors.surface else tokens.colors.surfaceMuted,
                        tokens.shapes.pill,
                    )
                    .clickable(role = Role.Button) { onFilterSelected(candidate) }
                    .semantics {
                        role = Role.Button
                        selected = activeFilter == candidate
                        contentDescription = candidate.label
                    }
                    .padding(vertical = 10.dp),
                contentAlignment = Alignment.Center,
            ) {
                BasicText(candidate.label, style = tokens.typography.footnote)
            }
        }
    }
}

@Composable
private fun VocabularyCard(
    row: NativeVocabulary,
    busy: Boolean,
    onToggle: () -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(tokens.colors.surface, tokens.shapes.card)
            .border(1.dp, tokens.colors.outline, tokens.shapes.card)
            .testTag(VocabularyRouteSemantics.row(row.id))
            .semantics { contentDescription = "Vocabulary word ${row.phrase}" }
            .padding(tokens.spacing.card),
        horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            BasicText(row.phrase, style = tokens.typography.body)
            if (row.note.isNotBlank()) BasicText("Manual", style = tokens.typography.caption)
            if (!row.enabled) BasicText("Disabled", style = tokens.typography.caption)
        }
        OpenLessSemanticButton(
            label = if (row.enabled) "Enabled" else "Disabled",
            state = OpenLessComponentState(
                enabled = !busy,
                selected = row.enabled,
                busy = busy,
                contentDescription = if (row.enabled) "Enabled" else "Disabled",
                stateDescription = if (row.enabled) "Enabled" else "Disabled",
            ),
            modifier = Modifier.testTag(VocabularyRouteSemantics.toggle(row.id)),
            onClick = onToggle,
        )
    }
}

@Composable
private fun VocabularyTopButton(
    label: String,
    description: String,
    tag: String,
    onClick: () -> Unit,
    accent: Boolean = false,
) {
    val tokens = OpenLessTheme.tokens
    Box(
        modifier = Modifier
            .size(44.dp)
            .background(if (accent) tokens.colors.accentContainer else tokens.colors.glassContainer, CircleShape)
            .border(1.dp, tokens.colors.glassBorder, CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .testTag(tag)
            .semantics {
                role = Role.Button
                contentDescription = description
            },
        contentAlignment = Alignment.Center,
    ) {
        BasicText(label, style = tokens.typography.headline.copy(
            color = if (accent) tokens.colors.accent else tokens.colors.contentPrimary,
        ))
    }
}

private fun vocabularyError(error: Issue14UiError?): String = when (error) {
    Issue14UiError.NativeUnavailable -> "Vocabulary service is unavailable."
    is Issue14UiError.ContractViolation -> error.detail
    is Issue14UiError.ExecutorRejected -> error.detail
    is Issue14UiError.OperationFailed -> error.detail
    Issue14UiError.MutationUncertain -> "Refresh vocabulary before trying again."
    null -> "Vocabulary could not be loaded."
}

internal fun filterVocabularyRows(
    rows: List<NativeVocabulary>,
    filter: VocabularyFilter,
): List<NativeVocabulary> = rows.filter { row ->
    when (filter) {
        VocabularyFilter.ALL -> true
        VocabularyFilter.AUTOMATIC -> row.note.isBlank()
        VocabularyFilter.MANUAL -> row.note.isNotBlank()
    }
}
