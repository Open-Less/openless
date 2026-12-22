package com.openless.app

import android.os.Looper
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@LooperMode(LooperMode.Mode.PAUSED)
class RimePinyinControllerTest {
    private fun drain() {
        RimeTaskQueue.executor.submit {}.get(5, TimeUnit.SECONDS)
        shadowOf(Looper.getMainLooper()).idle()
    }

    private class Menu(val pages: List<List<String>>) {
        var input = ""
        var revision = 0
        val selections = mutableListOf<String>()
        val offsets = mutableListOf<Int>()
        val sessions = mutableListOf<String>()
        var shown = emptyList<String>()
        val update: (List<String>) -> Unit = { shown = it }
        val controller = RimePinyinController(RuntimeEnvironment.getApplication(), request = { op, _, arg ->
            val result = JSONObject()
            when (op) {
                "create" -> { sessions.add(arg); result.put("session", "private-session") }
                "key" -> { input += arg.toInt().toChar(); revision++ }
                "select_absolute" -> { selections.add(arg); input = ""; revision++ }
                "candidates" -> if (input.isNotEmpty()) {
                    val offset = if (arg.isEmpty()) 0 else arg.substringBefore('@').toInt()
                    if (arg.isNotEmpty()) check(arg == "$offset@$revision")
                    offsets.add(offset)
                    val page = pages.indices.first { pages.take(it).sumOf { labels -> labels.size } == offset }
                    result.put("candidateOffset", offset).put("candidateHasNext", page < pages.lastIndex)
                        .put("candidates", JSONArray(pages[page]))
                }
                "state", "destroy" -> Unit
                else -> error(op)
            }
            result.put("input", input).put("preedit", input).put("revision", revision)
        }, initialize = {}, ready = { true }, engineGeneration = { 0 })
    }

    @Test fun privateLetterRetainsAbsoluteIndicesAcrossHiddenRowsAndDuplicatePages() {
        val m = Menu(listOf(listOf("历史"), listOf("了解", "了"), listOf("联系", "了", "来")))
        try {
            m.controller.appendLetter('l', m.update); drain()
            assertEquals(listOf("了"), m.shown)
            m.controller.nextPageLoader(m.update)!!.invoke(); drain()
            assertEquals(listOf("了", "了", "来"), m.shown)
            assertEquals(listOf(0, 1, 3), m.offsets)
            assertNull(m.controller.nextPageLoader(m.update))
            m.controller.selectCandidateAt("了", m.update, 1); drain()
            assertEquals(listOf("4@1"), m.selections)
            assertEquals(listOf("private"), m.sessions)
        } finally { m.controller.shutdown(); drain() }
    }

    @Test fun spaceAndConfirmationChooseTheVisibleCharacterEvenBeforePublication() {
        for (queued in listOf(false, true)) for (space in listOf(false, true)) {
            val m = Menu(listOf(listOf("历史", "了", "来")))
            try {
                m.controller.appendLetter('l', m.update)
                if (!queued) { drain(); assertEquals(listOf("了", "来"), m.shown) }
                if (space) m.controller.space(m.update) else m.controller.confirmFirst(m.update) { fail() }
                drain()
                assertEquals("queued=$queued space=$space", listOf("1@1"), m.selections)
                assertEquals(listOf("private"), m.sessions)
            } finally { m.controller.shutdown(); drain() }
        }
    }

    @Test fun completeSyllableKeepsAlternativesAndNoCharacterDoesNotBlankTheMenu() {
        val m = Menu(listOf(listOf("西安", "先", "现")))
        try {
            for (letter in "xian") m.controller.appendLetter(letter, m.update)
            drain()
            assertEquals(listOf("先", "现", "西安"), m.shown)
            m.controller.space(m.update); drain()
            assertEquals(listOf("1@4"), m.selections)
        } finally { m.controller.shutdown(); drain() }
        val fallback = Menu(listOf(listOf("历史")))
        try {
            fallback.controller.appendLetter('l', fallback.update); drain()
            assertEquals(listOf("历史"), fallback.shown)
        } finally { fallback.controller.shutdown(); drain() }
    }
}
