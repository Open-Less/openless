package com.openless.app

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class ImeShortSpellingTest {
    @Test fun privateMenuKeepsSingleSyllablesAheadOfCompletions() {
        val rows = listOf("西安", "先", "西岸", "现")
        assertEquals(listOf("先", "现"), ImePinyinSpace.rankSpelling("x", rows))
        assertEquals(listOf("先", "现", "西安", "西岸"), ImePinyinSpace.rankSpelling("xian", rows))
        assertEquals(listOf("你好", "你好吗"), ImePinyinSpace.rankSpelling("nih", listOf("你好吗", "你好")))
        for (raw in listOf("xi'an", "nihao", "nh", "niha")) assertEquals(rows, ImePinyinSpace.rankSpelling(raw, rows))
    }

    private fun loadLibrary() {
        val path = System.getenv("IME_LIVE_JNI_LIBRARY")
        assumeTrue(!path.isNullOrBlank())
        System.load(requireNotNull(path))
    }

    @Test fun supplementaryChoiceSurvivesAnotherToolSegment() {
        loadLibrary()
        val h = ImeLiveSessionTest.Harness(pro = """{"tool_editor":true,"translation":true}""",
            pinyinRecall = { when (it) {
                "j" -> listOf("𠮷", "🙂", "吉祥")
                "hao" -> listOf("好")
                else -> emptyList()
            } })
        try {
            h.model.input("j")
            val first = h.settledView { it.first == "j" }.second.single { it.text == "𠮷" }
            h.model.choose(first)
            h.awaitStudio { it.raw == "𠮷" }
            h.model.input("hao")
            val next = h.settledView { it.first == "𠮷hao" }.second.first { it.text == "好" }
            h.model.choose(next)
            h.awaitStudio { it.raw == "𠮷好" }
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun translationRanksThePendingSuffixWithoutWritingTheEditor() {
        loadLibrary()
        val h = ImeLiveSessionTest.Harness(pro = """{"tool_editor":true,"translation":true}""",
            pinyinRecall = { when (it) {
                "l" -> listOf("了解", "了", "来")
                "xian" -> listOf("西安", "先", "现")
                else -> emptyList()
            } })
        try {
            h.model.input("l")
            val first = h.settledView { it.first == "l" }.second.filter { it.id.startsWith("segment:") }
            assertEquals(listOf("了", "来"), first.map { it.text })
            h.model.choose(first.first())
            h.awaitStudio { it.raw == "了" }
            h.model.input("xian")
            val next = h.settledView { it.first == "了xian" }.second
            assertEquals("先", next.first().text)
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    // Point IME_LIVE_PINYIN_ASSETS at an isolated copy of the packaged OLX/TSV assets.
    @Test fun ordinaryKeyboardUsesNativeRowsAndCommitsWhatItShows() {
        loadLibrary()
        val dir = System.getenv("IME_LIVE_PINYIN_ASSETS")
        assumeTrue(!dir.isNullOrBlank())
        val config = JSONObject().put("dataset", "100").put("replica", "auto")
            .put("asset_dir", dir).put("native_asset_dir", dir).toString()
        val packaged = mapOf("biang" to "𰻝", "biangbiang" to "𰻝𰻝")
        for (word in listOf("ling", "shi", "xian", "zhong", "nihao", "nh", "xi'an", "de", "d'e", "e", "hao", "nihaon") + packaged.keys) {
            val editor = ImeLiveSessionTest.FakeEditor()
            val views = LinkedBlockingQueue<Pair<String,List<ImeLiveRow>>>()
            val decoder = object : ImeLiveDecoder {
                override val fullPinyinRecall = true
                override fun decode(raw: String) = error("Unexpected host decode: $raw")
            }
            val frames = java.util.concurrent.ConcurrentLinkedQueue<String>()
            val model = ImeLiveSession(OpenLessNative::nativeImeActorLiveCall, editor, decoder,
                { draft, rows, hint ->
                    frames.offer("$draft/${rows.size}: $hint")
                    views.offer(draft to rows)
                }, {})
            fun await(draft: String): List<ImeLiveRow> {
                val until = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
                while (System.nanoTime() < until) {
                    val (text, rows) = views.poll(100, TimeUnit.MILLISECONDS) ?: continue
                    if (text == draft && (draft.isEmpty() || rows.isNotEmpty())) return rows
                }
                error("No native frame for $draft ($word): $frames")
            }
            try {
                model.start(config)
                await("")
                var first = ""
                word.forEachIndexed { index, key ->
                    val raw = word.take(index + 1)
                    model.input(key.toString())
                    val rows = await(raw)
                    val labels = rows.map { it.text }
                    first = labels.first()
                    fun single(text: String) = text.codePointCount(0, text.length) == 1 &&
                        Character.UnicodeScript.of(text.codePointAt(0)) == Character.UnicodeScript.HAN
                    if (raw == word && word in packaged) {
                        assertEquals(0, editor.writes)
                        val expanded = if (packaged[word] in labels) rows else model.nextPageLoader()?.let { load ->
                            load()
                            await(raw)
                        } ?: rows
                        val target = expanded.firstOrNull { it.text == packaged[word] }
                            ?: error("$word: ${expanded.map { it.text }}")
                        model.choose(target)
                    }
                    if (raw.length == 1) assertTrue("$raw: $labels", labels.all(::single))
                    if (ImePinyinPrior.complete(raw)) assertTrue("$raw: $labels", single(first))
                    if (raw == "nihao") assertEquals("你好", first)
                    if (raw == "xi'an") assertEquals("西安", first)
                    if (raw == "d") assertTrue("大" in labels)
                    if (raw == "d'") assertTrue("$raw: $labels", labels.count { it == "d" } <= 1)
                    if (raw == "nihaon") assertTrue("$raw: $labels", labels.none { it.endsWith("on") && it.firstOrNull()?.let(::isPinyinHan) == true })
                    if (raw == "e") assertTrue("额" in labels)
                    if (raw == "hao") assertTrue("好" in labels)
                    if (raw == "d'e") {
                        assertTrue("$raw: $labels", "大额" in labels)
                        assertTrue("$raw: $labels", labels.all { it.length == 2 && it.all(::isPinyinHan) })
                    }
                    if (raw == "nh") assertTrue("$raw: $labels", first.length == 2 && first.all(::isPinyinHan))
                }
                if (word in packaged) {
                    await("")
                    assertEquals(word, packaged[word], editor.text)
                    assertEquals(1, editor.writes)
                    continue
                }
                assertEquals(0, editor.writes)
                model.space()
                if (word == "nihaon") {
                    assertEquals("你好", first)
                    val remaining = await("n")
                    assertEquals("你好", editor.text)
                    assertEquals(1, editor.writes)
                    assertTrue(remaining.any { it.text == "你" })
                    continue
                }
                await("")
                assertEquals(word, first, editor.text)
                assertEquals(1, editor.writes)
            } finally { model.close().get(5, TimeUnit.SECONDS) }
        }
    }
}
