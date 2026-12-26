package com.openless.app.mainui.screens

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import com.openless.app.mainui.components.MainUiTheme
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.time.LocalDate
import java.time.ZoneId
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w320dp-h800dp-mdpi")
class NativeHistoryListViewTest {
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun rows(view: View) = all(view).filterIsInstance<NativeHistoryCard>()
    private fun record(id: String, day: String, text: String = id, audio: Boolean? = false, error: String? = null) =
        NativeHistoryRecord(id, "${day}T12:00:00Z", text, text, audio, errorCode = error)
    private fun withPage(test: (Activity, NativeHistoryListView, NativeHistoryState, () -> Int) -> Unit) {
        val locale = Locale.getDefault(); Locale.setDefault(Locale.US)
        val controller = Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var requests = 0
            val state = NativeHistoryState()
            val view = NativeHistoryListView(controller.get(), MainUiTheme.light(), state, {}, { requests++ })
            controller.get().setContentView(view)
            test(controller.get(), view, state) { requests }
            view.close()
        } finally { controller.pause().stop().destroy(); Locale.setDefault(locale) }
    }
    @Test fun groupsAreDateOrderedWithUnknownLastAndOnlyOneHeadingPerDay() = withPage { _, page, _, _ ->
        val today = LocalDate.now().toString()
        page.append(NativeListPage(4, listOf(record("old", "2020-01-01"), record("today", today),
            record("today2", today), record("unknown", "invalid"))), true)
        assertEquals(listOf("today", "today2", "old", "unknown"), rows(page).map { it.recordId })
        assertEquals(1, all(page).filterIsInstance<TextView>().count { it.text.toString() == "Today" })
        val formatting = NativeHistoryFormatting(Locale.US, ZoneId.of("Asia/Shanghai"))
        assertEquals(LocalDate.of(2026, 1, 2), formatting.localDate("2026-01-01T23:45:00Z"))
        assertEquals("Yesterday", formatting.group(LocalDate.of(2026, 1, 1), LocalDate.of(2026, 1, 2), MainUiCopy()))
    }
    @Test fun searchIncludesOriginalAndCorrectionAndLoadsRemainingPagesUntilComplete() = withPage { _, page, state, requests ->
        page.append(NativeListPage(3, listOf(record("one", "2026-01-01"))), false)
        val field = all(page).filterIsInstance<EditText>().single()
        field.setText("needle")
        assertEquals(1, requests())
        page.loading()
        page.append(NativeListPage(3, listOf(record("two", "2026-01-01").copy(asrTranscript = "NEEDLE 原始"),
            record("three", "2026-01-01").copy(raw = "needle corrected"))), true)
        assertEquals(listOf("two", "three"), rows(page).map { it.recordId })
        assertEquals("needle", state.query)
        field.setText("not found")
        assertTrue(rows(page).isEmpty())
        assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString() == "No matching records" && it.isShown })
    }
    @Test fun audioAndIncompleteFiltersAreIndependentAndDeletionRequiresAcknowledgement() = withPage { _, page, state, _ ->
        page.append(NativeListPage(3, listOf(record("audio", "2026-01-01", audio = true),
            record("unknown", "2026-01-01", audio = null), record("failed", "2026-01-01", error = "cancelled"))), true)
        all(page).filterIsInstance<Button>().single { it.text.toString() == "Audio" }.performClick()
        assertEquals(1, state.filter)
        assertEquals(listOf("audio"), rows(page).map { it.recordId })
        all(page).filterIsInstance<Button>().single { it.text.toString() == "Incomplete" }.performClick()
        assertEquals(listOf("failed"), rows(page).map { it.recordId })
        page.removeConfirmed("failed")
        assertTrue(rows(page).isEmpty())
        assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString() == "No matching records" })
        all(page).filterIsInstance<Button>().single { it.text.toString() == "All" }.performClick()
        assertEquals(listOf("audio", "unknown"), rows(page).map { it.recordId })
    }
    @Test fun failuresRetainRowsAndExposeRetryEvenDuringSearch() = withPage { _, page, _, requests ->
        page.append(NativeListPage(2, listOf(record("one", "2026-01-01"))), false)
        all(page).filterIsInstance<EditText>().single().setText("one")
        page.loading(); page.failed()
        assertEquals(listOf("one"), rows(page).map { it.recordId })
        val retry = all(page).filterIsInstance<Button>().single { it.text.toString() == "Retry" }
        assertEquals(View.VISIBLE, retry.visibility); assertTrue(retry.isEnabled)
        retry.performClick(); assertEquals(2, requests())
    }
    @Test fun emptyHistoryHasFriendlyEmptyStateAndNoLoadMore() = withPage { _, page, _, _ ->
        page.append(NativeListPage(0, emptyList()), true)
        assertTrue(all(page).filterIsInstance<TextView>().any { it.text.toString() == "No history yet" })
        assertEquals(View.GONE, all(page).filterIsInstance<Button>().single { it.text.toString() == "Load more" }.visibility)
    }
}
