package com.openless.app.mainui.compose.secondary.history

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState as ButtonState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessSearchField
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.foundation.OpenLessComponentState
import com.openless.app.mainui.compose.foundation.OpenLessSemanticAction
import com.openless.app.mainui.compose.foundation.OpenLessTheme
import com.openless.app.mainui.compose.history.HistoryListPhase
import com.openless.app.mainui.compose.history.HistoryRecordUi
import com.openless.app.mainui.compose.history.HistoryUiState

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun HistorySecondaryScreen(
    state: HistorySecondaryUiState,
    history: HistoryUiState,
    records: List<HistoryRecordUi>,
    onQueryChange: (String) -> Unit,
    onRetry: () -> Unit,
    onIntent: (HistorySecondaryIntent) -> Unit,
    onOpenRecord: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val visibleRecords = historyVisibleRecords(state, records)
    Box(
        modifier = modifier
            .fillMaxSize()
            .background(tokens.colors.canvas)
            .testTag(HistorySecondarySemantics.ROOT),
    ) {
        Column(
            modifier = Modifier.fillMaxSize().padding(tokens.spacing.page),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                BasicText(
                    "History",
                    modifier = Modifier.semantics { heading() },
                    style = tokens.typography.heading,
                )
                OpenLessSemanticButton(
                    label = "···",
                    state = ButtonState(
                        selected = state.menuOpen,
                        contentDescription = "History actions",
                    ),
                    modifier = Modifier.testTag(HistorySecondarySemantics.MENU),
                    onClick = { onIntent(HistorySecondaryIntent.ToggleMenu) },
                )
            }
            HistorySecondaryStatus(
                history = history,
                onRetry = onRetry,
            )
            LazyColumn(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .testTag(HistorySecondarySemantics.REORDER_LAYER),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
            ) {
                items(visibleRecords, key = { it.id }) { record ->
                    HistorySecondaryRecord(
                        record = record,
                        selected = record.id in state.selection.selectedIds,
                        selecting = state.selection.isSelecting,
                        lifted = record.id == state.liftedRecordId,
                        onClick = {
                            if (state.selection.isSelecting) {
                                onIntent(HistorySecondaryIntent.ToggleSelection(record.id))
                            } else {
                                onOpenRecord(record.id)
                            }
                        },
                        onLongClick = { onIntent(HistorySecondaryIntent.LiftRecord(record.id)) },
                    )
                }
            }
            Spacer(Modifier.height(HistorySecondaryRouteContract.SEARCH_CLEARANCE_DP.dp))
        }
        OpenLessGlassSurface(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .padding(horizontal = tokens.spacing.page, vertical = 12.dp)
                .zIndex(2f)
                .testTag(HistorySecondarySemantics.SEARCH),
            contentDescription = "History search",
        ) {
            OpenLessSearchField(
                query = state.query,
                onQueryChange = onQueryChange,
                placeholder = "Search history",
                modifier = Modifier.fillMaxWidth(),
                contentDescription = "Search history",
            )
        }
        if (state.selection.isSelecting) {
            HistorySelectionBar(state, onIntent)
        }
        if (state.menuOpen) {
            HistoryMenu(onIntent)
        }
        if (state.liftedRecordId != null) {
            HistoryPeelActions(state.liftedRecordId, onIntent)
        }
    }
}

sealed interface HistorySecondaryIntent {
    data object ToggleMenu : HistorySecondaryIntent
    data object EnterSelection : HistorySecondaryIntent
    data object SelectAll : HistorySecondaryIntent
    data object ExitSelection : HistorySecondaryIntent
    data class ToggleSelection(val recordId: String) : HistorySecondaryIntent
    data class PerformSelection(val operation: HistorySelectionOperation) : HistorySecondaryIntent
    data class LiftRecord(val recordId: String) : HistorySecondaryIntent
    data class PerformPeel(val recordId: String, val operation: HistoryPeelOperation) : HistorySecondaryIntent
    data object DismissPeel : HistorySecondaryIntent
    data object CloseDetail : HistorySecondaryIntent
}

@Composable
private fun HistorySecondaryStatus(
    history: HistoryUiState,
    onRetry: () -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val phase = history.listPhase
    if (phase == HistoryListPhase.Ready) return
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(HistorySecondarySemantics.STATUS),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        BasicText(
            text = when (phase) {
                HistoryListPhase.InitialLoading -> "Loading history…"
                HistoryListPhase.Empty -> "No retained records"
                is HistoryListPhase.PageLoading -> "Loading more history…"
                is HistoryListPhase.Retrying -> "Retrying history…"
                is HistoryListPhase.Error -> phase.message
                HistoryListPhase.Ready -> ""
            },
            style = tokens.typography.secondary,
        )
        if (phase is HistoryListPhase.Error && phase.retryable) {
            OpenLessSemanticButton(
                label = "Retry",
                state = ButtonState(),
                modifier = Modifier.testTag(HistorySecondarySemantics.RETRY),
                onClick = onRetry,
            )
        }
    }
}

