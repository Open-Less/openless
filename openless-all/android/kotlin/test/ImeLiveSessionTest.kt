package com.openless.app

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import java.util.concurrent.CompletableFuture
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

class NativePinyinPreeditTest {
    @Test fun nativeDraftKeepsBoundariesDuringTypingAndBackspace() {
        assertEquals("ni hao", nativePinyinPreedit("nihao"))
        assertEquals("ni ha", nativePinyinPreedit("niha"))
        assertEquals("ni h", nativePinyinPreedit("nih"))
        assertEquals("ni", nativePinyinPreedit("ni"))
        assertEquals("wo xiang qu bei jing", nativePinyinPreedit("woxiangqubeijing"))
        assertEquals("ni hao sh", nativePinyinPreedit("nihaosh"))
        assertNull(nativePinyinPreedit(""))
        assertNull(nativePinyinPreedit("64426"))
    }

    @Test fun typedBoundariesAndConsumedPrefixKeepTheirRawOffsets() {
        assertEquals("xian", nativePinyinPreedit("xian"))
        assertEquals("xi'an", nativePinyinPreedit("xi'an"))
        assertEquals("xi'", nativePinyinPreedit("xi'"))
        val raw = "你好xi'annihao"
        val preedit = nativePinyinPreedit(raw)
        assertEquals("你好xi'an ni hao", preedit)
        val display = ImePinyinDisplay.from(raw, preedit)
        assertEquals("你好xi'an'ni'hao", display.text)
        for (i in 0..raw.length) assertEquals(i, display.hit(display.caret(i)))
    }

    @Test fun continuousNativeTypingAndDeletionPreserveLettersOnEveryFrame() {
        val raw = "nihaoshijie".repeat(10)
        for (size in (1..raw.length) + (raw.length downTo 0)) {
            val draft = raw.take(size)
            val display = ImePinyinDisplay.from(draft, nativePinyinPreedit(draft))
            assertEquals(draft, display.text.replace("'", ""))
            if (size >= 5) assertTrue(display.text.startsWith("ni'hao"))
            assertEquals(size, display.hit(display.text.length))
        }
        assertEquals(List(10) { "ni hao shi jie" }.joinToString(" "), nativePinyinPreedit(raw))
    }
}

/** A private-panel document has no host composition span; its confirmed commit
 *  must retire the typed draft instead of leaving a residue that blocks Send. */
class ImeLocalDraftRetireTest {
    @Test fun panelOwnedCommitClearsTheWholeTypedDraft() {
        assertEquals("", retireLocalDraft("nihao", 0, true))
        assertEquals("", retireLocalDraft("nihao", 5, true))
        assertEquals("", retireLocalDraft("", 0, true))
    }

    @Test fun hostCommitStillHonorsTheConsumedPrefix() {
        assertEquals("hao", retireLocalDraft("nihao", 2, false))
        assertEquals("", retireLocalDraft("nihao", 5, false))
        assertEquals("", retireLocalDraft("nihao", 99, false))
    }
}

