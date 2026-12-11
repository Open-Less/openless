package com.openless.app.mainui.compose.history

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.invisibleToUser
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.openless.app.mainui.compose.foundation.OpenLessComponentState
import com.openless.app.mainui.compose.foundation.OpenLessSemanticAction
import com.openless.app.mainui.compose.foundation.OpenLessTheme

@Immutable
data class HistoryLabels(
    val title: String = "History",
    val loading: String = "Loading history…",
    val loadingMore: String = "Loading more…",
    val retrying: String = "Retrying…",
    val empty: String = "No retained records",
    val emptyRecord: String = "Empty record",
    val retry: String = "Retry",
    val loadMore: String = "Load more",
    val result: String = "Result",
    val original: String = "Original",
    val copy: String = "Copy result",
    val close: String = "Close",
    val back: String = "Back",
    val pageError: String = "History page could not be loaded",
    val detailLoading: String = "Loading record…",
    val detailError: String = "Record detail could not be loaded",
    val audioPresent: String = "Audio recorded",
    val audioAbsent: String = "No recording",
    val audioUnknown: String = "Audio status unknown",
    val playbackUnavailable: String = "Playback unavailable / not connected",
    val exportUnavailable: String = "Export unavailable / not connected",
    val reprocessUnavailable: String = "Reprocessing unavailable / not connected",
)

/** Stateless Compose History slice: immutable state down, typed intent up. */
@Composable
fun HistoryScreen(
    state: HistoryUiState,
    onIntent: (HistoryIntent) -> Unit,
    modifier: Modifier = Modifier,
    labels: HistoryLabels = HistoryLabels(),
) {
    val tokens = OpenLessTheme.tokens
    Box(
        modifier = modifier
            .fillMaxSize()
            .background(tokens.colors.canvas)
            .testTag(HistorySemantics.ROOT),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(tokens.spacing.page),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
        ) {
            BasicText(
                text = labels.title,
                modifier = Modifier.semantics { heading() },
                style = tokens.typography.heading,
            )
            if (state.total > 0 || state.items.isNotEmpty()) {
                BasicText(
                    text = "${state.loaded} / ${state.total}",
                    style = tokens.typography.secondary,
                )
            }
            HistoryList(state, onIntent, labels, blocked = state.detail != HistoryDetailPhase.Closed)
        }
        if (state.detail != HistoryDetailPhase.Closed) {
            HistoryDetailSheet(state, onIntent, labels)
        }
    }
}

@Composable
private fun ColumnScope.HistoryList(
    state: HistoryUiState,
    onIntent: (HistoryIntent) -> Unit,
    labels: HistoryLabels,
    blocked: Boolean,
) {
    val tokens = OpenLessTheme.tokens
    val hasRows = state.items.isNotEmpty()
    Column(
        modifier = Modifier
            .weight(1f)
            .fillMaxWidth()
            // The detail sheet is a sibling overlay. While it is open the list stays
            // mounted but must leave the accessibility tree, so TalkBack or a hardware
            // keyboard cannot activate a background row or Load More.
            .then(
                if (blocked) {
                    Modifier.semantics(mergeDescendants = true) { invisibleToUser() }
                } else {
                    Modifier
                }
            ),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        if (hasRows) {
            LazyColumn(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
            ) {
                items(state.items, key = { it.id }) { record ->
                    HistoryRecordRow(record, labels, blocked = blocked, onClick = {
                        onIntent(HistoryIntent.SelectRecord(record.id))
                    })
                }
            }
        }

        when (val phase = state.listPhase) {
            HistoryListPhase.InitialLoading -> if (!hasRows) {
                BasicText(labels.loading, style = tokens.typography.body)
            }
            HistoryListPhase.Empty -> if (!hasRows) {
                BasicText(labels.empty, style = tokens.typography.body)
            }
            HistoryListPhase.Ready -> if (state.hasMore) {
                HistoryAction(
                    label = labels.loadMore,
                    tag = HistorySemantics.LOAD_MORE,
                    enabled = !blocked,
                    onClick = { onIntent(HistoryIntent.LoadMore) },
                )
            }
            is HistoryListPhase.PageLoading -> {
                BasicText(labels.loadingMore, style = tokens.typography.secondary)
            }
            is HistoryListPhase.Retrying -> {
                BasicText(labels.retrying, style = tokens.typography.secondary)
            }
            is HistoryListPhase.Error -> {
                BasicText(
                    text = if (phase.message.isBlank()) labels.pageError else "${labels.pageError}: ${phase.message}",
                    style = tokens.typography.secondary.copy(color = tokens.colors.danger),
                )
                if (phase.retryable) {
                    HistoryAction(
                        label = labels.retry,
                        tag = HistorySemantics.RETRY,
                        enabled = !blocked,
                        onClick = { onIntent(HistoryIntent.Retry) },
                    )
                }
            }
        }
    }
}

@Composable
private fun HistoryRecordRow(
    record: HistoryRecordUi,
    labels: HistoryLabels,
    blocked: Boolean,
    onClick: () -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = tokens.spacing.rowMinHeight)
            .background(tokens.colors.surface, tokens.shapes.row)
            .border(1.dp, tokens.colors.outline, tokens.shapes.row)
            .clickable(enabled = !blocked, role = Role.Button, onClick = onClick)
            .testTag(HistorySemantics.record(record.id))
            .padding(tokens.spacing.card),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            BasicText(
                text = record.preview.ifEmpty { labels.emptyRecord },
                style = tokens.typography.body,
            )
            BasicText(text = record.createdAt, style = tokens.typography.secondary)
            BasicText(
                text = audioLabel(record.audio, labels),
                modifier = Modifier
                    .testTag(HistorySemantics.recordAudioStatus(record.id))
                    .semantics { contentDescription = audioLabel(record.audio, labels) },
                style = tokens.typography.secondary,
            )
        }
    }
}

