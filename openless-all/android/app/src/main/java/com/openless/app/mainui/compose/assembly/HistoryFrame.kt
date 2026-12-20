package com.openless.app.mainui.compose.assembly

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import com.openless.app.mainui.compose.designsystem.*
import com.openless.app.mainui.compose.history.HistoryRecordUi
import com.openless.app.mainui.compose.secondary.history.*
import java.time.LocalDate
import java.time.format.DateTimeParseException

internal fun day(value: String): LocalDate? = try {
    LocalDate.parse(value.take(10))
} catch (_: DateTimeParseException) {
    null
}

@Composable
internal fun HistoryFrame(
    allowPageDrag: Boolean,
    state: HistorySecondaryUiState,
    items: List<HistoryRecordUi>,
    detailMounted: Boolean,
    clearQuery: () -> Unit,
    dispatch: (HistorySecondaryIntent) -> Unit,
    content: @Composable (List<HistoryRecordUi>, (HistorySecondaryIntent) -> Unit) -> Unit,
) {
    var editing by rememberSaveable { mutableStateOf(false) }
    var start by rememberSaveable { mutableStateOf("") }
    var end by rememberSaveable { mutableStateOf("") }
    val filtered = start.isNotEmpty()
    val historyList = rememberSaveableStateHolder()
    fun finishDates(first: String, last: String) {
        if (first != start || last != end) historyList.removeState("history")
        start = first
        end = last
        editing = false
    }
    val records = remember(items, start, end) {
        if (!filtered) items else items.filter { row ->
            day(row.createdAt)?.toString()?.let { it in start..end } == true
        }
    }
    val idle = !detailMounted && !state.menuOpen && !state.detailOpen && state.liftedRecordId == null && !state.selection.isSelecting
    val back: (() -> Unit)? = when {
        !idle -> null
        editing -> ({ editing = false })
        filtered -> ({ finishDates("", "") })
        state.query.isNotEmpty() -> clearQuery
        else -> null
    }
    ShellLevel(open = editing && idle, push = true, source = {
        ChildPage(onBack = back, popsPage = allowPageDrag && idle && back == null, actions = {
            if (!detailMounted && (idle || state.menuOpen) && !state.selection.isSelecting &&
                !state.detailOpen && state.liftedRecordId == null
            ) {
                OpenLessSemanticButton(label = if (filtered) "Edit dates" else "Dates", onClick = {
                    if (state.menuOpen) dispatch(HistorySecondaryIntent.ToggleMenu)
                    editing = true
                })
            }
        }) {
            if (filtered) Feedback("$start – $end · ${records.size} loaded records")
            Box(Modifier.weight(1f)) {
                val send: (HistorySecondaryIntent) -> Unit = { intent ->
                    if (filtered && intent == HistorySecondaryIntent.SelectAll) {
                        // The host owns selection. Never send its unfiltered SelectAll for a date subset.
                        val wanted = reduceHistorySecondary(state, intent, records).state.selection.selectedIds
                        val current = state.selection.selectedIds
                        ((current - wanted) + (wanted - current)).forEach {
                            dispatch(HistorySecondaryIntent.ToggleSelection(it))
                        }
                    } else dispatch(intent)
                }
                key(start, end) {
                    historyList.SaveableStateProvider("history") { content(records, send) }
                }
            }
        }
    }) {
        ChildPage(onBack = back, popsPage = true) {
            var from by rememberSaveable { mutableStateOf(start) }
            var to by rememberSaveable { mutableStateOf(end) }
            val valid = day(from) != null && day(to) != null && from <= to
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Feedback("Filter loaded records by recorded date (YYYY-MM-DD). End must not precede start.")
                OpenLessSearchField(from, { from = it.take(10) }, "Start date")
                OpenLessSearchField(to, { to = it.take(10) }, "End date")
                OpenLessSemanticButton("Apply", state = OpenLessComponentState(enabled = valid), onClick = {
                    if (valid) finishDates(from, to)
                })
                OpenLessSemanticButton("Clear dates", onClick = { finishDates("", "") })
            }
        }
    }
}