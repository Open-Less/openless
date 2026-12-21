package com.openless.app.mainui.compose.routes.vocab

import androidx.compose.foundation.background
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiError
import com.openless.app.mainui.compose.bridge.Issue14UiIntent
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.MutationState
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.designsystem.OpenLessTokens
import com.openless.app.mainui.compose.designsystem.OpenLessListRow
import com.openless.app.mainui.compose.designsystem.OpenLessSegmentedControl
import com.openless.app.mainui.compose.designsystem.OpenLessSwitch
import com.openless.app.mainui.compose.navigation.ScrollPositionPx
import com.openless.app.mainui.screens.NativeVocabulary
import kotlinx.coroutines.flow.first
import kotlin.math.roundToInt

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
    OpenLessSegmentedControl(
        selectedIndex = VocabularyFilter.entries.indexOf(activeFilter),
        labels = VocabularyFilter.entries.map(VocabularyFilter::label),
        modifier = Modifier
            .fillMaxWidth()
            .testTag(VocabularyRouteSemantics.FILTERS),
        semanticsModifier = Modifier.semantics { contentDescription = "Vocabulary filters" },
        onSelect = { index -> VocabularyFilter.entries.getOrNull(index)?.let(onFilterSelected) },
    )
}

@Composable
private fun VocabularyCard(
    row: NativeVocabulary,
    busy: Boolean,
    onToggle: () -> Unit,
) {
    OpenLessListRow(
        title = row.phrase,
        subtitle = listOfNotNull(
            row.note.takeIf(String::isNotBlank)?.let { "Manual" },
            if (row.enabled) null else "Disabled",
        ).joinToString(" · ").takeIf(String::isNotEmpty),
        modifier = Modifier
            .fillMaxWidth()
            .testTag(VocabularyRouteSemantics.row(row.id)),
        semanticsModifier = Modifier.semantics {
            contentDescription = "Vocabulary word ${row.phrase}"
        },
        enabled = !busy,
        trailing = {
            OpenLessSwitch(
                checked = row.enabled,
                enabled = !busy,
                modifier = Modifier
                    .testTag(VocabularyRouteSemantics.toggle(row.id))
                    .semantics {
                        contentDescription = if (row.enabled) {
                            "Disable ${row.phrase}"
                        } else {
                            "Enable ${row.phrase}"
                        }
                        stateDescription = if (row.enabled) "Enabled" else "Disabled"
                    },
                onCheckedChange = { next -> if (next != row.enabled) onToggle() },
            )
        },
    )
}

@Composable
private fun VocabularyTopButton(
    label: String,
    description: String,
    tag: String,
    onClick: () -> Unit,
    accent: Boolean = false,
) {
    OpenLessSemanticButton(
        label = label,
        state = OpenLessComponentState(contentDescription = description, accent = accent),
        modifier = Modifier.testTag(tag),
        onClick = onClick,
    )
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