/** Requires host JNI cdylib via IME_LIVE_JNI_LIBRARY; otherwise standard Gradle tests skip it.
 * Uses the REAL Rust registry/controller/mailbox, not a fake JSON server. Editor is deterministic.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class ImeLiveSessionTest {
    private fun greetingPack() = singleRowPack("nihao", "你好")

    private companion object {
        fun singleRowPack(key: String, word: String, kind: Byte = 0): ByteArray {
            val pool = key.toByteArray() + byteArrayOf(0) +
                java.nio.ByteBuffer.allocate(4).order(java.nio.ByteOrder.LITTLE_ENDIAN).putInt(900).array() +
                word.toByteArray()
            return "OLX1".toByteArray() + byteArrayOf(kind) +
                java.nio.ByteBuffer.allocate(12).order(java.nio.ByteOrder.LITTLE_ENDIAN)
                    .putInt(1).putInt(0).putInt(pool.size).array() + pool
        }
    }

    @Test fun mismatchedNativeDigestRejectsQueryWithoutDecoderFallback() {
        val reply = CompletableFuture<String>()
        val h = Harness(nativePack = greetingPack(), fault = "native_digest", afterNativeQuery = { reply.complete(it) })
        try {
            h.model.input("nihao")
            val events = JSONObject(JSONObject(reply.get(5, TimeUnit.SECONDS)).getString("response")).getJSONArray("events")
            val rejection = events.getJSONObject(0)
            assertEquals("rejected", rejection.getString("event"))
            assertEquals("native_unavailable", rejection.getString("code"))
            h.settledView { it.first == "nihao" && it.second.isEmpty() }
            assertTrue(h.decoded.isEmpty())
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun blockedNativeReplyShowsSegmentedDraftAndCannotRearmOldRows() {
        val entered = CompletableFuture<Unit>()
        val release = CompletableFuture<Unit>()
        val h = Harness(nativePack = greetingPack(), afterNativeQuery = {
            if (entered.complete(Unit)) release.get(10, TimeUnit.SECONDS)
        })
        try {
            h.model.input("nihao")
            entered.get(5, TimeUnit.SECONDS)
            h.await { it.first == "nihao" && it.second.isEmpty() }
            assertEquals("ni hao", h.model.presentedSpelling)
            val pending = h.model.presentationSequence
            h.model.input("m")
            assertFalse(h.model.canPresent(pending))
            release.complete(Unit)
            h.await {
                assertFalse(it.first == "nihao" && it.second.isNotEmpty())
                it.first == "nihaom"
            }
            assertTrue(h.decoded.isEmpty())
            assertEquals(0, h.editor.writes)
        } finally { release.complete(Unit); h.model.close() }
    }

    @Test fun fullRecallPublishesContextOrderAfterPrefixProbe() {
        val published = CompletableFuture<List<String>>()
        val h = Harness(allowContext = true, editor = FakeEditor().apply { text = "前"; caret = 1 },
            pinyinRecall = { if (it == "nihao") listOf("你好", "拟好") else emptyList() },
            contextRank = { rows -> rows.sortedBy { it != "拟好" } }, published = published)
        try {
            h.model.input("nihao")
            assertEquals("拟好", published.get(5, TimeUnit.SECONDS).first())
        } finally { h.model.close() }
    }

    @Test fun validatedNativePackPublishesThroughActorAndCommitsOnce() {
        val h = Harness(nativePack = greetingPack())
        try {
            h.model.input("nihao")
            val rows = h.settledView { it.second.any { row -> row.text == "你好" } }.second
            assertTrue("native route must bypass Rime decoding", h.decoded.isEmpty())
            assertEquals("ni hao", h.model.presentedSpelling)
            val row = rows.first { it.text == "你好" }
            h.model.choose(row)
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            h.model.choose(row)
            h.settledView { it.first.isEmpty() }
            assertEquals(1, h.editor.writes)
            assertEquals("你好", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun nativeOlxWeatherUpdatesEachKeyThroughJni() {
        val dir = System.getenv("IME_PAGE_OLX")
        assumeTrue("Requires staged OLX files", !dir.isNullOrBlank())
        val h = Harness(nativeDir = dir, personalization = false)
        try {
            val raw = "jintiantianqihenhao"
            val leaders = mapOf(9 to "今天体", 13 to "今天天气", 19 to "今天天气很好")
            for ((index, key) in raw.withIndex()) {
                val prefix = raw.take(index + 1)
                h.model.input(key.toString())
                val rows = h.settledView { it.first == prefix && it.second.isNotEmpty() }.second
                leaders[prefix.length]?.let { expected ->
                    assertEquals(prefix, expected, rows.first().text)
                    assertEquals(prefix, prefix.length, rows.first().consumeEnd)
                }
                assertEquals(prefix, 0, h.editor.writes)
            }
            assertTrue(h.decoded.isEmpty())
        } finally { h.model.close() }
    }

    @Test fun nativeOlxRetypedWeatherRejectsOldGrantThroughJni() {
        val dir = System.getenv("IME_PAGE_OLX")
        assumeTrue("Requires staged OLX files", !dir.isNullOrBlank())
        val h = Harness(nativeDir = dir, personalization = false)
        try {
            val raw = "jintiantianqi"
            h.model.input(raw)
            val old = h.settledView { it.first == raw && it.second.isNotEmpty() }.second.first()
            assertEquals("今天天气", old.text)
            h.model.backspace()
            h.settledView { it.first == raw.dropLast(1) && it.second.isNotEmpty() }
            h.model.input(raw.takeLast(1))
            val current = h.settledView { it.first == raw && it.second.isNotEmpty() }.second.first()
            assertEquals(old.text, current.text)
            assertTrue(old.revision != current.revision)
            h.model.choose(old)
            h.settledView { it.first == raw && it.second.firstOrNull()?.revision == current.revision }
            assertEquals(0, h.editor.writes)
            h.model.choose(current)
            h.await { it.first.isEmpty() && h.editor.text == "今天天气" }
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun nativeOlxLongSentencesKeepWholeFirstThroughJni() {
        val dir = System.getenv("IME_PAGE_OLX")
        assumeTrue("Requires staged OLX files", !dir.isNullOrBlank())
        for ((raw, expected) in listOf("woxiangqubeijing" to "我想去北京", "jintiantianqihenhao" to "今天天气很好")) {
            val h = Harness(nativeDir = dir, personalization = false)
            try {
                h.model.input(raw)
                val rows = h.settledView { it.first == raw && it.second.isNotEmpty() }.second
                assertEquals(expected, rows.first().text)
                assertEquals(raw.length, rows.first().consumeEnd)
                val prefix = rows[1]
                assertTrue(expected.startsWith(prefix.text))
                assertTrue(prefix.consumeEnd in 1 until raw.length)
                assertEquals(0, h.editor.writes)
                assertTrue(h.decoded.isEmpty())
                h.model.choose(rows.first())
                h.await { it.first.isEmpty() && h.editor.text == expected }
                assertEquals(1, h.editor.writes)
            } finally { h.model.close() }
        }
    }

    @Test fun nativeOlxPrefixChoicesPreservesTailThroughJni() {
        verifyPrefixChoices(useSpace = false)
        verifyPrefixChoices(useSpace = true)
    }

    private fun verifyPrefixChoices(useSpace: Boolean) {
        val dir = System.getenv("IME_PAGE_OLX")
        assumeTrue("Requires staged OLX files", !dir.isNullOrBlank())
        for ((raw, top, tails) in listOf(
            Triple("woxiangqubeijing", listOf("我想去北京", "我想去", "我想"), listOf("beijing", "qubeijing")),
            Triple("jintiantianqihenhao", listOf("今天天气很好", "今天天气", "今天天"), listOf("henhao", "qihenhao"))
        )) for ((offset, tail) in tails.withIndex()) {
            val choice = offset + 1
            val h = Harness(nativeDir = dir, personalization = false)
            try {
                h.model.input(raw)
                val rows = h.settledView { it.first == raw && it.second.isNotEmpty() }.second
                assertEquals(raw, top, rows.take(3).map { it.text })
                assertEquals(tail, raw.drop(rows[choice].consumeEnd))
                h.model.choose(rows[choice])
                // Native grants commit their consumed span; only private segment rows defer the write.
                val rest = h.settledView { it.first == tail && it.second.isNotEmpty() }.second
                assertEquals(top[choice], h.editor.text)
                assertEquals(1, h.editor.writes)
                assertEquals(rest.map { it.text }.toString(), top[0].removePrefix(top[choice]), rest.first().text)
                if (useSpace) h.model.space() else h.model.choose(rest.first())
                h.await { it.first.isEmpty() && h.editor.text == top[0] }
                assertEquals(2, h.editor.writes)
                assertTrue(h.decoded.isEmpty())
            } finally { h.model.close() }
        }
    }

    @Test fun nativeOlxScrollKeepsLastGrantThroughJni() {
        val dir = System.getenv("IME_PAGE_OLX")
        assumeTrue("Requires staged OLX files", !dir.isNullOrBlank())
        val h = Harness(nativeDir = dir, personalization = false)
        try {
            h.model.input("yi")
            var rows = h.settledView { it.first == "yi" && it.second.isNotEmpty() }.second
            assertEquals(6, rows.size)
            var pages = 0
            while (true) {
                val load = h.model.nextPageLoader() ?: break
                val previous = rows
                load(); load()
                rows = h.settledView { it.first == "yi" && it.second.size > previous.size }.second
                assertEquals(previous, rows.take(previous.size))
                assertEquals(rows.size, rows.distinctBy { it.id }.size)
                assertEquals(rows.size, rows.distinctBy { it.text }.size)
                check(++pages <= 16)
            }
            assertEquals(16, pages)
            assertEquals(377, rows.size)
            assertEquals("𬺈", rows.last().text)
            h.model.choose(rows.last())
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("𬺈", h.editor.text)
            assertTrue(h.decoded.isEmpty())
        } finally { h.model.close() }
    }

    @Test fun nativeOlxNumberSwitchFlushesPendingLettersOnlyOnce() {
        val dir = System.getenv("IME_PAGE_OLX")
        assumeTrue("Requires staged OLX files", !dir.isNullOrBlank())
        val h = Harness(nativeDir = dir, personalization = false)
        try {
            for (letter in "nihao") h.model.input(letter.toString())
            val first = h.model.finishPinyinForSwitch()
            val second = h.model.finishPinyinForSwitch()
            assertTrue(first.get(5, java.util.concurrent.TimeUnit.SECONDS))
            assertTrue(second.get(5, java.util.concurrent.TimeUnit.SECONDS))
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("nihao", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun nativeOlxFilteredFrontAndWholeWordDeltasThroughJni() {
        val dir = System.getenv("IME_PAGE_OLX")
        assumeTrue("Requires staged OLX files", !dir.isNullOrBlank())
        for ((raw, word, tail) in listOf(Triple("ai", "毐", ""), Triple("can", "粲", ""),
            Triple("he", "荷", ""), Triple("aa", "锕", "a"), Triple("yizhi", "遗址", ""))) {
            val h = Harness(nativeDir = dir, personalization = false)
            try {
                h.model.input(raw)
                fun rows() = h.settledView { it.first == raw && it.second.isNotEmpty() }.second
                val front = rows()
                if (raw != "yizhi") assertEquals(raw, 5, front.size)
                requireNotNull(h.model.nextPageLoader()) { "$raw cache" }.invoke()
                val cached = rows()
                assertTrue(raw, cached.size > front.size && cached.none { it.text == word })
                requireNotNull(h.model.nextPageLoader()) { "$raw delta" }.invoke()
                val extended = rows()
                assertTrue("$raw missing $word: $extended", extended.any { it.text == word })
                assertTrue(raw, extended.containsAll(cached))
                h.model.choose(extended.single { it.text == word })
                h.await { h.editor.writes == 1 && it.first == tail }
                assertEquals(raw, word, h.editor.text)
                assertTrue(h.decoded.isEmpty())
            } finally { h.model.close() }
        }
    }

    @Test fun nativeDisplayKeepsAuthorizedIdAndRealUnconsumedTail() {
        for ((input, end, tail) in listOf(Triple("nihao", 5, ""), Triple("nihaon", 5, "n"))) {
            val reply = CompletableFuture<String>()
            val h = Harness(nativePack = greetingPack(), afterNativeQuery = { reply.complete(it) })
            try {
                h.model.input(input)
                val rows = h.settledView { it.first == input && it.second.any { row -> row.text == "你好" } }.second
                val events = JSONObject(JSONObject(reply.get(5, TimeUnit.SECONDS)).getString("response")).getJSONArray("events")
                val snapshot = (0 until events.length()).map { events.getJSONObject(it) }
                    .last { it.optString("event") == "state" }.getJSONObject("snapshot")
                val candidates = snapshot.getJSONArray("candidates")
                val selected = rows.first { it.text == "你好" }
                val authorized = (0 until candidates.length()).map { candidates.getJSONObject(it) }
                    .first { it.getString("id") == selected.id }
                assertEquals(end, authorized.getInt("consume_end"))
                assertEquals("你好", authorized.getString("text"))
                assertTrue(h.decoded.isEmpty())
                h.model.choose(selected)
                h.await { h.editor.writes == 1 && it.first == tail }
                assertEquals("你好", h.editor.text)
            } finally { h.model.close() }
        }
    }

    @Test fun firstClassKeyboardOwnersCommitThenDiscardUnconfirmedDraftAcrossRepeatedSwitches() {
        val editor = FakeEditor()
        val owner = ImeWriterOwner()
        var expected = ""
        for (id in listOf("pinyin26", "pinyin9", "wubi", "double", "handwriting", "english", "double", "pinyin26", "pinyin9")) {
            val pro = when (id) {
                "pinyin9" -> "{\"t9\":true}"
                "wubi" -> "{\"scheme\":\"wubi86\"}"
                "double" -> "{\"scheme\":\"flypy\"}"
                "handwriting" -> "{\"handwriting\":true}"
                else -> "{}"
            }
            assertFalse(owner.blocked)
            val h = Harness(editor, english=id=="english", pro=pro, owner=owner, personalization=false)
            try {
                val word = when(id) { "wubi" -> "你"; "handwriting" -> "一"; "english" -> "hello"; else -> "你好" }
                if(id=="handwriting") h.model.recognizeInk(listOf(listOf(.1f to .5f, .9f to .5f)))
                else h.model.input(when(id) { "pinyin9" -> "64426"; "wubi" -> "wqiy"; "double" -> "nihc"; "english" -> "hello"; else -> "nihao" })
                val rows=h.settledView { it.second.any { row -> row.text==word } }.second
                val writes=editor.writes
                h.model.choose(rows.first { it.text==word })
                h.await { it.first.isEmpty() && editor.writes==writes+1 }
                expected+=word; assertEquals(expected,editor.text)
                h.model.input("x"); h.await { it.first=="x" }
                assertFalse(h.model.handoffIdle())
            } finally { owner.retire(h.model).get(5,TimeUnit.SECONDS) }
            assertFalse(owner.blocked);assertEquals(expected,editor.text)
        }
    }
    @Test fun modeRetirementRevokesLateDecoderWithoutWritingOrPublishingIntoNextOwner() {
        val owner=ImeWriterOwner();val editor=FakeEditor();val delayed=CompletableFuture<List<String>>()
        val old=Harness(editor,owner=owner,decodeGate=delayed)
        old.model.input("nihao");old.await { it.first=="nihao" }
        owner.retire(old.model).get(5,TimeUnit.SECONDS)
        val next=Harness(editor,owner=owner,pro="{\"scheme\":\"wubi86\"}")
        try {
            delayed.complete(listOf("迟到候选"))
            next.model.input("wqiy")
            val rows=next.settledView { it.second.any { row -> row.text=="你" } }.second
            assertFalse(rows.any { it.text=="迟到候选" })
            next.model.choose(rows.first { it.text=="你" });next.await { editor.writes==1 && it.first.isEmpty() }
            assertEquals("你",editor.text)
        } finally { owner.retire(next.model).get(5,TimeUnit.SECONDS) }
    }
    @Test fun twentyDLocalContactCandidatePreviewCommitAckAndUndoWithoutLearning(){
        val h=Harness(personalization=false)
        try{
            h.model.input("zhang");val row=h.await{it.second.any{r->r.text=="张三"}}.second.first{it.text=="张三"}
            assertEquals(0,h.editor.writes);h.model.choose(row);h.await{h.editor.writes==1};assertEquals("张三",h.editor.text)
            h.views.clear();h.model.backspace();h.await{it.first=="zhang"&&h.editor.writes==2&&h.editor.text.isEmpty()}
        }finally{h.model.close()}
    }
    @Test fun twentyDSystemConsentCodeUsesExistingSingleUseSuggestionGrantAndStaleDraftRejects(){
        val h=Harness();try{
            h.model.offerSuggestions("验证码 123456");val row=h.await{it.second.any{r->r.id.startsWith("suggestion:")}}.second.first{it.id.startsWith("suggestion:")}
            assertEquals(0,h.editor.writes);h.model.chooseSuggestion(row);h.await{h.editor.writes==1};assertEquals("123456",h.editor.text)
            h.model.chooseSuggestion(row);h.model.input("x");h.await{it.first=="x"};assertEquals(1,h.editor.writes)
        }finally{h.model.close()}
        val stale=Harness();try{
            stale.model.offerSuggestions("验证码 654321");val row=stale.await{it.second.any{r->r.id.startsWith("suggestion:")}}.second.first{it.id.startsWith("suggestion:")}
            stale.model.input("x");stale.await{it.first=="x"};stale.model.chooseSuggestion(row);stale.model.input("y");stale.await{it.first=="xy"};assertEquals(0,stale.editor.writes)
        }finally{stale.model.close()}
    }
    @Test fun toolWubiCanChooseBeyondFirstPageWithoutWritingHost() {
        for ((scheme, code) in listOf("wubi86" to "trnt", "wubi98" to "trny")) {
            val decoder = ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(), scheme = scheme,
                toolEditor = true, initialize = { error("unexpected legacy init") },
                executor = java.util.concurrent.Executor { it.run() })
            val h = Harness(pro = """{"scheme":"$scheme","tool_editor":true}""", toolDecoder = decoder)
            try {
                h.model.input(code)
                val first = h.await { it.first == code && it.second.any { r -> r.text == "我" } }
                h.model.choose(first.second.first { it.text == "我" })
                h.await { it.first == "我" }
                h.model.input("w")
                val next = h.await { it.first == "我w" && it.second.count { r -> r.id.startsWith("segment:") } > 12 }
                val row = next.second.filter { it.id.startsWith("segment:") }[12]
                h.model.choose(row)
                h.await { it.first == "我" + row.text }
                assertEquals(0, h.editor.writes)
            } finally { h.model.close().get(5, TimeUnit.SECONDS) }
        }
    }

    @Test fun twentyWubiBothSchemesPreviewCommitAckPredictionDismissAndUnknown() {
        for (scheme in listOf("wubi86", "wubi98")) {
            val h=Harness(pro="{\"scheme\":\"$scheme\",\"fuzzy\":1023,\"t9\":true}")
            try {
                assertFalse(h.model.t9Enabled)
                h.model.input("wqiy")
                val rows=h.await{it.first=="wqiy"&&it.second.any{row->row.text=="你"}}
                assertEquals(0,h.editor.writes)
                assertTrue(h.decoded.contains("wqiy"));assertFalse(h.decoded.contains("ni"))
                h.model.choose(rows.second.first{it.text=="你"});h.await{h.editor.writes==1}
                assertEquals("你",h.editor.text)
                val committed = h.settledView { it.first.isEmpty() }
                h.views.clear();h.model.backspace()
                if (committed.second.any { it.id == "prediction" }) {
                    h.await { h.editor.deletes == 1 && it.second.isEmpty() }
                    assertEquals(1,h.editor.writes)
                } else {
                    h.await { it.first == "wqiy" && h.editor.writes == 2 && h.editor.text.isEmpty() }
                }
            } finally { h.model.close() }
            val unknown=Harness(FakeEditor().apply{this.unknown=true},pro="{\"scheme\":\"$scheme\"}")
            try {
                unknown.model.input("wqiy");val row=unknown.await{it.second.any{r->r.text=="你"}}.second.first{it.text=="你"}
                unknown.model.choose(row);unknown.await{unknown.model.blocked};unknown.model.choose(row);unknown.model.space()
                assertEquals(1,unknown.editor.writes)
            } finally { unknown.model.close() }
        }
    }
    @Test fun eighteenFormulaTypingInterceptsDecimalAndParenthesesBeforePunctuation() {
        for(pro in listOf("{}","{\"translation\":true,\"translation_cloud\":true}")) {
            val providerEntered=java.util.concurrent.CountDownLatch(1)
            val h=Harness(pro=pro,cloud={_,_->providerEntered.countDown();"{}"});try {
                for(value in listOf("1","2","5","*","(","8","+","0","。","0",")","="))h.model.input(value)
                val rows=h.await{it.second.any{r->r.text=="1000"}}
                assertEquals(0,h.editor.writes)
                assertFalse("formula must never enter translation/LLM",providerEntered.await(600,TimeUnit.MILLISECONDS))
                h.model.choose(rows.second.first{it.text=="1000"});h.await{h.editor.writes==1}
                assertEquals("1000",h.editor.text)
            }finally{h.model.close()}
        }
    }
    @Test fun rawPinyinEnterDoesNotRequireDecodedCandidateRows() {
        val decode = CompletableFuture<List<String>>()
        val h = Harness(decodeGate = decode)
        try {
            h.model.input("nihao")
            h.await { it.first == "nihao" }
            h.model.commitRaw()
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("nihao", h.editor.text)
            decode.complete(listOf("你好"))
            assertEquals(1, h.editor.writes)
        } finally { decode.complete(emptyList()); h.model.close() }
    }

    @Test fun eighteenMiddlePinyinInsertDeleteAndStaleSelectionAreSafe() {
        val h=Harness();try {
            h.model.input("nihao");val old=h.await{it.second.any{r->r.text=="你好"}}.second.first{it.text=="你好"}
            h.model.setDraftCursor(2);h.model.input("x");h.await{it.first=="nixhao"}
            h.model.choose(old);h.model.backspace();val rows=h.await{it.first=="nihao"&&it.second.any{r->r.text=="你好"&&r.revision!=old.revision}}
            assertEquals(0,h.editor.writes);h.model.choose(rows.second.first{it.text=="你好"});h.await{h.editor.writes==1}
            h.model.input("z");h.await{it.first=="z"};assertEquals(-1,h.model.draftCursor)
        }finally{h.model.close()}
    }
    @Test fun eighteenQueuedCursorDeltasAccumulateAndExternalFocusClearsDraft() {
        val h=Harness();try {
            h.model.input("nihao");h.await{it.second.any{r->r.text=="你好"}}
            h.model.moveCursor(-1);h.model.moveCursor(-1);h.model.input("x");h.await{it.first=="nihxao"}
            h.editor.version++;h.model.observeExternalChange();h.await{it.first.isEmpty()}
            assertEquals(-1,h.model.draftCursor);assertEquals(0,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun eighteenDoubleSpaceIsOptInAndAvoidsDecimalUrlAndEmail() {
        for(value in listOf("hello","1.2","https://example.com","a@b.com")) {
            val h=Harness(english=true);try {
                h.model.configureUx(true,false,false)
                h.model.input(value);h.await{it.first==value};h.model.space();h.model.space()
                h.await{h.editor.writes==2}
                assertEquals(if(value=="hello")"hello. " else "$value  ",h.editor.text)
            }finally{h.model.close()}
        }
        val chinese=Harness();try {
            chinese.model.configureUx(true,false,false);chinese.model.input("nihao")
            chinese.await{it.second.any{r->r.text=="你好"}};chinese.model.space();chinese.model.space()
            chinese.await{chinese.editor.writes==2};assertEquals("你好。",chinese.editor.text)
        }finally{chinese.model.close()}
    }
    @Test fun literalKeysCommitInOrderWithoutPublishingCandidateFrames() {
        for (english in listOf(false, true)) {
            val h = Harness(english = english, predictions = false)
            try {
                val literal = "1234567890Q'q"
                literal.forEach { h.model.insertLiteral(it.toString(), finishWord = true) }
                h.await { frame ->
                    assertEquals("literal must not appear as preedit", "", frame.first)
                    h.editor.writes == literal.length
                }
                assertEquals(literal, h.editor.text)
                assertTrue(h.decoded.isEmpty())
                assertFalse(h.model.hasDraft())
            } finally { h.model.close() }
        }
    }

    @Test fun literalKeyConfirmsPriorWordBeforeWritingDigit() {
        val h = Harness(predictions = false)
        try {
            h.model.input("nihao")
            h.await { it.second.firstOrNull()?.text == "你好" }
            h.model.insertLiteral("7", finishWord = true)
            h.await { h.editor.writes == 2 }
            assertEquals("你好7", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun eighteenKaomojiLiteralNeverReentersPunctuationOrDecoderAndUnknownCannotRetry() {
        val h=Harness();try {
            val face="(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧";h.model.insertLiteral(face);h.await{h.editor.writes==1}
            assertEquals(face,h.editor.text)
            h.model.input("ni");h.await{it.first=="ni"};h.model.insertLiteral("(＾▽＾)");h.model.input("x");h.await{it.first=="nix"}
            assertEquals(1,h.editor.writes)
        }finally{h.model.close()}
        val unknown=Harness();try {
            unknown.editor.unknown=true;unknown.model.insertLiteral("(＾▽＾)");unknown.await{unknown.model.blocked}
            unknown.model.insertLiteral("(＾▽＾)");unknown.model.backspace();assertEquals(1,unknown.editor.writes)
        }finally{unknown.model.close()}
    }
    @Test fun eighteenIndependentMixedSpacingUsesNativeCommit() {
        val h=Harness();try {
            h.model.configureUx(false,true,false);h.model.input("中文abc中文123")
            val rows=h.settledView{it.first=="中文abc中文123"&&it.second.any{r->r.id=="0"}}
            h.model.choose(rows.second.first{it.id=="0"});h.await{h.editor.writes==1}
            assertEquals("中文 abc 中文123",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun dailyPairsAndCursorUseRealCoreGrants(){
        val h=Harness();try{
            h.model.input("(");h.await{h.editor.writes==1};assertEquals("（）",h.editor.text);assertEquals(1,h.editor.caret)
            h.model.input(")");h.await{h.editor.writes==2};assertEquals("（）",h.editor.text);assertEquals(2,h.editor.caret)
            h.model.moveCursor(-1);h.await{h.editor.writes==3};assertEquals(1,h.editor.caret);assertEquals("（）",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun oneTimeSuggestionCannotBeReplayed(){
        val h=Harness();try{
            h.model.offerSuggestions("验证码 123456");val row=h.await{it.second.any{r->r.id.startsWith("suggestion:")}}.second.first()
            h.model.chooseSuggestion(row);h.await{h.editor.writes==1};assertEquals("123456",h.editor.text)
            h.model.chooseSuggestion(row);h.model.input("x");h.await{it.first=="x"};assertEquals(1,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun explicitBlockRefreshesAndInvalidatesOldCandidate(){
        val h=Harness();try{
            h.model.input("nihao");val row=h.await{it.second.any{r->r.text=="你好"}}.second.first{it.text=="你好"}
            h.model.candidateAction(row,"block");h.await{it.first=="nihao"&&it.second.none{r->r.text=="你好"}}
            h.model.choose(row);h.model.input("x");h.await{it.first=="nihaox"};assertEquals(0,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun corePaginationPreservesCandidateIds(){
        val h=Harness();try{
            h.model.input("page");val first=h.settledView{it.second.any{r->r.text=="候选1"}}.second
            assertFalse(first.any{it.id.startsWith("page:") || it.text.contains("下一页")})
            val load=checkNotNull(h.model.nextPageLoader());repeat(5){load()}
            val appended=h.await{it.second.any{r->r.text=="候选7"}}.second
            assertTrue(appended.containsAll(first))
            assertEquals(appended.size,appended.map{it.id}.distinct().size)
            assertNull(h.model.nextPageLoader())
            val row=appended.first{it.text=="候选7"}
            h.model.choose(row);h.await{h.editor.writes==1};assertEquals("候选7",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun lockedPagesYieldAndRetryOnlyTheFailedOffset() {
        val offsets = java.util.concurrent.CopyOnWriteArrayList<Int>()
        val retries = LinkedBlockingQueue<Int>()
        val h = Harness(predictions = false, pinyinRecall = { listOf("你好") }, pageFixture = { offset ->
            offsets.add(offset)
            when {
                offset == 35 && offsets.size == 36 -> throw IllegalStateException("temporary")
                offset == 35 && offsets.size == 37 -> CompletableFuture<ImeDecodedPage>().apply {
                    completeExceptionally(IllegalStateException("temporary"))
                }
                else -> CompletableFuture.completedFuture(ImeDecodedPage(
                    if (offset == 40) listOf("泥") else emptyList(), emptyMap(),
                    if (offset < 40) offset + 1 else null))
            }
        })
        try {
            h.model.input("nihao")
            h.settledView { it.first == "nihao" && it.second.isNotEmpty() }
            h.model.filterBoundary("nihao", "ni")
            h.await { it.first == "nihao" && it.second.isEmpty() }
            h.await { it.first == "nihao" && it.second.isEmpty() }
            assertEquals((0..31).toList(), offsets.toList())
            checkNotNull(h.model.retryablePageLoader()).invoke { retries.offer(offsets.size) }
            assertEquals(36, retries.poll(5, TimeUnit.SECONDS))
            h.await { it.first == "nihao" && it.second.isEmpty() }
            val retry = checkNotNull(h.model.retryablePageLoader())
            retry { retries.offer(offsets.size) }
            assertEquals(37, retries.poll(5, TimeUnit.SECONDS))
            retry { retries.offer(-1) }
            val page = h.await { it.first == "nihao" }
            assertEquals(listOf("泥"), page.second.map { it.text })
            assertEquals((0..35).toList() + 35 + (35..40).toList(), offsets.toList())
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun duplicateOnlyActorPageAdvancesWithoutAnotherScroll() {
        val h = Harness(fault = "duplicatePage")
        try {
            h.model.input("page")
            val first = h.settledView { it.second.any { row -> row.text == "候选1" } }.second
            checkNotNull(h.model.nextPageLoader())()
            val rows = h.await { it.second.any { row -> row.text == "后续候选" } }.second
            assertEquals(first.map { it.text } + "后续候选", rows.map { it.text })
            assertNull(h.model.nextPageLoader())
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun stalePaginationCallbackCannotPolluteNewCompositionOrRetiredSession(){
        val h=Harness();try{
            h.model.input("page");h.settledView{it.second.any{r->r.text=="候选1"}}
            val old=checkNotNull(h.model.nextPageLoader())
            h.model.input("x");old()
            val fresh=h.settledView{it.first=="pagex"}
            assertFalse(fresh.second.any{it.text=="候选7"})
            h.model.close();old();assertEquals(0,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun proDualSchemesConsumeOriginalCodeAndUndoRestoresCode(){
        for((scheme,raw)in listOf("flypy" to "nihc","natural" to "nihk","microsoft" to "nihk","sogou" to "nihk","abc" to "nihk","pyjj" to "nihd","ziguang" to "nihd")){
            val h=Harness(pro="{\"scheme\":\"$scheme\"}", predictions=false);try{
                h.model.input(raw);val row=h.settledView{it.first==raw&&it.second.any{r->r.text=="你好"}}.second.first{it.text=="你好"}
                h.model.choose(row);h.await{h.editor.writes==1};assertEquals("你好",h.editor.text)
                h.model.backspace();h.await{it.first==raw&&it.second.any{r->r.text=="你好"}};assertEquals("",h.editor.text)
            }finally{h.model.close()}
        }
    }
    @Test fun proFuzzyNeverBeatsExactAndPenaltyCanSuppressRecall(){
        for((penalty,expected)in listOf(800 to true,5000 to false)){
            val h=Harness(pro="{\"fuzzy\":1,\"penalty\":$penalty}");try{
                h.model.input("zong");val rows=h.await{it.second.any{r->r.text=="总"}}.second;assertEquals("总",rows.first().text);assertEquals(expected,rows.any{it.text=="中"})
            }finally{h.model.close()}
        }
    }
    @Test fun proEmojiAndDynamicSnippetsUseOrdinaryCoreCommit(){
        val h=Harness(pro="{\"emoji\":true}");try{
            h.model.input("nihao");val rows=h.await{it.second.any{r->r.text=="👋"}}.second;assertEquals("你好",rows.first().text)
            h.model.choose(rows.first{it.text=="👋"});h.await{h.editor.writes==1};assertEquals("👋",h.editor.text)
        }finally{h.model.close()}
        val s=Harness(english=true,pro="{\"templates\":true,\"snippets\":[{\"trigger\":\"addr\",\"template\":\"地址 {date} {time}\"}]}");try{
            s.model.input("addr");val row=s.await{it.second.any{r->r.text.startsWith("地址 ")}}.second.first();assertTrue(Regex("地址 \\d{4}-\\d{2}-\\d{2} \\d{2}:\\d{2}").matches(row.text))
            s.model.choose(row);s.await{s.editor.writes==1 && it.first.isEmpty()};assertEquals(row.text,s.editor.text)
            s.model.backspace();s.await{s.editor.writes==2 && it.first=="addr"};assertEquals("",s.editor.text)
        }finally{s.model.close()}
    }
    @Test fun phraseBodyPrefixIsOptInNonPreferredAndCommitsOnlyOnExplicitChoice(){
        val snippets="\"snippets\":[{\"trigger\":\"a\",\"template\":\"你好，普通问候\",\"category\":\"问候\"},{\"trigger\":\"b\",\"template\":\"你好，置顶问候\",\"category\":\"问候\",\"pinned\":true}]"
        val old=Harness(pro="{$snippets}");try{
            old.model.input("nihao");val rows=old.await{it.second.any{r->r.text=="你好"}}.second
            assertFalse(rows.any{it.text.contains("问候")});assertEquals(0,old.editor.writes)
        }finally{old.model.close()}
        val h=Harness(pro="{\"snippet_prefix\":true,$snippets}");try{
            h.model.input("nihao");val rows=h.await{it.second.any{r->r.text=="你好，置顶问候"}}.second
            assertEquals("你好",rows.first().text);assertTrue(rows.indexOfFirst{it.text=="你好，置顶问候"}<rows.indexOfFirst{it.text=="你好，普通问候"})
            assertEquals(0,h.editor.writes);h.model.choose(rows.first{it.text=="你好，置顶问候"});h.await{h.editor.writes==1}
            assertEquals("你好，置顶问候",h.editor.text);h.model.backspace();h.await{it.first=="nihao"};assertEquals("",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun composingSeparatorDoesNotAcceptThePreviousCandidate() {
        val h = Harness(pinyinRecall = { when (it) {
            "xi" -> listOf("习")
            "xi'an" -> listOf("西安")
            else -> emptyList()
        } })
        try {
            h.model.input("xi")
            h.await { it.second.any { row -> row.text == "习" } }
            h.model.input("'")
            h.model.input("an")
            h.await { it.first == "xi'an" && it.second.any { row -> row.text == "西安" } }
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun proMicrosoftSemicolonIsSecondCodeKeyNotPunctuation(){
        val h=Harness(pro="{\"scheme\":\"microsoft\"}");try{
            h.model.input("n");h.model.input(";");val row=h.await{it.first=="n;"&&it.second.any{r->r.text=="宁"}}.second.first{it.text=="宁"}
            assertEquals(0,h.editor.writes);h.model.choose(row);h.await{h.editor.writes==1};assertEquals("宁",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun fourteenT9SelectsPrefixAndCommitsOriginalDigitRange(){
        // Exercise smart undo without an active prediction strip.
        val h=Harness(pro="{\"t9\":true}", predictions=false);try{
            h.model.input("64426");val rows=h.settledView{it.second.any{r->r.id=="t9:ni"}}.second
            h.model.selectT9(rows.first{it.id=="t9:ni"});val row=h.settledView{it.second.any{r->r.text=="你好"}&&it.second.any{r->r.id=="t9:ni"}}.second.first{it.text=="你好"}
            h.model.choose(row);h.settledView{h.editor.writes==1};assertEquals("你好",h.editor.text)
            h.model.backspace();h.await{it.first=="64426"};assertEquals("",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun t9ActiveLiteralDigitsStayPureDigitsAndNormalTapsStillDecode(){
        // Active literal digits (hold/swipe-up / numeric layer) must stay pure
        // digits in nine-key mode: no host plan, no Han rows, no syllable strip.
        val h=Harness(pro="{\"t9\":true}", predictions=false);try{
            h.model.input("6", literalDecimal = true);h.model.input("4", literalDecimal = true);h.model.input("4", literalDecimal = true)
            val rows=h.settledView{it.first=="644"}.second
            assertEquals(0,h.editor.writes)
            assertTrue("pure digits must offer only the raw digit row", rows.all{it.text=="644"})
            assertFalse(h.decoded.contains("644"))
            h.model.choose(rows.first{it.text=="644"});h.settledView{h.editor.writes==1};assertEquals("644",h.editor.text)
            // Normal T9 taps (literalDecimal=false) in a fresh draft still reach Han.
            h.model.input("64426");val han=h.settledView{it.second.any{r->r.text=="你好"}}.second
            h.model.choose(han.first{it.text=="你好"});h.settledView{h.editor.writes==2};assertEquals("644你好",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun ordinaryT9TapsYieldHanWhenHostReturnsNoWords(){
        // Regression: ordinary (non-literal) nine-key taps on 64426 must offer
        // Chinese. Even when every host/Rime lane returns empty, the local
        // nine-key fallback must show 汉字 — never a bare "64426" digit row
        // as the only candidate. The previous bug rendered exactly that.
        val h=Harness(pro="{\"t9\":true}", predictions=false);try{
            h.model.input("64426")
            val rows=h.settledView{it.second.any{r->r.text=="你好"}}.second
            assertTrue("ordinary T9 taps must yield Han", rows.any{r->r.text=="你好"})
            assertFalse("pure digit string must not replace Chinese candidates", rows.any{r->r.text=="64426"})
            assertEquals(0,h.editor.writes)
            h.model.choose(rows.first{r->r.text=="你好"});h.settledView{h.editor.writes==1};assertEquals("你好",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun ordinaryT9TapsFallBackToLongestPrefixHanWhenExactCodeHasNoWord(){
        // Both 64426 (你好) and 64 (你) match. Prefer the longer prefix.
        val h=Harness(pro="{\"t9\":true}", predictions=false);try{
            h.model.input("644269")
            val longer = h.settledView { it.first == "644269" && it.second.isNotEmpty() }.second
            assertEquals("你好", longer.first().text)
            assertEquals(0, h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun ordinaryT9FallsBackToSingleSyllableWhenNoLongerPrefixMatches(){
        val h=Harness(pro="{\"t9\":true}", predictions=false);try{
            h.model.input("649999")
            val rows=h.settledView{it.second.any{r->r.text=="你"}}.second
            assertTrue("prefix Han fallback must be offered", rows.any{r->r.text=="你"})
            assertFalse("pure digit string must not be the only candidate", rows.any{r->r.text=="649999"})
            assertEquals(0,h.editor.writes)
            h.model.choose(rows.first{r->r.text=="你"});h.settledView{h.editor.writes==1};assertEquals("你",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun fourteenScriptSwitchInvalidatesOldRowsAndPreservesDraft(){
        val h=Harness();try{
            h.model.input("hanyu");val old=h.await{it.second.any{r->r.text=="汉语"}}.second.first{it.text=="汉语"}
            h.model.toggleScript();h.await{it.first=="hanyu"&&it.second.any{r->r.text=="漢語"}}
            h.model.choose(old);h.model.toggleScript();val row=h.await{it.second.any{r->r.text=="汉语"&&r.revision!=old.revision}}.second.first{it.text=="汉语"}
            assertEquals(0,h.editor.writes);h.model.choose(row);h.await{h.editor.writes==1};assertEquals("汉语",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun fourteenClipboardDedupPinDeleteClearAndTransactionalPaste(){
        val h=Harness(pro="{\"clipboard\":true}");try{
            h.model.showClipboard("hello🙂",false);val row=h.await{it.second.any{r->r.id.startsWith("clip:")}}.second.first{it.id.startsWith("clip:")}
            h.model.showClipboard("hello🙂",false);val rows=h.await{it.second.count{r->r.id.startsWith("clip:")}==1}.second
            h.model.clipboardAction(rows.first{it.id.startsWith("clip_pin:")});val pinned=h.await{it.second.any{r->r.text.startsWith("★")}}.second.first{it.id.startsWith("clip:")}
            h.model.clipboardAction(pinned);h.await{h.editor.writes==1};assertEquals("hello🙂",h.editor.text)
            h.model.showClipboard();val rows2=h.await{it.second.any{r->r.id.startsWith("clip:")}}.second
            h.model.clipboardAction(rows2.first{it.id.startsWith("clip_delete:")});h.await{it.second.size==1&&it.second.first().id=="clip_clear"}
            h.model.clipboardAction(ImeLiveRow("clip_clear","",rows2.first().revision));h.await{it.second.size==1&&it.second.first().id=="clip_clear"}
        }finally{h.model.close()}
    }
    @Test fun fifteenTranslationDebouncesPreviewsCommitsAndUndoRestoresSource(){
        val h=Harness(pro="{\"translation\":true}");try{
            h.model.input("你");h.model.input("好");val preview=h.awaitStudio{it.preview=="hello"};assertEquals("你好",preview.raw);assertEquals(0,h.editor.writes)
            h.model.commitTranslation();h.await{h.editor.writes==1 && it.first.isEmpty()};assertEquals("hello",h.editor.text)
            // The pre-commit preview also contains 你好. Require the undo write, not a queued preview.
            h.model.backspace();h.await{h.editor.writes==2 && it.first=="你好"};assertEquals("",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun fifteenTranslationFailureAndCancelNeverLoseSource(){
        val h=Harness(pro="{\"translation\":true}");try{
            h.model.input("unknown");h.model.space();h.model.input("source");h.model.input("!");val failed=h.awaitStudio{it.status.contains("翻译不可用")};assertEquals("unknown source!",failed.raw);assertEquals(0,h.editor.writes)
            h.model.clearDraft();h.await{it.first.isEmpty()};h.model.input("你好");h.awaitStudio{it.preview=="hello"}
            h.model.cancelTranslation();h.awaitStudio{it.status.startsWith("已取消")};h.model.commitTranslation();h.model.input("x");h.await{it.first=="你好x"};assertEquals(0,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun fifteenCloudLateReplyAfterFocusChangeCannotWrite(){
        val gate=CompletableFuture<String>();val entered=LinkedBlockingQueue<Boolean>()
        val h=Harness(pro="{\"translation\":true,\"translation_cloud\":true}",cloud={handle,frame->
            val reply=JSONObject(OpenLessNative.nativeImeActorLiveCall("dispatch",handle,frame));assertTrue(reply.optBoolean("ok"));assertTrue(reply.getString("response").contains("translation_work"));entered.offer(true);gate.get(3,TimeUnit.SECONDS)
        });try{
            h.model.input("你好");assertNotNull(entered.poll(3,TimeUnit.SECONDS));h.editor.editor="20";h.editor.version++;h.model.observeExternalChange();h.await{it.first.isEmpty()};gate.complete("{\"ok\":true,\"value\":\"late\"}")
            h.model.input("x");h.await{it.first=="x"};assertEquals(0,h.editor.writes);assertEquals("",h.editor.text)
        }finally{gate.complete("{\"ok\":false}");h.model.close()}
    }
    @Test fun fifteenCancelInFlightDoesNotRestartOrCommit(){
        val gate=CompletableFuture<String>();val entered=LinkedBlockingQueue<Boolean>();val calls=java.util.concurrent.atomic.AtomicInteger()
        val h=Harness(pro="{\"translation\":true,\"translation_cloud\":true}",cloud={handle,frame->
            val reply=JSONObject(OpenLessNative.nativeImeActorLiveCall("dispatch",handle,frame));assertTrue(reply.getString("response").contains("translation_work"));calls.incrementAndGet();entered.offer(true);gate.get(3,TimeUnit.SECONDS)
        });try{
            h.model.input("你好");assertNotNull(entered.poll(3,TimeUnit.SECONDS));h.model.cancelTranslation();h.awaitStudio{it.status.startsWith("已取消")};gate.complete("{\"ok\":true,\"value\":\"hello\"}")
            Thread.sleep(650);h.model.commitTranslation();h.model.moveCursor(1);h.await{it.first=="你好"};assertEquals(1,calls.get());assertEquals(0,h.editor.writes)
        }finally{gate.complete("{\"ok\":false}");h.model.close()}
    }
    @Test fun fifteenHandwritingMultistrokeClearCommitAndUndo(){
        val h=Harness(pro="{\"handwriting\":true}");try{
            val first=listOf(0.2f to 0.3f,0.8f to 0.3f);val second=listOf(0.1f to 0.7f,0.9f to 0.7f)
            h.model.recognizeInk(listOf(first));h.await{it.second.any{r->r.text=="一"}}
            h.model.recognizeInk(listOf(first,second));val row=h.await{it.second.any{r->r.text=="二"}}.second.first{it.text=="二"}
            h.model.choose(row);h.await{h.editor.writes==1};assertEquals("二",h.editor.text)
            h.model.backspace();h.await{it.first=="二"};assertEquals("",h.editor.text);h.awaitStudio{it.ink.size==2}
            h.model.recognizeInk(emptyList());h.await{it.first.isEmpty()};assertEquals(2,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun twentyOneDoodleEmojiCommitsThroughRealJniAndUndoRestoresInk(){
        val h=Harness(pro="{\"handwriting\":true}")
        try {
            val star=listOf(.5f to 0f,.8f to 1f,0f to .38f,1f to .38f,.2f to 1f,.5f to 0f)
            h.model.recognizeInk(listOf(star))
            val row=h.await{it.second.any{r->r.text=="⭐"&&r.id!="0"}}.second.first{it.text=="⭐"&&it.id!="0"}
            assertEquals(0,h.editor.writes);h.model.choose(row);h.await{h.editor.writes==1};assertEquals("⭐",h.editor.text)
            h.model.backspace();h.await{h.editor.writes==2};assertEquals("",h.editor.text);h.awaitStudio{it.ink.size==1}
        }finally{h.model.close()}
    }
    @Test fun closingTranslationRestoresCandidateSpaceWithoutPersistingMode() {
        val h=Harness(pro="{\"translation\":true}")
        try {
            h.model.input("nihao");h.await{it.first=="nihao" && it.second.any{r->r.text=="你好"}}
            h.model.leaveTool(false)
            assertFalse(h.model.translationEnabled)
            h.model.space();h.await{h.editor.writes==1}
            assertEquals("你好",h.editor.text)
        } finally { h.model.close() }
    }
    @Test fun moreThanThirtyTwoQueuedKeystrokesAreNotDropped() {
        val h=Harness(english=true)
        try {
            repeat(96){h.model.input("a")}
            h.await{it.first=="a".repeat(96)}
            assertEquals(0,h.editor.writes)
        } finally { h.model.close() }
    }
    @Test fun lostEditorCapabilityExportsDraftThenExitsWithoutWriting() {
        val saved=LinkedBlockingQueue<String>();val exit=java.util.concurrent.CountDownLatch(1)
        val editor=FakeEditor();val h=Harness(editor,onExit={exit.countDown()},preserve={text,_->saved.offer(text)})
        try {
            h.model.input("nihao");h.await{it.first=="nihao"}
            editor.supported=false;h.model.space()
            assertTrue(exit.await(5,TimeUnit.SECONDS));assertEquals("nihao",saved.poll(1,TimeUnit.SECONDS))
            assertEquals(0,editor.writes);assertFalse(h.model.blocked)
        } finally { h.model.close() }
    }
    @Test fun captureRevokedAfterCloseDoesNotExportOrAnnounceAnExit() {
        val callbacks = LinkedBlockingQueue<String>()
        val h = Harness(onExit = { callbacks.offer("exit") }, preserve = { _, _ -> callbacks.offer("preserve") })
        val gate = CompletableFuture<ImeLiveSnapshot?>()
        try {
            h.model.input("nihao")
            h.settledView { it.first == "nihao" }
            h.editor.captureGate = gate
            h.model.space()
            val worker = h.editor.captureStarted.get(5, TimeUnit.SECONDS)
            val drained = h.model.close()
            gate.complete(null)
            drained.get(5, TimeUnit.SECONDS)
            // Completion callbacks may still be running when get() returns.
            worker.join(5000)
            assertFalse(worker.isAlive)
            assertTrue(callbacks.isEmpty())
            assertEquals(0, h.editor.writes)
            assertFalse(h.model.blocked)
        } finally { gate.complete(null); h.model.close() }
    }
    @Test fun rendererReplayPreservesDraftCandidateRevisionAndStudioWithoutInputOrWrite() {
        val h=Harness(pro="{\"t9\":true}")
        try {
            h.model.input("nihao")
            val previous=h.settledView{it.first=="nihao" && it.second.any{r->r.text=="你好"}}
            h.views.clear();h.model.repaint()
            val replay=h.await{it.first=="nihao" && it.second.any{r->r.text=="你好"}}
            assertEquals(previous,replay);assertEquals(0,h.editor.writes)
            h.model.choose(replay.second.first{it.text=="你好"});h.await{h.editor.writes==1}
            assertEquals("你好",h.editor.text)
        } finally {h.model.close()}
    }
    @Test fun rendererReplayIncludesTranslationAndAiStudioStateWithoutAnotherBusinessEvent() {
        val h=Harness(pro="{\"translation\":true,\"ai_panel\":true}")
        try {
            h.model.input("nihao");h.settledView{it.first=="nihao"}
            h.studioViews.clear();h.model.repaint()
            val state=h.awaitStudio{it.raw=="nihao"}
            h.studioViews.clear();h.model.repaint()
            assertEquals(state,h.awaitStudio{it.raw=="nihao"});assertEquals(0,h.editor.writes)
        } finally {h.model.close()}
    }
    @Test fun quarantinedRendererReplaysActualErrorRatherThanReadyStatus() {
        val h=Harness(FakeEditor().apply{unknown=true})
        try {
            h.model.insertLiteral("once");h.await{h.model.blocked}
            h.views.clear();h.hints.clear();h.model.repaint()
            val replay=h.await{it.second.isEmpty()}
            val hint=h.hints.poll(2,TimeUnit.SECONDS).orEmpty()
            assertTrue(hint,hint.contains("未知") || hint.contains("无法确认"))
            assertTrue(replay.second.isEmpty());assertEquals(1,h.editor.writes)
        } finally {h.model.close()}
    }
    @Before fun load() {
        val library = System.getenv("IME_LIVE_JNI_LIBRARY")
        assumeTrue(!library.isNullOrEmpty())
        System.load(requireNotNull(library))
    }
    @Test fun receiptFaultsQuarantineOwnerBeforeStateAckOrRender() {
        for (unknown in listOf(true, false)) for (fault in listOf("state", "ack_throw", "ack_reject", "ack_empty")) {
            val owner = ImeWriterOwner()
            val h = Harness(FakeEditor().apply { this.unknown = unknown }, owner=owner, fault=fault)
            try {
                h.model.insertLiteral("once")
                h.await { h.model.blocked }
                assertTrue(owner.blocked)
                h.model.insertLiteral("twice"); h.model.backspace()
                assertEquals(1, h.editor.writes)
                assertFalse(h.model.handoffIdle())
            } finally { h.model.close().get(5, TimeUnit.SECONDS) }
        }
    }
    @Test fun closingAndLateUnknownBarEveryWriterUntilExplicitNewEditor() {
        val owner = ImeWriterOwner()
        val editor = FakeEditor().apply { unknown=true; receiptGate=CompletableFuture() }
        val h = Harness(editor, owner=owner)
        h.model.insertLiteral("once")
        assertTrue(editor.receiptReady.poll(3,TimeUnit.SECONDS) == true)
        val retired = owner.retire(h.model)
        // The common owner admission gate covers actor, legacy, and voice, even
        // after the old renderer is detached. A new attachment cannot clear closing.
        repeat(3) { assertTrue(owner.blocked) }
        owner.newEditor(); assertTrue(owner.blocked)
        editor.receiptGate!!.complete(Unit)
        retired.get(5,TimeUnit.SECONDS)
        assertTrue(h.model.blocked); assertTrue(owner.blocked)
        owner.newEditor(); assertFalse(owner.blocked)
    }
    @Test fun timedOutReceiptKeepsOwnerBarredAfterNativeDrainUntilLateCompletion() {
        val owner = ImeWriterOwner()
        val editor = FakeEditor().apply { unknown=true; receiptGate=CompletableFuture() }
        val h = Harness(editor, owner=owner)
        h.model.insertLiteral("once")
        assertTrue(editor.receiptReady.poll(3,TimeUnit.SECONDS) == true)
        h.await { h.model.blocked } // receipt timeout is never treated as cancellation
        owner.retire(h.model).get(5,TimeUnit.SECONDS)
        owner.newEditor(); assertTrue(owner.blocked) // outstanding execution survives destroy
        editor.receiptGate!!.complete(Unit)
        assertTrue(owner.blocked); assertTrue(h.model.blocked)
        owner.newEditor(); assertFalse(owner.blocked)
    }
    internal class FakeEditor : ImeLivePort {
        private var translation: String? = null
        override fun previewTranslation(text: String): CompletableFuture<Boolean> {
            translation = text
            return CompletableFuture.completedFuture(true)
        }
        override fun clearTranslation(): CompletableFuture<Unit> {
            translation = null
            return CompletableFuture.completedFuture(Unit)
        }
        override fun finishTranslation(): CompletableFuture<Boolean> {
            val preview = translation ?: return CompletableFuture.completedFuture(false)
            text = text.substring(0, caret) + preview + text.substring(caret)
            caret += preview.length; version++; writes++; translation = null
            return CompletableFuture.completedFuture(true)
        }
        var text = ""; var caret = 0; var selectionEnd: Int? = null; var version = 1L; var editor = "10"
        var writes = 0; var deletes = 0; var unknown = false
        var applyLegacyDelete = false
        @Volatile var supported=true
        var gate: CompletableFuture<Unit>? = null
        var receiptGate: CompletableFuture<Unit>? = null
        val entered = LinkedBlockingQueue<Boolean>()
        val receiptReady = LinkedBlockingQueue<Boolean>()
        private fun snapshot(): ImeLiveSnapshot = ImeLiveSnapshot(JSONObject()
            .put("editor",editor).put("document_revision",version.toString()).put("selection",JSONObject().put("start",caret).put("end",selectionEnd ?: caret))
            .put("field","normal").put("verified",true).put("composing_region",false).put("document",text),text.substring(0,text.offsetByCodePoints(0,caret)),text.substring(text.offsetByCodePoints(0,selectionEnd ?: caret)))
        @Volatile var captureGate: CompletableFuture<ImeLiveSnapshot?>? = null
        val captureStarted = CompletableFuture<Thread>()
        override fun capture() = captureGate?.also { captureStarted.complete(Thread.currentThread()) }
            ?: CompletableFuture.completedFuture<ImeLiveSnapshot?>(if(supported)snapshot() else null)
        override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot)->Boolean): CompletableFuture<ImeLiveReceipt> {
            entered.offer(true)
            return (gate ?: CompletableFuture.completedFuture(Unit)).thenApply {
                val before = snapshot(); val range=grant.getJSONObject("replace")
                val start=range.getInt("start");val end=range.getInt("end")
                if(!claim(before)) ImeLiveReceipt("not_applied",before,"")
                else {
                    val a=text.offsetByCodePoints(0,start);val b=text.offsetByCodePoints(0,end)
                    val replaced=text.substring(a,b);val value=grant.getString("text")
                    if(grant.getString("kind")!="cursor")text=text.substring(0,a)+value+text.substring(b)
                    caret=grant.optJSONObject("selection_after")?.getInt("start")?:start+value.codePointCount(0,value.length)
                    selectionEnd=grant.optJSONObject("selection_after")?.getInt("end")?.takeIf{it!=caret};version++;writes++
                    ImeLiveReceipt(if(unknown)"outcome_unknown" else "applied",snapshot(),replaced)
                }
            }.thenCompose { receipt -> receiptReady.offer(true); (receiptGate ?: CompletableFuture.completedFuture(Unit)).thenApply { receipt } }
        }
        override fun legacyBackspace():CompletableFuture<Unit>{
            deletes++
            if (applyLegacyDelete && caret > 0) {
                val end = text.offsetByCodePoints(0, caret)
                val start = text.offsetByCodePoints(end, -1)
                text = text.removeRange(start, end); caret--; version++
            }
            return CompletableFuture.completedFuture(Unit)
        }
    }
    internal class Harness(val editor:FakeEditor=FakeEditor(), english:Boolean=false, pro:String="{}",cloud:((String,String)->String)?=null, calibration:Boolean=false,ai:((String,String)->String)?=null,history:()->org.json.JSONArray={org.json.JSONArray()},personalization:Boolean=true, owner:ImeWriterOwner=ImeWriterOwner(), fault:String="", decodeGate:CompletableFuture<List<String>>?=null,onExit:()->Unit={},preserve:(String,String)->Unit={_,_->},predictions:Boolean=true,
        partial: (String) -> Map<String, String> = { emptyMap() },
        hostScene: String? = null, pinyinRecall: ((String) -> List<String>)? = null, nativePack: ByteArray? = null,
        nativeDir: String? = null,
        afterNativeQuery: (String) -> Unit = {}, contextRank: (List<String>) -> List<String> = { it },
        published: CompletableFuture<List<String>>? = null, allowContext: Boolean = false, idiomLexiconMode: Boolean = false,
        toolDecoder: ImeLiveDecoder? = null, pageFixture: ((Int) -> CompletableFuture<ImeDecodedPage>)? = null) {
        val scenes = java.util.Collections.synchronizedList(mutableListOf<String>())
        val studioViews=LinkedBlockingQueue<ImeStudioState>()
        fun awaitStudio(predicate:(ImeStudioState)->Boolean):ImeStudioState{var last:ImeStudioState?=null;val until=System.nanoTime()+TimeUnit.SECONDS.toNanos(5);while(System.nanoTime()<until){val state=studioViews.poll(100,TimeUnit.MILLISECONDS)?:continue;last=state;if(predicate(state))return state};error("studio timeout; last=$last")}
        val views=LinkedBlockingQueue<Pair<String,List<ImeLiveRow>>>()
        val hints=LinkedBlockingQueue<String>()
        val decoded=java.util.Collections.synchronizedList(mutableListOf<String>())
        val pairs = java.util.Collections.synchronizedList(mutableListOf<Pair<String, String>>())
        val calibrated=java.util.Collections.synchronizedList(mutableListOf<String>())
        val acceptedCalibration=java.util.concurrent.atomic.AtomicInteger()
        val spatialSamples=java.util.Collections.synchronizedList(mutableListOf<String>())
        val model=ImeLiveSession({op,handle,payload ->
            if (fault == "legacy16") {
                if (op == "capabilities") return@ImeLiveSession "{\"ok\":true,\"protocol\":1}"
                if (op == "dispatch") {
                    val command = JSONObject(payload).getJSONObject("command")
                    if (command.optString("command") == "publish_pro") {
                        check(!command.has("android_full") && !command.has("prefix"))
                        val results = command.getJSONArray("results")
                        for (i in 0 until results.length()) check(results.getJSONArray(i).length() <= 16)
                    }
                }
            }
            if (editor.writes > 0) {
                if (fault=="state" && op=="state") { if(editor.unknown)assertTrue(owner.blocked); error("injected state failure") }
                if (op in listOf("dispatch","dispatch_revoked") && JSONObject(payload).getJSONObject("command").optString("command")=="ack_host_write") {
                    if(editor.unknown)assertTrue(owner.blocked)
                    if(fault=="ack_throw")error("injected ack failure")
                    if(fault=="ack_empty")return@ImeLiveSession "{\"ok\":true,\"response\":\"{\\\"events\\\":[]}\"}"
                    if(fault=="ack_reject")return@ImeLiveSession JSONObject().put("ok",true).put("response",JSONObject().put("events",org.json.JSONArray().put(JSONObject().put("event","rejected"))).toString()).toString()
                }
            }
            if(op=="dispatch") {
                val body=JSONObject(payload).getJSONObject("command")
                if (fault == "duplicatePage" && body.optString("command") == "candidate_page") {
                    val page = body.getInt("page")
                    val row = JSONObject().put("id", "stub$page").put("text", if (page == 1) "候选1" else "后续候选")
                    val event = JSONObject().put("event", "candidate_page").put("page", page).put("pages", 3)
                        .put("revision", body.getString("revision")).put("candidates", org.json.JSONArray().put(row))
                    val response = JSONObject().put("events", org.json.JSONArray().put(event))
                    return@ImeLiveSession JSONObject().put("ok", true).put("response", response.toString()).toString()
                }
                if (published != null && body.optString("command") == "publish_pro") {
                    val rows = body.getJSONArray("results").getJSONArray(0)
                    published.complete(List(rows.length()) { rows.getString(it) })
                }
                if(body.optString("command")=="native_glide_decode") assertFalse(body.has("dictionary"))
                if(body.optString("command")=="predict_next") assertTrue((body.optJSONArray("dictionary")?.length()?:0)<=16)
                if(body.optString("command")=="calibrate_touch") calibrated.add(body.getString("intended_key"))
                if(body.optString("command")=="spatial_decode") spatialSamples.add(body.getJSONObject("point").toString())
                if(body.optString("command")=="configure_scene") scenes.add(body.getString("scene"))
            }
            OpenLessNative.nativeImeActorLiveCall(op,handle,payload).also { reply ->
                if (op == "dispatch" && payload.contains("query_native_candidates")) afterNativeQuery(reply)
                if (op == "dispatch" && payload.contains("calibrate_touch") && reply.contains("touch_calibrated")) acceptedCalibration.incrementAndGet()
            }
        },editor,toolDecoder ?: object:ImeLiveDecoder{
            override val predictionsEnabled = predictions
            override fun recordPair(previous: String, word: String) { pairs.add(previous to word) }
            override val fullPinyinRecall = pinyinRecall != null || nativePack != null || nativeDir != null || idiomLexiconMode
            override fun decodePage(raw: String, offset: Int, single: Boolean) =
                pageFixture?.invoke(offset) ?: super.decodePage(raw, offset, single)
            override fun rankContext(context: String, rows: List<String>) = contextRank(rows)
            override fun partialChoices(raw: String) = partial(raw)
            // Deterministic native predictor fixture, NOT a production dictionary.
            override fun predict(before:String)=CompletableFuture.completedFuture(if (!predictions) emptyList() else when(before){"你好"->listOf("世界");"hello "->listOf("world");else->emptyList()})
            override fun decode(raw:String):CompletableFuture<List<String>> {decoded.add(raw);if (idiomLexiconMode) return idiomDecode(raw);pinyinRecall?.let { return CompletableFuture.completedFuture(it(raw)) };return decodeGate?:CompletableFuture.completedFuture(if(!english&&raw in listOf("nihao","ni'hao"))listOf("你好")else if(raw=="zong")listOf("总")else if(raw=="zhong")listOf("中")else if(raw=="hanyu")listOf("汉语")else if(raw=="ning")listOf("宁")else if(raw=="wqiy")listOf("你")else if(raw=="zhang")listOf("张","张三")else if(!english&&raw=="hello")listOf("喝咯")else if(raw=="page")(1..12).map{"候选$it"}else emptyList())}
            // Non-primary lanes must not consult the idiom table (same gating the
            // production decoder applies): no hits here, ever.
            override fun wholeChoices(raw: String, rows: List<String>): Set<String> =
                if (idiomLexiconMode) ensureProductionDecoder().wholeChoices(raw, rows) + idiomLexiconRows(raw) else super.wholeChoices(raw, rows)
            override fun decodeVariant(raw:String):CompletableFuture<List<String>> = if (idiomLexiconMode) CompletableFuture.completedFuture(emptyList()) else decode(raw)
            override fun decodeGlide(raw:String):CompletableFuture<List<String>> = if (idiomLexiconMode) CompletableFuture.completedFuture(emptyList()) else decode(raw)
            override fun localT9Words(digits:String):List<String> = when(digits){"64426"->listOf("你好");"64"->listOf("你");else->emptyList()}
        },{raw,rows,hint->hints.offer(hint);views.offer(Pair(raw,rows))},onExit,contextEnabled=allowContext,hostScene=hostScene,learning=personalization,calibration=calibration,english=english,proConfig=pro,studio={studioViews.offer(it)},cloudTranslate=cloud,cloudAi=ai,clipboardHistory=history,writerOwner=owner,preserveDraft=preserve,requireNativeFullPinyin=nativePack != null || nativeDir != null)
        private val lexicon = java.nio.file.Files.createTempDirectory("ime-live-lexicon").toFile().apply {
            nativePack?.let { base ->
                val manifest = JSONObject()
                for ((name, bytes) in mapOf("base" to base, "characters" to singleRowPack("ni", "你"),
                    "english" to singleRowPack("hello", "hello", 1))) {
                    resolve("$name.olx").writeBytes(bytes)
                    val digest = java.security.MessageDigest.getInstance("SHA-256").digest(bytes)
                    manifest.put(name, JSONObject().put("output_sha256", digest.joinToString("") { "%02x".format(it) }))
                }
                if (fault == "native_digest") manifest.getJSONObject("base").put("output_sha256", "00".repeat(32))
                resolve("native-olx-sources.json").writeText(manifest.toString())
            }
            resolve("zh.tsv").writeText("nihao\t你好\t100\nzhongguo\t中国\t90\njisuanji\t计算机\t80\nshurufa\t输入法\t70\ngongzuo\t工作\t60\n")
            resolve("en.tsv").writeText("hello\t100\ncomputer\t90\nkeyboard\t80\ntomorrow\t70\nmeeting\t60\n" +
                if (pinyinRecall != null) "help\t99\nhel\t98\n" else "")
        }
        init {
            val config = JSONObject().put("dataset", "100").put("replica", "auto").put("asset_dir", lexicon.absolutePath)
            if (nativePack != null) config.put("native_asset_dir", lexicon.absolutePath)
            if (nativeDir != null) config.put("native_asset_dir", nativeDir)
            model.start(config.toString())
            awaitView(if (nativeDir == null) 5 else 60) { it.first == "" }
            lexicon.deleteRecursively()
        }
        // Real-assets chain: the production Rime decoder (real JVM asset files +
        // production IdiomLexicon) feeds candidates; publication, authorization
        // and the host write still go through the real JNI actor and the FakeEditor
        // port below. Nothing fabricates a commit: rows render, the user chooses,
        // and the actor's single grant performs exactly one editor write.
        internal var productionExecutor: java.util.concurrent.ExecutorService? = null
        internal var productionDecoder: ImeLiveRimeDecoder? = null
        internal val idiomLexicon by lazy {
            IdiomLexicon.Lexicon(openShard = { c -> fileOpener(checkNotNull(checkNotNull(findBundledShardsDir()).parentFile))(c) })
        }
        internal fun ensureProductionDecoder(): ImeLiveRimeDecoder {
            productionDecoder?.let { return it }
            val executor = java.util.concurrent.Executors.newSingleThreadExecutor { t ->
                Thread(t, "ime-live-idiom").apply { isDaemon = true }
            }
            productionExecutor = executor
            return ImeLiveRimeDecoder(RuntimeEnvironment.getApplication(),
                generation = { 1L }, executor = executor).also { productionDecoder = it }
        }
        internal fun idiomDecode(raw: String): CompletableFuture<List<String>> {
            // Real production decoder only (real JNI Rime + production
            // IdiomLexicon merge). Missing Rime is surfaced by the dedicated
            // idiom-session class's assumption, never masked as success here.
            return ensureProductionDecoder().decode(raw)
        }
        internal fun idiomLexiconRows(raw: String): List<String> {
            val hits = if (raw.length >= IdiomLexicon.MIN_CODE_LETTERS && raw.all { it in 'a'..'z' })
                idiomLexicon.lookup(raw) else emptyList()
            return IdiomLexicon.mergeWithOrdinaryHead(raw, hits, emptyList())
        }
        internal fun closeProduction() {
            productionDecoder?.let { runCatching { it.close() } }
            productionDecoder = null
            productionExecutor?.shutdownNow()
            productionExecutor = null
        }
        /** Test-only helpers, moved out of production [IdiomLexicon]: bundled
         * shards directory probing and its file opener. Kept in the harness so
         * ordinary (non-idiom) cases never trigger a lexicon read. */
        internal fun findBundledShardsDir(start: java.io.File = java.io.File(System.getProperty("user.dir") ?: ".")): java.io.File? {
            var dir: java.io.File? = start.absoluteFile
            repeat(12) {
                val d = dir ?: return null
                val hit = sequenceOf(d.resolve("assets/lexicon/idiom/shards"), d.resolve("control/assets/lexicon/idiom/shards")).firstOrNull { it.isDirectory }
                if (hit != null) return hit
                dir = d.parentFile
            }
            return null
        }
        internal fun fileOpener(root: java.io.File): (Char) -> java.io.InputStream? = { letter ->
            val f = root.resolve("shards/${letter.lowercaseChar()}.tsv")
            if (f.isFile) f.inputStream() else null
        }
        fun settledView(predicate:(Pair<String,List<ImeLiveRow>>)->Boolean):Pair<String,List<ImeLiveRow>> {
            // Fixture decoders complete synchronously, but publication is queued after
            // refresh_context. Two FIFO barriers drain both input and its publication;
            // do not click a deliberately stale pre-publication candidate revision.
            val field = ImeLiveSession::class.java.getDeclaredField("worker").apply { isAccessible = true }
            val worker = field.get(model) as java.util.concurrent.ExecutorService
            repeat(2) { worker.submit {}.get(5, TimeUnit.SECONDS) }
            views.clear(); model.repaint()
            return await(predicate)
        }
        fun await(predicate:(Pair<String,List<ImeLiveRow>>)->Boolean) = awaitView(5, predicate)
        private fun awaitView(timeoutSeconds: Long, predicate:(Pair<String,List<ImeLiveRow>>)->Boolean):Pair<String,List<ImeLiveRow>>{
            val until=System.nanoTime()+TimeUnit.SECONDS.toNanos(timeoutSeconds)
            var last: Pair<String,List<ImeLiveRow>>? = null
            while(System.nanoTime()<until){val value=views.poll(100,TimeUnit.MILLISECONDS)?:continue;last=value;if(predicate(value))return value}
            error("render timeout; last=$last; text=${editor.text}; writes=${editor.writes}; deletes=${editor.deletes}")
        }
    }
    @Test fun nextSpellingQueuesBehindDelayedReceiptWithoutASecondWriter() {
        val gate = CompletableFuture<Unit>()
        val owner = ImeWriterOwner()
        val h = Harness(editor = FakeEditor().apply { receiptGate = gate }, owner = owner)
        try {
            h.model.input("nihao")
            val row = h.settledView { it.second.any { r -> r.text == "你好" } }.second.first { it.text == "你好" }
            h.model.choose(row)
            assertEquals(true, h.editor.receiptReady.poll(1, TimeUnit.SECONDS))
            assertTrue(owner.blocked)
            assertTrue(owner.canQueueTyping())
            h.model.input("zh")
            h.model.input("ong")
            gate.complete(Unit)
            h.settledView { it.first == "zhong" && it.second.any { r -> r.text == "中" } }
            assertEquals(1, h.editor.writes)
            assertFalse(owner.blocked)
        } finally { gate.complete(Unit); h.model.close() }
    }

    @Test fun missingMonitorChangeRequiresFreshCandidateBeforeWriting() {
        val h = Harness()
        try {
            h.model.input("nihao")
            val old = h.settledView { it.second.any { r -> r.text == "你好" } }.second.first { it.text == "你好" }
            h.editor.version++; h.editor.text = "a"; h.editor.caret = 1
            h.model.choose(old)
            val fresh = h.settledView { it.second.any { r -> r.text == "你好" && r.revision != old.revision } }
            assertEquals(0, h.editor.writes)
            h.model.choose(fresh.second.first { it.text == "你好" })
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("a你好", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun queuedSpaceConvertsLongSpellingWithoutWaitingForStrip() {
        val source = "mingtianzaoshangchumenqianqingjidebayangtaishangdeyifushouqilai"
        val sentence = "明天早上出门前请记得把阳台上的衣服收起来"
        val h = Harness(pinyinRecall = { if (it == source) listOf(sentence) else emptyList() })
        try {
            source.forEach { h.model.input(it.toString()) }
            h.model.space()
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals(sentence, h.editor.text)
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun mixedSpacePreservesLatinIslandAndCommitsOnce() {
        val h = Harness(pinyinRecall = { when(it) {
            "woxuyaoyige" -> listOf("我需要一个")
            "mima" -> listOf("密码")
            else -> emptyList()
        } })
        try {
            h.model.input("woxuyaoyigeWiFimima"); h.model.space()
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("我需要一个WiFi密码", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun sceneIsNegotiatedAndTouchesAreBounded() {
        val h = Harness(calibration = true, hostScene = "chat")
        try {
            h.model.input("q"); h.model.touch("q", Float.NaN, .2f); h.model.touch("q", -.1f, .2f)
            h.model.touch("q", .05f, .17f); h.model.input("w")
            h.await { it.first == "qw" }
            // The pinned full-pinyin host predates scene v1 and rejects unknown commands.
            val caps = JSONObject(OpenLessNative.nativeImeActorLiveCall("capabilities", "", ""))
            assertEquals(if (caps.optInt("scene_policy_version") == 1) listOf("chat") else emptyList(), h.scenes)
            assertEquals(1, h.spatialSamples.size)
        } finally { h.model.close() }
        val off = Harness(personalization = false, hostScene = "chat")
        try { assertTrue(off.scenes.isEmpty()) } finally { off.model.close() }
    }

    @Test fun fullPinyinInitialPhraseIsPublishedAndCommitted() {
        val h = Harness(pinyinRecall = { if (it == "hspg") listOf("红烧排骨") else emptyList() })
        try {
            h.model.input("hspg")
            val row = h.settledView { it.first == "hspg" && it.second.isNotEmpty() }.second.first()
            assertEquals("红烧排骨", row.text)
            h.model.choose(row)
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("红烧排骨", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun mixedStripKeepsEnglishCompletionsWhileEnterCommitsRaw() {
        val h = Harness(pinyinRecall = { if (it == "hel") listOf("HEL", "hel", "合理") else emptyList() })
        try {
            h.model.input("hel")
            val rows = h.settledView { it.first == "hel" && it.second.any { row -> row.text == "help" } }.second
            assertTrue(rows.any { it.text == "hello" })
            assertTrue(rows.any { it.text == "合理" })
            assertFalse(rows.any { it.text.equals("hel", ignoreCase = true) })
            h.model.commitRaw()
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("hel", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun c2CorrectionsConsumeOriginalSpellingExactlyOnce() {
        for ((source, expected) in mapOf("nihaoo" to "你好", "xieixe" to "谢谢", "nuhao" to "你好")) {
            val h = Harness(partial = { if (it == "nihaoo") mapOf("你好" to "o") else emptyMap() }, pinyinRecall = { when (it) {
                "nihao" -> listOf("你好")
                "xiexie" -> listOf("谢谢")
                source -> listOf("你")
                else -> emptyList()
            } })
            try {
                h.model.input(source)
                val menu = h.await { it.first == source && it.second.any { row -> row.text == expected } }
                assertEquals(0, h.editor.writes)
                h.model.setDraftCursor(3)
                h.model.choose(menu.second.single { it.text == expected })
                h.await { it.first.isEmpty() && h.editor.text == expected }
                assertEquals(-1, h.model.draftCursor)
                assertEquals(1, h.editor.writes)
            } finally { h.model.close() }
        }
    }

    @Test fun c2DeleteRequeriesRawAndConvertedDraftAndBoundaryKeepsTailLocal() {
        val h = Harness(pinyinRecall = { when (it) {
            "nihaox" -> listOf("你好些")
            "nihao" -> listOf("你好")
            "ni" -> listOf("你", "泥", "你好")
            "hao" -> listOf("好")
            "ha" -> listOf("哈")
            else -> emptyList()
        } })
        try {
            fun menu(draft: String, word: String) = h.await { it.first == draft && it.second.any { r -> r.text == word } }.second
            h.model.input("nihaox")
            menu("nihaox", "你好些")
            h.model.backspace()
            menu("nihao", "你好")
            h.model.filterBoundary("nihao", "ni")
            val filtered = menu("nihao", "泥")
            assertEquals(listOf("你", "泥"), filtered.map { it.text })
            h.model.choose(filtered.first())
            menu("你hao", "好")
            h.model.backspace()
            menu("你ha", "哈")
            assertEquals(0, h.editor.writes)
            repeat(3) { h.model.backspace() }
            h.await { it.first.isEmpty() }
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun deepPhrasePagesAppendFirstSyllableAndSelectionKeepsTail() {
        // Use script-stable labels: the actor normalizes traditional characters.
        val digits = "零一二三四五六七八九"
        val words = List(167) { "我${digits[it / 100]}${digits[it / 10 % 10]}${digits[it % 10]}" }
        val chars = List(180) { ('一' + it).toString() } + "卧"
        val h = Harness(pinyinRecall = { when (it) {
            "woxiangquwan" -> words
            "wo" -> chars
            "xiangquwan" -> listOf("想去玩")
            else -> emptyList()
        } })
        try {
            h.model.input("woxiangquwan")
            var rows = h.settledView { it.second.any { r -> r.text == words.first() } }.second
            while (rows.none { it.text == "卧" }) {
                val old = rows
                checkNotNull(h.model.nextPageLoader())()
                rows = h.await { it.second.size > old.size }.second
                assertEquals(old, rows.take(old.size))
            }
            assertEquals(words.toSet(), rows.dropLast(chars.size).map { it.text }.toSet())
            assertEquals(chars, rows.takeLast(chars.size).map { it.text })
            assertNull(h.model.nextPageLoader())
            h.model.choose(rows.last())
            val rest = h.await { it.first == "卧xiangquwan" && it.second.any { r -> r.text == "想去玩" } }
            assertEquals(0, h.editor.writes)
            h.model.choose(rest.second.first { it.text == "想去玩" })
            h.await { h.editor.text == "卧想去玩" && it.first.isEmpty() }
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun forcedInitialAndVowelCannotCollapseOrConsumeFollowingDraft() {
        val h = Harness(pinyinRecall = { when (it) {
            "dehao" -> listOf("得好")
            "d'e" -> listOf("的", "大额", "大额卡")
            "hao" -> listOf("好")
            else -> emptyList()
        } })
        try {
            h.model.input("dehao")
            h.settledView { it.second.any { r -> r.text == "得好" } }
            h.model.filterBoundary("dehao", "d'e")
            val rows = h.await { it.second.any { r -> r.text == "大额" } }.second
            assertEquals(listOf("大额"), rows.map { it.text })
            h.model.choose(rows.single())
            h.await { it.first == "大额hao" && it.second.any { r -> r.text == "好" } }
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun missingLockedPhraseFallsBackOneUnitAtATimeWithoutUnlockingSuffix() = lockedPhrase(false)

    @Test fun spaceRespectsLockedSegmentsInsteadOfRequeryingOriginalSpelling() = lockedPhrase(true)

    @Test fun emptyLockedMenuDoesNotFallThroughToUnsplitSpaceConversion() {
        val h = Harness(pinyinRecall = { if (it == "dehao") listOf("得好") else emptyList() })
        try {
            h.model.input("dehao")
            h.settledView { it.second.any { r -> r.text == "得好" } }
            h.model.filterBoundary("dehao", "d")
            h.settledView { it.first == "dehao" && it.second.isEmpty() }
            h.model.space()
            val frame = h.settledView { true }
            assertEquals(0, h.editor.writes)
            assertEquals("dehao", frame.first)
            h.model.filterBoundary("dehao", null)
            h.settledView { it.second.any { r -> r.text == "得好" } }
            h.model.space()
            h.await { it.first.isEmpty() && h.editor.text == "得好" }
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }

    private fun lockedPhrase(space: Boolean) {
        val h = Harness(pinyinRecall = { when (it) {
            "dehao" -> listOf("得好")
            "d'e" -> listOf("的")
            "d" -> listOf("大", "大家")
            "ehao" -> listOf("噩耗")
            "e" -> listOf("额")
            "hao" -> listOf("好")
            else -> emptyList()
        } })
        try {
            h.model.input("dehao")
            h.settledView { it.second.any { r -> r.text == "得好" } }
            h.model.filterBoundary("dehao", "d'e")
            val first = h.await { it.second.any { r -> r.text == "大" } }.second.single()
            if (space) h.model.space() else h.model.choose(first)
            val second = h.await { it.first == "大ehao" && it.second.any { r -> r.text == "额" } }.second.single()
            if (space) h.model.space() else h.model.choose(second)
            val final = h.await { it.first == "大额hao" && it.second.any { r -> r.text == "好" } }
            assertEquals(0, h.editor.writes)
            if (space) h.model.space() else h.model.choose(final.second.first { it.text == "好" })
            h.await { h.editor.text == "大额好" && it.first.isEmpty() }
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun cumulativeRailSelectionConvertsOnlyConfirmedSyllables() {
        val h = Harness(pinyinRecall = { when (it) {
            "woxiangqu" -> listOf("我想去")
            "wo'xiang" -> listOf("我想")
            "qu" -> listOf("去")
            else -> emptyList()
        } })
        try {
            h.model.input("woxiangqu")
            h.settledView { it.second.any { r -> r.text == "我想去" } }
            h.model.filterBoundary("woxiangqu", "wo'xiang")
            val row = h.await { it.second.any { r -> r.text == "我想" } }.second.single()
            h.model.choose(row)
            h.await { it.first == "我想qu" && it.second.any { r -> r.text == "去" } }
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun singleCharacterFallbackConsumesOnlyItsPrefixAndDecodesRemainder() {
        val h = Harness(pinyinRecall = { when (it) {
            "ni" -> listOf("你", "泥", "你好")
            "vvv" -> listOf("尾巴")
            else -> emptyList()
        } })
        try {
            h.model.input("ni'vvv")
            val rows = h.settledView { it.first == "ni'vvv" && it.second.isNotEmpty() }.second
            assertEquals(listOf("你", "泥"), rows.map { it.text })
            h.model.choose(rows.first())
            val tail = h.await { it.first == "你vvv" && it.second.any { row -> row.text == "尾巴" } }
            assertEquals(0, h.editor.writes)
            h.model.choose(tail.second.first { it.text == "尾巴" })
            h.await { it.first.isEmpty() && h.editor.text == "你尾巴" }
            assertEquals("你尾巴", h.editor.text)
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun secondCandidateKeepsTailUntilOneVerifiedWrite() {
        val raw = "woxiangqubeijing"
        val h = Harness(partial = {
            if (it == raw) mapOf("我想" to "qubeijing", "我想去" to "beijing") else emptyMap()
        }, pinyinRecall = { when (it) {
            raw -> listOf("我想去北京", "我想去背景")
            "beijing" -> listOf("北京", "背景")
            else -> emptyList()
        } })
        try {
            h.model.input(raw)
            val rows = h.await { it.first == raw && it.second.any { row -> row.text == "我想去" } }.second
            assertEquals(listOf("我想去北京", "我想去", "我想"), rows.take(3).map { it.text })
            h.model.choose(rows[1])
            val tail = h.await { it.first == "我想去beijing" && it.second.any { row -> row.text == "北京" } }
            assertEquals(0, h.editor.writes)
            h.model.choose(tail.second.first { it.text == "北京" })
            h.await { it.first.isEmpty() && h.editor.text == "我想去北京" }
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun longSentenceSelectsSegmentsLocallyUntilOneVerifiedWrite() {
        val h = Harness(partial = { when (it) {
            "woxiangqubeijing" -> mapOf("我想" to "qubeijing")
            "qubeijing" -> mapOf("去" to "beijing")
            else -> emptyMap()
        } }, pinyinRecall = { when (it) {
            "woxiangqubeijing" -> listOf("我想去北京")
            "qubeijing" -> listOf("去北京")
            "beijing" -> listOf("北京", "背景")
            else -> emptyList()
        } })
        try {
            fun row(raw: String, label: String) = h.await { view ->
                view.first == raw && view.second.any { it.text == label }
            }.second.first { it.text == label }
            h.model.input("woxiangqubeijing")
            val first = row("woxiangqubeijing", "我想")
            h.model.choose(first)
            val second = row("我想qubeijing", "去")
            h.model.choose(first) // stale tap must not consume another segment
            h.model.choose(second)
            val last = row("我想去beijing", "北京")
            assertEquals(0, h.editor.writes)
            h.model.choose(last)
            h.await { it.first.isEmpty() && h.editor.text == "我想去北京" }
            assertEquals(1, h.editor.writes)
            assertFalse(h.model.blocked)
        } finally { h.model.close() }
    }

    @Test fun translationTrailingPeriodKeepsSegmentDraftWithoutHostWrite() {
        // Translation keeps '.' in the draft (no punctuationNow host write);
        // fullPinyinStrip's spelling regex permits one trailing period, so the
        // private session still offers the segmented choice on its tail.
        val h = Harness(pro = "{\"translation\":true}",
            partial = { if (it == "woxiangqubeijing.") mapOf("我想" to "qubeijing.") else emptyMap() },
            pinyinRecall = { when (it) { "woxiangqubeijing." -> listOf("我想去北京."); "qubeijing." -> listOf("去北京."); else -> emptyList() } })
        try {
            assertTrue(h.model.translationEnabled)
            "woxiangqubeijing.".forEach { h.model.input(it.toString()) }
            val menu = h.await { view ->
                view.first == "woxiangqubeijing." &&
                    view.second.any { it.id.startsWith("segment:") && it.text == "我想" }
            }
            assertTrue("whole row keeps the trailing period", menu.second.any { it.text == "我想去北京." })
            assertEquals(0, h.editor.writes)
            h.model.choose(menu.second.first { it.id.startsWith("segment:") && it.text == "我想" })
            val adopted = h.await { it.first == "我想qubeijing." && it.second.any { row -> row.text == "去北京." } }
            assertEquals("我想qubeijing.", adopted.first)
            assertEquals(0, h.editor.writes)
            assertEquals("", h.editor.text)
            h.model.choose(adopted.second.first { it.text == "去北京." })
            h.await { it.first.isEmpty() }
            assertEquals("我想去北京.", h.editor.text)
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }

    private fun aiProvider(handle:String,frame:String):String{
        val outer=JSONObject(OpenLessNative.nativeImeActorLiveCall("dispatch",handle,frame));val response=JSONObject(outer.getString("response"));val events=response.getJSONArray("events")
        val works=(0 until events.length()).map{events.getJSONObject(it)}.filter{it.optString("event")=="ai_work"}
        if(works.size!=1)System.err.println("AI fixture claim failed: $outer")
        val work=works.single()
        assertTrue(work.getJSONObject("request").getString("text").isNotEmpty());return "{\"ok\":true,\"value\":\"AI结果\"}"
    }
    @Test fun lateDecoderPublicationCannotOvertakeAiProviderAdmission(){
        val decode=CompletableFuture<List<String>>()
        val entered=java.util.concurrent.CountDownLatch(1)
        val release=CompletableFuture<Unit>()
        val h=Harness(pro="{\"ai_panel\":true}",decodeGate=decode,ai={handle,frame->
            entered.countDown();release.get(5,TimeUnit.SECONDS);aiProvider(handle,frame)
        })
        try {
            h.model.input("hello");h.await{it.first=="hello"}
            h.model.generateAi("polish");assertTrue(entered.await(5,TimeUnit.SECONDS))
            decode.complete(emptyList())
            h.views.clear();h.model.repaint();h.await{it.first=="hello"}
            release.complete(Unit)
            assertEquals("AI结果",h.awaitStudio{it.aiPreview=="AI结果"}.aiPreview)
            assertEquals(0,h.editor.writes)
        } finally {release.complete(Unit);h.model.close()}
    }
    @Test fun extensionSendPolishInvokesProviderAndCommitsExactlyOnce() {
        var calls=0
        val h=Harness(pro="{\"tool_editor\":true,\"ai_panel\":true}",ai={handle,frame->calls++;aiProvider(handle,frame)})
        try {
            h.model.editToolSource("待润色原文");h.awaitStudio { it.raw=="待润色原文" }
            h.model.sendToolPolish()
            h.await { h.editor.writes==1 }
            assertEquals(1,calls);assertEquals("AI结果",h.editor.text)
            assertFalse(h.model.blocked)
        } finally { h.model.close() }
    }
    @Test fun extensionSendTranslationWithoutPreviewGeneratesAndCommits() {
        val h=Harness(pro="{\"tool_editor\":true,\"translation\":true}")
        try {
            h.model.editToolSource("你好")
            h.model.sendToolTranslation()
            h.await { h.editor.writes==1 }
            assertEquals("hello",h.editor.text)
            assertFalse(h.model.blocked)
        } finally { h.model.close() }
    }
    @Test fun legacyProtocolDoesNotLoseCommonSpellingsWithMoreThanSixteenRows() {
        val h = Harness(fault = "legacy16", pinyinRecall = { (1..100).map { "候选$it" } })
        try {
            for (text in listOf("n", "i")) {
                h.model.input(text)
                val draft = if (text == "n") "n" else "ni"
                val rows = h.settledView { it.first == draft && it.second.any { row -> row.text == "候选1" } }.second
                if (text == "i") h.model.choose(rows.first { it.text == "候选1" })
            }
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("候选1", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun decoderLongTailSurvivesAssemblyAndPagingInOrder() {
        val values=(1..100).map { "候选$it" }
        val h=Harness(decodeGate=CompletableFuture.completedFuture(values))
        try {
            h.model.input("nihao")
            var all=h.settledView { it.second.any { r->r.text=="候选1" } }.second
            // First screen is capped at the decoder visible strip; the long tail must
            // still page in completely and in order (no truncation).
            assertTrue(all.none { it.text=="候选100" })
            repeat(30) {
                val load=h.model.nextPageLoader() ?: return@repeat
                val size=all.size
                load()
                all=h.await { it.second.size>size }.second
            }
            assertTrue(all.any { it.text=="候选100" })
            assertEquals(values,all.map { it.text }.filter { it.startsWith("候选") })
            h.model.choose(all.first { it.text=="候选100" })
            h.await { h.editor.writes==1 }
            h.model.backspace()
            h.await { h.editor.writes==2 && it.first=="nihao" }
            assertEquals("",h.editor.text)
        } finally { h.model.close() }
    }
    @Test fun extensionDraftEditingAndCandidateAdoptionNeverWriteHostBeforeSend() {
        val h=Harness(pro="{\"tool_editor\":true,\"ai_panel\":true}",ai=::aiProvider)
        try {
            h.model.backspace();h.model.input("nihao")
            val rows=h.settledView { it.first=="nihao" && it.second.any { r->r.text=="你好" } }.second
            h.model.choose(rows.first { it.text=="你好" })
            h.await { it.first=="你好" };assertEquals(0,h.editor.writes);assertEquals(0,h.editor.deletes)
            h.model.input("nihao")
            val appended=h.settledView { it.first=="你好nihao" && it.second.any { r->r.text=="你好" } }.second.first { it.text=="你好" }
            h.model.choose(appended);h.await { it.first=="你好你好" };assertEquals(0,h.editor.writes)
            h.model.editToolSource("新的草稿");h.await { it.first=="新的草稿" }
            h.model.generateAi("polish");h.awaitStudio { it.aiPreview=="AI结果" }
            assertEquals(0,h.editor.writes)
            h.model.applyAi(false);h.await { h.editor.writes==1 };assertEquals("AI结果",h.editor.text)
            h.model.backspace();h.model.input("新");h.await { it.first=="新" }
            assertEquals(1,h.editor.writes);assertEquals("AI结果",h.editor.text)
        } finally { h.model.close() }
    }
    @Test fun editedExtensionInvalidatesOldAiPreviewAndLiteralInputStaysInDraft() {
        val h=Harness(pro="{\"tool_editor\":true,\"ai_panel\":true}",ai=::aiProvider)
        try {
            h.model.editToolSource("草稿");h.await { it.first=="草稿" }
            h.model.generateAi("polish");h.awaitStudio { it.aiPreview=="AI结果" }
            h.model.editToolSource("修改后");h.await { it.first=="修改后" }
            h.model.applyAi(false);h.model.insertLiteral("。");h.await { it.first=="修改后。" }
            assertEquals(0,h.editor.writes)
            h.model.clearDraft();h.await { it.first.isEmpty() }
            h.model.backspace();h.model.clearField();h.model.moveCursor(1)
            h.model.previewDeleteGesture(2,true,false);h.model.deleteGesture(2,true)
            h.model.symbolInput("punctuation","！");h.await { it.first=="！" }
            h.model.input("x");h.await { it.first=="！x" }
            assertEquals(0,h.editor.deletes);assertEquals(0,h.editor.writes)
        } finally { h.model.close() }
    }
    @Test fun extensionNumericAndFormulaBackspaceAlwaysPublishesStudioAndClearsPreview() {
        for (feature in listOf("translation", "ai_panel")) {
            val h = Harness(pro="{\"tool_editor\":true,\"$feature\":true}")
            try {
                for (source in listOf("123", "12+3", "12+3=")) {
                    h.model.editToolSource(source); h.awaitStudio { it.raw == source }
                    h.studioViews.clear()
                    h.model.backspace()
                    val state = h.awaitStudio { it.raw == source.dropLast(1) }
                    assertNull(state.preview); assertEquals("", state.aiPreview)
                    assertEquals(0, h.editor.writes); assertEquals(0, h.editor.deletes)
                }
                h.model.editToolSource("1"); h.awaitStudio { it.raw == "1" }
                h.studioViews.clear(); h.model.backspace(); h.awaitStudio { it.raw.isEmpty() }
                assertEquals(0, h.editor.deletes)
            } finally { h.model.close() }
        }
    }
    @Test fun translationToolPreservesRemainingLockedUnitsWithoutWritingToEditor() = lockedToolDraft("")

    @Test fun translationToolLocksOnlySpellingAfterPunctuationAndDigits() = lockedToolDraft("订单42：")

    private fun lockedToolDraft(prefix: String) {
        val h = Harness(pro="{\"tool_editor\":true,\"translation\":true}", pinyinRecall = { when (it) {
            "dehao" -> listOf("得好")
            "d" -> listOf("大")
            "ehao" -> listOf("噩耗")
            "e" -> listOf("额")
            "hao" -> listOf("好")
            else -> emptyList()
        } })
        try {
            h.model.input(prefix + "dehao")
            h.settledView { it.second.any { row -> row.text == "得好" } }
            h.model.filterBoundary(prefix + "dehao", "d'e")
            h.model.choose(h.await { it.second.any { row -> row.text == "大" } }.second.single())
            val locked = h.await { it.first == prefix + "大ehao" && it.second.any { row -> row.text in listOf("额", "噩耗") } }
            assertEquals(listOf("额"), locked.second.map { it.text })
            h.model.choose(locked.second.single())
            h.model.choose(h.await { it.first == prefix + "大额hao" && it.second.any { row -> row.text == "好" } }.second.first { it.text == "好" })
            h.awaitStudio { it.raw == prefix + "大额好" }
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }

    @Test fun translationToolKeepsSelectedWordsAndDecodesOnlyThePendingTail() {
        val h = Harness(pro="{\"tool_editor\":true,\"translation\":true}",
            partial = { if (it == "nihao") mapOf("你" to "hao") else emptyMap() },
            pinyinRecall = { when (it) { "nihao" -> listOf("你好"); "hao" -> listOf("好"); "zhong" -> listOf("中"); else -> emptyList() } })
        try {
            fun candidate(source: String, label: String) = h.await { view ->
                view.first == source && view.second.any { it.id.startsWith("segment:") && it.text == label }
            }.second.first { it.text == label }
            h.model.input("nihao")
            val first = candidate("nihao", "你")
            assertEquals("ni hao", h.model.presentedSpelling)
            h.model.choose(first)
            val second = candidate("你hao", "好")
            assertEquals("hao", h.model.presentedSpelling)
            h.model.choose(second)
            "zhong".forEach { h.model.input(it.toString()) }
            val third = candidate("你好zhong", "中")
            assertEquals("zhong", h.model.presentedSpelling)
            h.model.choose(third)
            h.awaitStudio { it.raw == "你好中" }
            assertNull(h.model.presentedSpelling)
            assertEquals(0, h.editor.writes)
        } finally { h.model.close() }
    }
    @Test fun extensionTranslationSourcePreviewAndExplicitSendUseExistingWriteGrant() {
        val h=Harness(pro="{\"tool_editor\":true,\"translation\":true}")
        try {
            h.model.editToolSource("你好");h.awaitStudio { it.preview=="hello" }
            assertEquals(0,h.editor.writes)
            h.model.commitTranslation();h.await { h.editor.writes==1 };assertEquals("hello",h.editor.text)
        } finally { h.model.close() }
    }
    @Test fun aiFourOperationsPreviewOnlyThenExplicitDraftInsertAndUndo(){
        for(operation in listOf("ask","polish","expand","outline")){
            val h=Harness(pro="{\"ai_panel\":true}",ai=::aiProvider);try{
                h.model.input("草稿");h.await{it.first=="草稿"};h.model.generateAi(operation)
                val preview=h.awaitStudio{it.aiPreview=="AI结果"};assertEquals("草稿",preview.aiSource);assertFalse(preview.aiSelection);assertEquals(0,h.editor.writes)
                h.model.applyAi(true);h.model.applyAi(false);h.await{h.editor.writes==1&&it.first.isEmpty()};assertEquals("AI结果",h.editor.text)
                h.model.applyAi(false);h.model.backspace();h.await{it.first=="草稿"};assertEquals("",h.editor.text);assertEquals(2,h.editor.writes)
            }finally{h.model.close()}
        }
    }
    @Test fun aiSelectionInsertPreservesSourceAndReplaceOverwritesExactSpan(){
        for(replace in listOf(false,true)){
            val editor=FakeEditor().apply{text="前😀源文后";caret=2;selectionEnd=4}
            val h=Harness(editor,pro="{\"ai_panel\":true}",ai=::aiProvider);try{
                h.model.generateAi("polish");val preview=h.awaitStudio{it.aiPreview=="AI结果"};assertTrue(preview.aiSelection);assertEquals("源文",preview.aiSource);assertEquals(0,editor.writes)
                h.model.applyAi(replace);h.await{editor.writes==1};assertEquals(if(replace)"前😀AI结果后" else "前😀源文AI结果后",editor.text)
            }finally{h.model.close()}
        }
    }
    @Test fun autoClipboardUsesPersistentHistoryOneTimeAndDoesNotWriteBeforeClick(){
        val history={org.json.JSONArray("[{\"text\":\"本地历史内容\",\"age_ms\":1,\"pinned\":false}]")}
        val h=Harness(allowContext = true, pro="{\"clipboard\":true,\"clipboard_auto\":true}",history=history);try{
            val row=h.await{it.second.any{r->r.id.startsWith("suggestion:")}}.second.first{it.id.startsWith("suggestion:")};assertEquals(0,h.editor.writes)
            h.model.chooseSuggestion(row);h.await{h.editor.writes==1};assertEquals("本地历史内容",h.editor.text)
            h.model.chooseSuggestion(row);h.model.input("x");h.await{it.first=="x"};assertEquals(1,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun liveSwipeDeletesCharactersAndReversesBeforeRelease() {
        val h = Harness(FakeEditor().apply { text = "abc甲!"; caret = 4 })
        try {
            for ((steps, expected) in listOf(1 to "abc!", 3 to "a!", 2 to "ab!", 0 to "abc甲!", 1 to "abc!")) {
                h.model.previewDeleteGesture(steps, false, false)
                h.await { h.editor.text == expected }
            }
            h.model.previewDeleteGesture(1, true, false)
            h.model.input("z"); h.await { it.first == "z" }
            assertEquals("abc!", h.editor.text)
        } finally { h.model.close() }
    }
    @Test fun liveSwipeCancelRestoresGraphemesAndExternalEditsRevokeTheAnchor() {
        val h = Harness(FakeEditor().apply { text = "ab👩‍💻"; caret = 5 })
        try {
            h.model.previewDeleteGesture(1, false, false)
            h.await { h.editor.text == "ab" }
            h.model.previewDeleteGesture(0, true, true)
            h.await { h.editor.text == "ab👩‍💻" }
            h.model.previewDeleteGesture(2, false, false)
            h.await { h.editor.text == "a" }
            h.editor.text = "a!"; h.editor.version++
            h.model.previewDeleteGesture(1, false, false)
            h.model.previewDeleteGesture(3, true, false)
            h.model.input("z"); h.await { it.first == "z" }
            assertEquals("a!", h.editor.text)
            assertEquals(3, h.editor.writes)
        } finally { h.model.close() }
    }
    @Test fun firstPredictionBackspaceDeletesFromEditorWithoutUndo(){
        val h=Harness(allowContext = true, editor = FakeEditor().apply { applyLegacyDelete = true });try {
            h.model.input("n");h.model.input("i");h.model.input("h");h.model.input("a");h.model.input("o")
            val rows=h.await {it.first=="nihao"&&it.second.any {r->r.text=="你好"}}
            h.model.choose(rows.second.first {it.text=="你好"})
            h.await {it.second.any {r->r.id=="prediction"&&r.text=="世界"}}
            assertEquals("你好",h.editor.text);assertEquals(1,h.editor.writes)
            h.views.clear()
            h.model.backspace();h.await { h.editor.text == "你" && it.first.isEmpty() && it.second.isEmpty() }
            assertEquals(1,h.editor.deletes);assertEquals(1,h.editor.writes);assertEquals("你",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun glideSuggestionUsesRealCoreAndLiteralUndoDoesNotBecomeChinese(){
        val h=Harness(english=true);try{
            h.model.glide(listOf(0.60f to 0.50f,0.25f to 0.17f,0.90f to 0.50f,0.85f to 0.17f))
            val glide=h.await{it.second.any{r->r.id=="glide"&&r.text=="hello"}}
            h.model.chooseGlide(glide.second.first{it.text=="hello"});h.await{h.editor.writes==1&&it.first.isEmpty()};assertEquals("hello",h.editor.text)
            h.model.backspace();h.await{it.first=="hello"};assertEquals("",h.editor.text)
            assertFalse(h.decoded.contains("hello"))
        }finally{h.model.close()}
    }
    @Test fun consecutiveLetterSamplesReachBayesianDecodeAndConfirmedCalibration(){
        val h=Harness(english=true,calibration=true);try{
            h.model.input("q");h.model.touch("q",.05f,.17f);h.model.input("w");h.model.touch("w",.15f,.17f)
            val row=h.settledView{it.first=="qw"&&it.second.any{r->r.id=="0"}}.second.first{it.id=="0"}
            assertTrue(h.calibrated.isEmpty())
            h.model.choose(row);h.settledView{h.editor.writes==1}
            assertTrue(h.calibrated.isEmpty()) // native ACK revoked the old snapshot; preserve undo
            h.model.input("e"); h.settledView { it.first == "e" }
            assertEquals(2,h.spatialSamples.size);assertEquals(listOf("q","w"),h.calibrated)
            assertEquals(2,h.acceptedCalibration.get())
        }finally{h.model.close()}
    }
    @Test fun unknownOrRejectedAckNeverCalibratesEvenOnOriginalChoice() {
        for (fault in listOf("unknown", "ack_reject", "ack_throw")) {
            val editor = FakeEditor().apply { unknown = fault == "unknown"; receiptGate = CompletableFuture() }
            val h = Harness(editor, english = true, calibration = true, fault = fault)
            try {
                h.model.input("q"); h.model.touch("q", .05f, .17f)
                val row = h.settledView { it.first == "q" }.second.first { it.id == "0" }
                h.model.choose(row)
                assertTrue(editor.receiptReady.poll(3, TimeUnit.SECONDS) == true)
                assertTrue(h.calibrated.isEmpty())
                editor.receiptGate!!.complete(Unit)
                h.await { h.model.blocked }
                assertTrue(h.calibrated.isEmpty())
            } finally { h.model.close().get(5,TimeUnit.SECONDS) }
        }
    }
    @Test fun pinyinGlideMustDecodeToChineseInsteadOfPublishingRawPinyin(){
        val h=Harness();try {
            h.model.glide(listOf(.70f to .83f,.75f to .17f,.60f to .50f,.10f to .50f,.85f to .17f))
            val rows=h.await{it.second.any{r->r.id=="glide"&&r.text=="你好"}}
            assertTrue(h.decoded.contains("nihao"));assertFalse(rows.second.any{it.text=="nihao"})
            h.model.chooseGlide(rows.second.first{it.text=="你好"});h.await{h.editor.writes==1};assertEquals("你好",h.editor.text)
        } finally{h.model.close()}
    }
    @Test fun initialsMixFullSyllablesAndPreserveExactAndEnglishLanes(){
        for(raw in listOf("nh","nhao","nih")){
            val h=Harness();try{h.model.input(raw);val rows=h.await{it.second.any{r->r.text=="你好"}};assertTrue(h.decoded.contains("nihao"));h.model.choose(rows.second.first{it.text=="你好"});h.await{h.editor.writes==1};assertEquals("你好",h.editor.text)}finally{h.model.close()}
        }
        val english=Harness(english=true);try{english.model.input("nh");english.await{it.first=="nh"};assertFalse(english.decoded.contains("nihao"));assertEquals(0,english.editor.writes)}finally{english.model.close()}
    }
    @Test fun independentSymbolFrequencyRequiresConfirmedAppliedAndSupportsReset(){
        val h=Harness(english=true);try{
            h.model.symbolInput("page","@")
            fun layout(channel:String):List<String>{val future=CompletableFuture<List<String>>();h.model.symbolLayout(channel){future.complete(it)};return future.get(10,TimeUnit.SECONDS)}
            assertEquals("@",layout("page")[4]);assertEquals("、",layout("sidebar")[4]);assertEquals("@",h.editor.text)
            h.model.resetSymbolFrequency();assertEquals("、",layout("page")[4])
            h.model.symbolInput("page","……");assertEquals("……",layout("page")[4]);assertEquals("@……",h.editor.text);assertEquals(2,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun clearUnknownNeverOffersUndoOrWritesAgain(){
        val h=Harness(FakeEditor().apply{text="before suffix";caret=3;unknown=true});try{
            h.model.clearField();h.await{h.model.blocked};h.model.clearField(true);h.model.backspace();assertEquals(1,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun clearFieldIncludesSuffixAndRestoresOriginalCaretAndSelection(){
        for(selected in listOf(false,true)){
            val editor=FakeEditor().apply{text="甲🙂旧乙";caret=1;selectionEnd=if(selected)3 else 1}
            val h=Harness(editor);try{
                h.model.clearField();h.await{it.second.any{r->r.id=="clear_recall"}}
                assertEquals(if(selected)"甲乙" else "",editor.text);assertEquals(1,editor.writes)
                h.model.clearField(true);h.await{editor.writes==2};assertEquals("甲🙂旧乙",editor.text)
                assertEquals(1,editor.caret);assertEquals(if(selected)3 else null,editor.selectionEnd)
            }finally{h.model.close()}
        }
    }
    @Test fun clearDraftNeverDeletesHostAndExternalEditInvalidatesClearRecall(){
        val h=Harness(FakeEditor().apply{text="host suffix";caret=4});try{
            h.model.input("nihao");h.await{it.first=="nihao"};h.model.clearField();h.await{it.first.isEmpty()}
            assertEquals("host suffix",h.editor.text);assertEquals(0,h.editor.writes)
            h.model.clearField(true);h.await{it.first=="nihao"&&it.second.any{r->r.text=="你好"}};assertEquals(0,h.editor.writes)
            h.model.clearField();h.await{it.first.isEmpty()}
            h.model.clearField();h.await{it.second.any{r->r.id=="clear_recall"}}
            h.editor.text="external";h.editor.caret=8;h.editor.selectionEnd=8;h.editor.version++;h.model.observeExternalChange();h.model.clearField(true)
            h.model.input("z");h.await{it.first=="z"};assertEquals("external",h.editor.text);assertEquals(1,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun continuousDeleteRightPullAndReleasedRecallUseNativeTransactions(){
        val h=Harness(FakeEditor().apply{text="hello world!";caret=11});try{
            h.model.deleteGesture(1);h.await{it.second.any{r->r.id=="delete_recall"}};assertEquals("hello !",h.editor.text)
            h.model.deleteGesture(2);h.await{h.editor.writes==2};assertEquals("!",h.editor.text)
            h.model.deleteGesture(1);h.await{h.editor.writes==3};assertEquals("hello !",h.editor.text)
            h.model.deleteGesture(1,true);h.await{it.second.any{r->r.id=="delete_recall"}}
            h.model.deleteGesture(0,true,true);h.await{h.editor.writes==4};assertEquals("hello world!",h.editor.text)
            assertEquals(0,h.editor.deletes)
        }finally{h.model.close()}
    }
    @Test fun deleteRecallCannotSurviveExternalEditOrNewInput(){
        for(external in listOf(false,true)){
            val h=Harness(FakeEditor().apply{text="hello world!";caret=11});try{
                h.model.deleteGesture(1,true);h.await{it.second.any{r->r.id=="delete_recall"}};assertEquals("hello !",h.editor.text)
                if(external){h.editor.text="changed";h.editor.caret=7;h.editor.version++;h.model.observeExternalChange();h.await{it.first.isEmpty()}}
                else{h.model.input("x");h.await{it.first=="x"}}
                h.model.deleteGesture(0,true,true);h.model.input("z");h.await{it.first.endsWith("z")};assertEquals(1,h.editor.writes)
            }finally{h.model.close()}
        }
    }
    @Test fun emptyDraftBackspaceDelegatesToEditorWithoutCreatingReplacementGrant(){
        val h=Harness(FakeEditor().apply{text="甲👩🏽‍💻乙";caret=5});try{
            h.model.backspace();h.await{h.editor.deletes==1}
            h.model.backspace();h.await{h.editor.deletes==2}
            assertEquals(0,h.editor.writes)
            assertFalse(h.model.blocked)
            // Fake port records DEL only; real Android editor owns graphemes
            // and atomic spans rather than a plain-text replacement grant.
            assertEquals("甲👩🏽‍💻乙",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun selectedUnicodeRegionIsReplacedThenRestoredWithExactReceipt(){
        val editor=FakeEditor().apply{text="甲🙂旧乙";caret=1;selectionEnd=3}
        val h=Harness(editor);try{
            h.model.input("nihao");val rows=h.await{it.second.any{r->r.text=="你好"}}
            h.model.choose(rows.second.first{it.text=="你好"});h.await{h.editor.writes==1&&it.first.isEmpty()}
            assertEquals("甲你好乙",editor.text)
            h.model.backspace();h.await{it.first=="nihao"}
            assertEquals("甲🙂旧乙",editor.text);assertEquals(2,editor.writes)
        }finally{h.model.close()}
    }
    @Test fun onlyConfirmedContiguousWordsWithLearningEnabledAreRecorded() {
        for (allowed in listOf(true, false)) {
            val h = Harness(allowContext = true, personalization = allowed)
            try {
                h.model.input("nihao")
                val word = h.await { it.second.any { row -> row.text == "你好" } }.second.first { it.text == "你好" }
                h.model.choose(word)
                val suggestions = h.await { it.second.any { row -> row.id == "prediction" && row.text == "世界" } }
                assertTrue(h.pairs.isEmpty())
                h.model.choosePrediction(suggestions.second.first { it.text == "世界" })
                h.settledView { h.editor.writes == 2 && it.first.isEmpty() }
                assertEquals("你好世界", h.editor.text)
                assertEquals(if (allowed) listOf("你好" to "世界") else emptyList(), h.pairs.toList())
            } finally { h.model.close() }
        }
    }
    @Test fun confirmedChineseWordFusesActorDictionaryWithRimeWithoutAnotherWrite() {
        val h = Harness(allowContext = true)
        try {
            h.model.input("nihao")
            val row = h.await { it.second.any { r -> r.text == "你好" } }.second.first { it.text == "你好" }
            h.model.choose(row)
            val next = h.await { it.second.any { r -> r.text == "世界" } && it.second.any { r -> r.text == "请问" } }
            // Prediction chips are shown strictly long to short.
            assertEquals("很高兴认识你", next.second.first().text)
            assertEquals(1, next.second.count { it.text == "世界" })
            assertTrue(next.second.all { it.id == "prediction" })
            assertEquals(1, h.editor.writes)
        } finally { h.model.close() }
    }
    @Test fun englishSpacePreservesLiteralTextAndPredictionIsExplicit(){
        val h=Harness(allowContext = true, english=true);try{
            h.model.input("hello");h.await{it.first=="hello"};h.model.space()
            val next=h.await{it.second.any{r->r.id=="prediction"&&r.text=="world"}}
            assertEquals("hello ",h.editor.text);assertEquals(1,h.editor.writes)
            h.model.choosePrediction(next.second.single{it.id=="prediction"&&it.text=="world"});h.await{h.editor.writes==2&&it.first.isEmpty()}
            assertEquals("hello world",h.editor.text)
        }finally{h.model.close()}
    }
    @Test fun stalePredictionAfterCursorMoveCannotWriteAtNewAnchor(){
        val h=Harness(allowContext = true, english=true);try{
            h.model.input("hello");h.await{it.first=="hello"};h.model.space()
            val next=h.await{it.second.any{r->r.id=="prediction"}}
            val old=next.second.first{it.id=="prediction"}
            h.editor.caret=0;h.editor.version++;h.model.observeExternalChange();h.await{it.first.isEmpty()}
            h.model.choosePrediction(old);h.model.input("x");h.await{it.first=="x"}
            assertEquals("hello ",h.editor.text);assertEquals(1,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun unicodeGraphemeCommitAndUndoPreserveScalarBoundaries(){
        val h=Harness();try{
            val emoji="👩🏽‍💻";h.model.input(emoji)
            val rows=h.settledView{it.first==emoji&&it.second.any{r->r.id=="0"}}
            h.model.choose(rows.second.first{it.id=="0"});h.await{h.editor.writes==1&&it.first.isEmpty()}
            assertEquals(emoji,h.editor.text);h.model.backspace();h.await{h.editor.writes==2 && it.first==emoji}
            assertEquals("",h.editor.text);assertEquals(2,h.editor.writes)
        }finally{h.model.close()}
    }
    @Test fun unknownNeverFallsBackOrStartsSecondWrite(){
        val h=Harness();try {
            h.editor.unknown=true;h.model.input("nihao")
            val rows=h.await {it.second.any {r->r.text=="你好"}}
            h.model.choose(rows.second.first {it.text=="你好"})
            h.await {h.model.blocked}
            assertFalse(h.model.handoffIdle());h.model.input("x");h.model.backspace()
            assertEquals(1,h.editor.writes);assertEquals(0,h.editor.deletes)
        }finally{h.model.close()}
    }
    @Test fun focusRevocationDuringQueuedEditorWorkPreventsAnyMutation(){
        val h=Harness();try {
            h.model.input("nihao");val rows=h.await {it.second.any {r->r.text=="你好"}}
            val gate=CompletableFuture<Unit>();h.editor.gate=gate
            h.model.choose(rows.second.first {it.text=="你好"})
            assertTrue(h.editor.entered.poll(5,TimeUnit.SECONDS)==true)
            h.editor.editor="20";h.editor.text="new";h.editor.caret=3;h.editor.version++
            h.model.observeExternalChange();gate.complete(Unit)
            h.await {it.first==""};assertEquals(0,h.editor.writes);assertEquals("new",h.editor.text)
        }finally{h.model.close()}
    }
/** Real-lexicon session cases, separated from the ordinary [ImeLiveSessionTest]
 * harness so plain-logic cases never force a lexicon read or a production
 * executor. Requires the real JNI Rime bridge; missing it is an assumption
 * skip (aborted), never a fabricated real-Rime success. The real JNI actor
 * and real shard assertions below are unchanged. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class ImeLiveSessionIdiomLexiconTest {
    @Before fun loadRime() {
        val library = System.getenv("IME_LIVE_JNI_LIBRARY")
        assumeTrue("Requires real Rime bridge via IME_LIVE_JNI_LIBRARY", !library.isNullOrEmpty())
        runCatching { System.load(requireNotNull(library)) }
        // Honest probe of the REAL Rime bridge: touching OpenLessRime triggers
        // System.loadLibrary("openless_rime"); initialize must succeed and
        // report ready. If the host JVM has no loadable Rime bridge this is an
        // assumption skip (aborted) — never a fabricated real-Rime success and
        // never a lexicon-only fallback posing as one.
        val rimeReady = runCatching {
            OpenLessRime.initialize(RuntimeEnvironment.getApplication())
            OpenLessRime.isReady
        }.getOrDefault(false)
        assumeTrue("Real Rime bridge unavailable in this JVM (openless_rime not loadable/initializable)", rimeReady)
    }
    @Test fun idiomAbbreviationsRenderThroughRealActorAndCommitOnce() {
        // This case needs the REAL Rime bridge (JNI lib).
        assumeTrue("Requires real Rime bridge via IME_LIVE_JNI_LIBRARY", !System.getenv("IME_LIVE_JNI_LIBRARY").isNullOrEmpty())
        val h = Harness(idiomLexiconMode = true)
        try {
            // First-ever abbd query on a fresh production decoder: the real 'a' shard
            // is loaded lazily and 按兵不动 surfaces in the front of the strip.
            // Real Rime rows are unknown to this fixture, so assert front placement
            // (index <= 1, never behind ordinary rows) rather than an exact seat:
            // with no ordinary head the idiom leads; with one it follows the head.
            h.model.input("abbd")
            val abbd = h.settledView { it.first == "abbd" && it.second.any { r -> r.text == "按兵不动" } }.second
            assertTrue(abbd.indexOfFirst { it.text == "按兵不动" } <= 1)
            // Short codes never consult the table: no idiom may appear for "abb".
            h.model.clearDraft(); h.await { it.first.isEmpty() }
            h.model.input("abb")
            val short = h.settledView { it.first == "abb" }.second
            assertFalse(short.any { it.text == "按兵不动" })
            // abbs surfaces 哀兵必胜 in the front of the strip the same way.
            h.model.clearDraft(); h.await { it.first.isEmpty() }
            h.model.input("abbs")
            val abbs = h.settledView { it.first == "abbs" && it.second.any { r -> r.text == "哀兵必胜" } }.second
            assertTrue(abbs.indexOfFirst { it.text == "哀兵必胜" } <= 1)
            // Selection goes through the real JNI actor and writes exactly once;
            // replaying the same row afterwards cannot write a second time.
            val idiom = abbs.first { it.text == "哀兵必胜" }
            assertEquals(0, h.editor.writes)
            h.model.choose(idiom)
            h.await { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("哀兵必胜", h.editor.text)
            h.model.choose(idiom)
            h.model.input("x"); h.await { it.first == "x" }
            assertEquals(1, h.editor.writes)
            assertEquals("哀兵必胜", h.editor.text)
        } finally { h.closeProduction(); h.model.close() }
}
}
}