enum class HistoryPeelOperation(val stableId: String) {
    COPY("history.peel.copy"),
    DELETE("history.peel.delete"),
    SHARE("history.peel.share"),
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun HistorySecondaryRecord(
    record: HistoryRecordUi,
    selected: Boolean,
    selecting: Boolean,
    lifted: Boolean,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(
                tokens.colors.surface,
                tokens.shapes.card,
            )
            .border(1.dp, if (selected) tokens.colors.accent else tokens.colors.outline, tokens.shapes.card)
            .combinedClickable(
                role = Role.Button,
                onClick = onClick,
                onLongClick = onLongClick,
            )
            .testTag(HistorySecondarySemantics.record(record.id))
            .semantics {
                contentDescription = record.preview.ifEmpty { "Empty record" }
                if (selected || selecting) {
                    stateDescription = if (selected) "Selected" else "Not selected"
                }
            }
            .padding(tokens.spacing.card),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        if (selecting) {
            Box(
                modifier = Modifier
                    .size(24.dp)
                    .background(if (selected) tokens.colors.accent else tokens.colors.outline, CircleShape)
                    .testTag(HistorySecondarySemantics.selection(record.id)),
                contentAlignment = Alignment.Center,
            ) {
                if (selected) BasicText("✓", style = tokens.typography.label.copy(color = tokens.colors.onAccent))
            }
        }
        Column(modifier = Modifier.weight(1f)) {
            BasicText(record.preview.ifEmpty { "Empty record" }, style = tokens.typography.body)
            BasicText(record.createdAt, style = tokens.typography.secondary)
        }
    }
}

@Composable
private fun BoxScope.HistoryMenu(onIntent: (HistorySecondaryIntent) -> Unit) {
    val tokens = OpenLessTheme.tokens
    OpenLessGlassSurface(
        modifier = Modifier
            .align(Alignment.TopEnd)
            .padding(top = 72.dp, end = tokens.spacing.page)
            .zIndex(4f)
            .testTag(HistorySecondarySemantics.MENU_PANEL),
        contentDescription = "History actions",
    ) {
        Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            HistoryMenuAction("Select records", HistorySecondarySemantics.SELECT_MODE) {
                onIntent(HistorySecondaryIntent.EnterSelection)
            }
            HistoryMenuAction("Close menu", HistorySecondarySemantics.MENU) {
                onIntent(HistorySecondaryIntent.ToggleMenu)
            }
        }
    }
}

@Composable
private fun BoxScope.HistorySelectionBar(
    state: HistorySecondaryUiState,
    onIntent: (HistorySecondaryIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    OpenLessGlassSurface(
        modifier = Modifier
            .align(Alignment.BottomCenter)
            .fillMaxWidth()
            .padding(horizontal = tokens.spacing.page, vertical = 12.dp)
            .zIndex(5f)
            .testTag(HistorySecondarySemantics.SELECTION_BAR),
        contentDescription = "${state.selection.selectedCount} records selected",
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            HistoryMenuAction("Select all", HistorySecondarySemantics.SELECT_ALL) {
                onIntent(HistorySecondaryIntent.SelectAll)
            }
            HistoryMenuAction("Copy", HistorySelectionOperation.COPY.stableId) {
                onIntent(HistorySecondaryIntent.PerformSelection(HistorySelectionOperation.COPY))
            }
            HistoryMenuAction("Delete", HistorySelectionOperation.DELETE.stableId) {
                onIntent(HistorySecondaryIntent.PerformSelection(HistorySelectionOperation.DELETE))
            }
            HistoryMenuAction("Done", HistorySecondarySemantics.EXIT_SELECTION) {
                onIntent(HistorySecondaryIntent.ExitSelection)
            }
        }
    }
}

@Composable
private fun BoxScope.HistoryPeelActions(
    recordId: String,
    onIntent: (HistorySecondaryIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    OpenLessGlassSurface(
        modifier = Modifier
            .align(Alignment.Center)
            .padding(tokens.spacing.page)
            .zIndex(6f)
            .testTag(HistorySecondarySemantics.PEEL_ACTIONS),
        contentDescription = "Actions for $recordId",
    ) {
        Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            HistoryMenuAction("Copy", HistoryPeelOperation.COPY.stableId) {
                onIntent(HistorySecondaryIntent.PerformPeel(recordId, HistoryPeelOperation.COPY))
            }
            HistoryMenuAction("Share", HistoryPeelOperation.SHARE.stableId) {
                onIntent(HistorySecondaryIntent.PerformPeel(recordId, HistoryPeelOperation.SHARE))
            }
            HistoryMenuAction("Delete", HistoryPeelOperation.DELETE.stableId) {
                onIntent(HistorySecondaryIntent.PerformPeel(recordId, HistoryPeelOperation.DELETE))
            }
            HistoryMenuAction("Cancel", HistorySecondarySemantics.DISMISS_PEEL) {
                onIntent(HistorySecondaryIntent.DismissPeel)
            }
        }
    }
}

@Composable
private fun HistoryMenuAction(label: String, tag: String, onClick: () -> Unit) {
    OpenLessSemanticAction(
        label = label,
        state = OpenLessComponentState(contentDescription = label),
        modifier = Modifier.testTag(tag),
        onClick = onClick,
    )
}