/** OpenLess-owned modal boundary; the History list remains mounted beneath it. */
@Composable
private fun BoxScope.HistoryDetailSheet(
    state: HistoryUiState,
    onIntent: (HistoryIntent) -> Unit,
    labels: HistoryLabels,
) {
    val tokens = OpenLessTheme.tokens
    Box(
        modifier = Modifier
            .matchParentSize()
            .testTag(HistorySemantics.DETAIL_SHEET),
    ) {
        Box(
            modifier = Modifier
                .matchParentSize()
                .background(
                    tokens.colors.text.copy(
                        alpha = if (tokens.motion.reducedTransparency) 0.76f else 0.45f,
                    ),
                )
                .clickable(role = Role.Button) { onIntent(HistoryIntent.CloseDetail) }
                .semantics { contentDescription = labels.close }
                .testTag(HistorySemantics.DETAIL_SCRIM),
        )
        Column(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .zIndex(1f)
                .fillMaxWidth()
                .fillMaxHeight(0.82f)
                .background(tokens.colors.surface, tokens.shapes.card)
                .border(1.dp, tokens.colors.outline, tokens.shapes.card)
                .verticalScroll(rememberScrollState())
                .testTag(HistorySemantics.DETAIL)
                .semantics { contentDescription = labels.title }
                .padding(tokens.spacing.page),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(tokens.spacing.control)) {
                HistoryAction(
                    label = labels.back,
                    tag = HistorySemantics.DETAIL_BACK,
                    onClick = { onIntent(HistoryIntent.Back) },
                )
                HistoryAction(
                    label = labels.close,
                    tag = HistorySemantics.DETAIL_CLOSE,
                    onClick = { onIntent(HistoryIntent.CloseDetail) },
                )
            }
            when (val detail = state.detail) {
                HistoryDetailPhase.Closed -> Unit
                is HistoryDetailPhase.Loading -> BasicText(labels.detailLoading, style = tokens.typography.body)
                is HistoryDetailPhase.Error -> BasicText(
                    text = if (detail.message.isBlank()) labels.detailError else "${labels.detailError}: ${detail.message}",
                    style = tokens.typography.secondary.copy(color = tokens.colors.danger),
                )
                is HistoryDetailPhase.Ready -> HistoryDetailContent(detail.value, onIntent, labels)
            }
        }
    }
}

@Composable
private fun HistoryDetailContent(
    detail: HistoryDetailUi,
    onIntent: (HistoryIntent) -> Unit,
    labels: HistoryLabels,
) {
    val tokens = OpenLessTheme.tokens
    BasicText(text = labels.result, style = tokens.typography.label)
    BasicText(
        text = detail.displayText.ifEmpty { labels.emptyRecord },
        modifier = Modifier
            .fillMaxWidth()
            .testTag(HistorySemantics.DETAIL_RESULT)
            .semantics { contentDescription = labels.result },
        style = tokens.typography.body,
    )
    BasicText(text = labels.original, style = tokens.typography.label)
    BasicText(
        text = detail.raw.ifEmpty { labels.emptyRecord },
        modifier = Modifier
            .fillMaxWidth()
            .testTag(HistorySemantics.DETAIL_ORIGINAL)
            .semantics { contentDescription = labels.original },
        style = tokens.typography.body,
    )
    BasicText(
        text = audioLabel(detail.audio, labels),
        modifier = Modifier
            .testTag(HistorySemantics.DETAIL_AUDIO_STATUS)
            .semantics { contentDescription = audioLabel(detail.audio, labels) },
        style = tokens.typography.secondary,
    )
    HistoryUnavailableAction(labels.playbackUnavailable, HistorySemantics.DETAIL_AUDIO_PLAYBACK)
    HistoryUnavailableAction(labels.exportUnavailable, HistorySemantics.DETAIL_AUDIO_EXPORT)
    HistoryUnavailableAction(labels.reprocessUnavailable, HistorySemantics.DETAIL_AUDIO_REPROCESS)
    HistoryAction(
        label = labels.copy,
        tag = HistorySemantics.DETAIL_COPY,
        enabled = detail.displayText.isNotEmpty(),
        onClick = { onIntent(HistoryIntent.CopyDetail) },
    )
    Spacer(Modifier.height(4.dp))
    BasicText(text = detail.createdAt, style = tokens.typography.secondary)
}

@Composable
private fun HistoryUnavailableAction(label: String, tag: String) {
    HistoryAction(label = label, tag = tag, enabled = false, onClick = {})
}

@Composable
private fun HistoryAction(
    label: String,
    tag: String,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    OpenLessSemanticAction(
        label = label,
        state = OpenLessComponentState(
            enabled = enabled,
            contentDescription = label,
        ),
        onClick = onClick,
        modifier = Modifier.testTag(tag),
    )
}

private fun audioLabel(audio: HistoryAudioState, labels: HistoryLabels): String = when (audio.availability) {
    HistoryAudioAvailability.PRESENT -> labels.audioPresent
    HistoryAudioAvailability.ABSENT -> labels.audioAbsent
    HistoryAudioAvailability.UNKNOWN -> labels.audioUnknown
}
