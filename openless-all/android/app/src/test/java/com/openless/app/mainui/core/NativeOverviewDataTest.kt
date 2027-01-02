package com.openless.app.mainui.core

import com.openless.app.mainui.screens.NativeScreenData
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.time.LocalDate

class NativeOverviewDataTest {
    private fun day(date: String, count: Long = 2, chars: Long = 100, ms: Long = 9000) =
        JSONObject().put("date", date).put("count", count).put("chars", chars).put("durationMs", ms)

    @Test fun snapshotFillsCalendarGapsAndCachesBothRangesIncludingToday() {
        val today = LocalDate.of(2026, 3, 10)
        val input = JSONArray().put(day("2026-03-10", 3, 125, 10000))
            .put(day("2026-03-04", 5)).put(day("2026-03-03", 7))
            .put(day("2026-02-09", 99)).put(day("2026-02-08", 77)).put(day("2026-03-11", 88))
        val snapshot = NativeScreenData.overviewActivity(input, today)
        assertEquals(125L, snapshot.today.chars)
        assertEquals(10000L, snapshot.today.durationMs)
        assertEquals(3333L, snapshot.averageDurationMs)
        assertEquals(7, snapshot.week.points.size)
        assertEquals(30, snapshot.month.points.size)
        assertEquals("2026-03-04", snapshot.week.points.first().date)
        assertEquals("2026-02-09", snapshot.month.points.first().date)
        assertEquals("2026-03-10", snapshot.month.points.last().date)
        assertEquals(8L, snapshot.week.totalCount)
        assertEquals(114L, snapshot.month.totalCount)
        assertEquals(0L, snapshot.week.points[1].count)
        assertEquals(1f, snapshot.week.points.first().fraction, 0f)
        assertEquals(0.6f, snapshot.week.points.last().fraction, 0.0001f)
        assertEquals("3/10", snapshot.week.points.last().label)
        // The decoded snapshot does not retain mutable JSON or reinterpret dates on reuse.
        input.getJSONObject(0).put("count", 999)
        assertEquals(3L, snapshot.week.points.last().count)
    }

    @Test fun emptyActivityIsRealZeroAndZeroSessionsNeverDivideByZero() {
        val today = LocalDate.of(2026, 1, 1)
        val snapshot = NativeScreenData.overviewActivity(JSONArray(), today)
        assertEquals(0L, snapshot.today.chars)
        assertEquals(0L, snapshot.averageDurationMs)
        assertEquals(0L, snapshot.week.totalCount)
        assertTrue(snapshot.month.points.all { it.count == 0L && it.fraction == 0f })
        assertEquals("2025-12-26", snapshot.week.points.first().date)
        assertEquals(0L, NativeScreenData.overviewActivity(JSONArray().put(day("2026-01-01", 0)), today).averageDurationMs)
    }

    @Test fun calendarRangesIncludeLeapDaysWithoutTimezoneOrDstOffsets() {
        val snapshot = NativeScreenData.overviewActivity(JSONArray().put(day("2024-02-29", 1)), LocalDate.of(2024, 3, 1))
        assertEquals(listOf("2024-02-24", "2024-02-25", "2024-02-26", "2024-02-27", "2024-02-28", "2024-02-29", "2024-03-01"), snapshot.week.points.map { it.date })
        assertEquals(1L, snapshot.week.totalCount)
    }

    @Test fun corruptActivityFailsInsteadOfShowingFabricatedZeroOrDoubleCounting() {
        for (input in listOf(
            JSONArray().put(day("2026-02-30")),
            JSONArray().put(day("2026-03-10", -1)),
            JSONArray().put(day("2026-03-10", chars = -1)),
            JSONArray().put(day("2026-03-10", ms = -1)),
            JSONArray().put(day("2026-03-10")).put(day("2026-03-10")),
            JSONArray().put(day("2026-03-09", Long.MAX_VALUE)).put(day("2026-03-10", Long.MAX_VALUE))
        )) assertTrue(runCatching { NativeScreenData.overviewActivity(input, LocalDate.of(2026, 3, 10)) }.isFailure)
    }
}
