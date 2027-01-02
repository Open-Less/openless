package com.openless.app

import android.content.res.AssetManager
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.util.concurrent.Executor
import java.util.concurrent.TimeUnit

/**
 * Idiom lexicon integration through the real decoder entry point.
 *
 * Expectations come from the real shard a.tsv (copied verbatim from the
 * integration source): `abbd anbingbudong 按兵不动`, `abbs aibingbisheng 哀兵必胜`.
 * `mzys` is a real 简拼 collision in shard m.tsv (名噪一时/名正言顺/名震一时/名重一时/莫衷一是,
 * source order). The fake Rime bridge below never returns idiom rows, so any
 * idiom in the result proves the lexicon path ran on the decoder's lane.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class IdiomLexiconTest {
    @Test fun nativePromotionRequiresAnUnambiguousFullIdiomSpelling() {
        val app = RuntimeEnvironment.getApplication()
        var calls = 0
        val decoder = ImeLiveRimeDecoder(app, initialize = { calls++ },
            request = { _, _, _ -> calls++; JSONObject() }, executor = DirectExecutor())
        assertEquals("按兵不动", decoder.localTerm("anbingbudong"))
        assertEquals("哀兵必胜", decoder.localTerm("aibingbisheng"))
        assertEquals("阿莫西林", decoder.localTerm("amxl"))
        for (code in listOf("abbd", "mzys", "bufuzhongwang", "anbingbudon", "an'bingbudong"))
            assertEquals(code, null, decoder.localTerm(code))
        assertEquals(null, ImeLiveRimeDecoder(app, scheme = "microsoft").localTerm("anbingbudong"))
        assertEquals(0, calls)
    }

    /** Synchronous executor: the decoder runs on the calling thread when we drain
     * the captured task, keeping every assertion deterministic. */
    private class DirectExecutor : Executor {
        val tasks = ArrayDeque<Runnable>()
        override fun execute(command: Runnable) { tasks.addLast(command) }
        fun drain() { while (tasks.isNotEmpty()) tasks.removeFirst().run() }
    }

    /** Fake Rime bridge: echoes one ordinary row per query, never an idiom. */
    private fun decoder(executor: Executor, assets: AssetManager): ImeLiveRimeDecoder {
        // Robolectric exposes the real assets/ directory; wrap the context so the
        // decoder reads the same lexicon/idiom/shards/*.tsv the app ships.
        val ctx = object : android.content.ContextWrapper(RuntimeEnvironment.getApplication()) {
            override fun getAssets(): AssetManager = assets
        }
        return ImeLiveRimeDecoder(ctx, initialize = {}, generation = { 1L }, executor = executor,
            request = { op, _, _ -> when (op) {
                "create_exact" -> JSONObject().put("session", "s")
                "set_spelling" -> JSONObject().put("revision", 1)
                "candidates" -> JSONObject().put("revision", 1).put("candidateOffset", 0)
                    .put("candidateHasNext", false).put("candidates", JSONArray(listOf("阿")))
                "select_absolute" -> JSONObject().put("input", "").put("commit", "阿")
                "destroy" -> JSONObject()
                else -> error(op)
            } })
    }

    private fun decode(executor: DirectExecutor, d: ImeLiveRimeDecoder, raw: String): List<String> {
        val f = d.decode(raw)
        executor.drain()
        return f.get(3, TimeUnit.SECONDS)
    }

    @Test fun firstAbbreviatedLookupLoadsShardAndReturnsExactIdiom() {
        val ex = DirectExecutor()
        val d = decoder(ex, RuntimeEnvironment.getApplication().assets)
        try {
            // First-ever query on a fresh decoder: the 'a' shard has never been
            // loaded; abbd must still resolve to the exact source row. The fake
            // bridge's ordinary head (阿) keeps the first seat for this same-code
            // abbreviated query; the idiom sits immediately behind it.
            val first = decode(ex, d, "abbd")
            assertEquals("阿", first.first())
            assertEquals("按兵不动", first[1])
            assertTrue(d.wholeChoices("abbd", emptyList()).contains("按兵不动"))
            // Repeat query (LRU-hit path) returns the identical result.
            assertEquals(first, decode(ex, d, "abbd"))
        } finally { d.close() }
    }

    @Test fun secondAbbreviatedLookupReturnsExactIdiom() {
        val ex = DirectExecutor()
        val d = decoder(ex, RuntimeEnvironment.getApplication().assets)
        try {
            val r = decode(ex, d, "abbs")
            assertEquals("阿", r.first())
            assertEquals("哀兵必胜", r[1])
        } finally { d.close() }
    }

    @Test fun abbreviatedIdiomNeverDisplacesOrdinaryHeadButStaysFront() {
        val ex = DirectExecutor()
        val d = decoder(ex, RuntimeEnvironment.getApplication().assets)
        try {
            // Same code abbd: ordinary head retained first, idiom directly behind it.
            val r = decode(ex, d, "abbd")
            assertEquals(listOf("阿", "按兵不动"), r)
            // Full pinyin is the idiom's own spelling: the idiom leads there.
            assertEquals("按兵不动", decode(ex, d, "anbingbudong").first())
        } finally { d.close() }
    }

    @Test fun mergeRuleKeepsOrdinaryHeadAndLeadsWhenNoOrdinaryRow() {
        val hit = IdiomLexicon.Entry("abbd", "anbingbudong", "按兵不动")
        val abbr = IdiomLexicon.mergeWithOrdinaryHead("abbd", listOf(hit), listOf("阿", "其他"))
        assertEquals(listOf("阿", "按兵不动", "其他"), abbr)
        val full = IdiomLexicon.mergeWithOrdinaryHead("anbingbudong", listOf(hit), listOf("阿"))
        assertEquals(listOf("按兵不动", "阿"), full)
        val noOrdinary = IdiomLexicon.mergeWithOrdinaryHead("abbd", listOf(hit), emptyList())
        assertEquals(listOf("按兵不动"), noOrdinary)
        assertEquals(listOf("阿"), IdiomLexicon.mergeWithOrdinaryHead("abbd", emptyList(), listOf("阿")))
    }

    @Test fun nonPrimaryAndGlideQueriesNeverConsultTheLexicon() {
        val ex = DirectExecutor()
        val d = decoder(ex, RuntimeEnvironment.getApplication().assets)
        fun run(f: java.util.concurrent.CompletableFuture<List<String>>): List<String> { ex.drain(); return f.get(3, TimeUnit.SECONDS) }
        try {
            // Variant/correction (non-primary) and glide lanes: idiom table untouched,
            // so the ordinary fake-bridge row is all that is ever offered.
            assertEquals(listOf("阿"), run(d.decodeVariant("abbd")))
            assertEquals(listOf("阿"), run(d.decodeCorrection("abbd")))
            assertEquals(listOf("阿"), run(d.decodeGlide("abbd")))
            // A fresh decoder whose first query is glide-only must not manufacture it either.
            val ex2 = DirectExecutor(); val d2 = decoder(ex2, RuntimeEnvironment.getApplication().assets)
            try { val f = d2.decodeGlide("abbs"); ex2.drain(); assertEquals(listOf("阿"), f.get(3, TimeUnit.SECONDS)) } finally { d2.close() }
        } finally { d.close() }
    }

    @Test fun shortCodesNeverConsultTheLexicon() {
        val opened = mutableListOf<Char>()
        val lex = IdiomLexicon.Lexicon(openShard = { c -> opened += c; ByteArrayInputStream(ByteArray(0)) })
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("abb"))
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("ab"))
        assertEquals(emptyList<Char>(), opened)
    }

    @Test fun fullPinyinLookupReturnsExactIdiom() {
        val ex = DirectExecutor()
        val d = decoder(ex, RuntimeEnvironment.getApplication().assets)
        try {
            val r = decode(ex, d, "anbingbudong")
            assertEquals("按兵不动", r.first())
        } finally { d.close() }
    }

    @Test fun shortCodesAndPunctuationAreNeverIntercepted() {
        val ex = DirectExecutor()
        val d = decoder(ex, RuntimeEnvironment.getApplication().assets)
        try {
            // <4 letters: no idiom lookup at all; the ordinary row passes through.
            assertEquals(listOf("阿"), decode(ex, d, "ab"))
            assertEquals(listOf("阿"), decode(ex, d, "a"))
            // Trailing punctuation is preserved on ordinary rows and on idiom hits.
            assertEquals(listOf("阿。"), decode(ex, d, "ab。"))
            assertEquals("阿。", decode(ex, d, "abbd。").first())
            assertEquals("按兵不动。", decode(ex, d, "abbd。")[1])
            assertEquals("按兵不动.", decode(ex, d, "abbd.")[1])
        } finally { d.close() }
    }

    @Test fun abbreviatedCollisionReturnsEverySourceRowInSourceOrder() {
        val ex = DirectExecutor()
        val d = decoder(ex, RuntimeEnvironment.getApplication().assets)
        try {
            // Real collision in shard m.tsv: mzys maps to five idioms in source order.
            val expected = listOf("名噪一时", "名正言顺", "名震一时", "名重一时", "莫衷一是")
            val r = decode(ex, d, "mzys")
            assertEquals("阿", r.first()) // ordinary head keeps the first seat
            assertEquals(expected, r.drop(1)) // idiom hits follow immediately behind it
            // LRU repeat: identical result.
            assertEquals("阿", decode(ex, d, "mzys").first())
            assertEquals(expected, decode(ex, d, "mzys").drop(1))
        } finally { d.close() }
    }

    @Test fun nonexistentCodeReturnsOrdinaryRowsOnly() {
        val ex = DirectExecutor()
        val d = decoder(ex, RuntimeEnvironment.getApplication().assets)
        try {
            // aaaa exists as no row in any shard; the lexicon must add nothing.
            assertEquals(listOf("阿"), decode(ex, d, "aaaa"))
        } finally { d.close() }
    }

    @Test fun lexiconIsExactOnlyAndLruBounded() {
        // In-memory shard mirroring the real format (3 TAB columns).
        val shardB = "abbd\tanbingbudong\t按兵不动\nbbxd\tbuxuxuandao\t不虚此行\n".byteInputStream(Charsets.UTF_8)
        val opened = mutableListOf<Char>()
        val lex = IdiomLexicon.Lexicon(openShard = { c -> opened += c; if (c == 'a') shardB else ByteArrayInputStream(ByteArray(0)) })
        // Prefix / guess never matches: only exact full-pinyin or exact 简拼.
        assertEquals(listOf("按兵不动"), lex.lookup("anbingbudong").map { it.word })
        assertEquals(listOf("按兵不动"), lex.lookup("abbd").map { it.word })
        assertEquals(emptyList<String>(), lex.lookup("anbing").map { it.word })
        assertEquals(emptyList<String>(), lex.lookup("abb").map { it.word }) // <4 letters: never queried
        // One shard per first letter, loaded lazily; repeats hit the cache.
        assertEquals(listOf('a'), opened)
        lex.lookup("abbd")
        assertEquals(listOf('a'), opened)
        // LRU bound: at most MAX_CACHED_SHARDS shards stay resident.
        val cache = IdiomLexicon.ShardCache()
        for (c in 'a'..'z') cache.put(c, listOf(IdiomLexicon.Entry("aa", "aa", "阿阿")))
        assertEquals(IdiomLexicon.MAX_CACHED_SHARDS, cache.shardCount())
        // Fault-tolerant parse: bad rows, duplicates, wrong widths skipped.
        val parsed = IdiomLexicon.parseShardText("abbd\tanbingbudong\t按兵不动\n\nbad\tonly2\nabbd\tanbingbudong\t按兵不动\nx1\tBad\t坏行\n")
        assertEquals(1, parsed.size)
        assertEquals("按兵不动", parsed[0].word)
    }

    @Test fun lexiconReadsRealAssetShards() {
        // Parser + exact lookup against the shipped asset file itself.
        val text = RuntimeEnvironment.getApplication().assets
            .open("lexicon/idiom/shards/a.tsv").bufferedReader(Charsets.UTF_8).readText()
        val entries = IdiomLexicon.parseShardText(text)
        assertEquals(70, entries.size)
        assertEquals("按兵不动", entries.first { it.initialCode == "abbd" }.word)
        assertEquals("哀兵必胜", entries.first { it.initialCode == "abbs" }.word)
        assertEquals("abbd", entries.first { it.fullPinyin == "anbingbudong" }.initialCode)
        // Shipped shard format: exactly three TAB columns on every non-blank row.
        for (line in text.lineSequence()) {
            if (line.isBlank()) continue
            assertEquals(3, line.split('\t').size)
        }
    }

    /** Test-only directory probing, moved out of production [IdiomLexicon]:
     * walk up from the working directory looking for the bundled shards. */
    private fun findBundledShardsDir(start: java.io.File = java.io.File(System.getProperty("user.dir") ?: ".")): java.io.File? {
        var dir: java.io.File? = start.absoluteFile
        repeat(12) {
            val d = dir ?: return null
            val hit = sequenceOf(d.resolve("assets/lexicon/idiom/shards"), d.resolve("control/assets/lexicon/idiom/shards")).firstOrNull { it.isDirectory }
            if (hit != null) return hit
            dir = d.parentFile
        }
        return null
    }

    @Test fun sourceNoticeNamesTheUpstreamWithoutLocalPaths() {
        val dir = findBundledShardsDir()
        val notice = if (dir != null) checkNotNull(dir.parentFile).resolve("SOURCE-NOTICE.txt").readText()
            else RuntimeEnvironment.getApplication().assets.open("lexicon/idiom/SOURCE-NOTICE.txt").bufferedReader(Charsets.UTF_8).readText()
        assertTrue(notice.contains("https://github.com/thunlp/THUOCL"))
        assertTrue(notice.contains("a30ce79d895d01ab5132a5c74c29703ff7efb4cc"))
        assertTrue(notice.contains("MIT"))
        assertFalse(notice.contains("index280"))
        assertFalse(notice.contains("education"))
    }

    @Test fun ordinaryHeadEqualToAbbreviatedHitIsNotDuplicatedAndKeepsOrder() {
        val hit = IdiomLexicon.Entry("abbd", "anbingbudong", "按兵不动")
        // Ordinary preferred result equals the abbreviated hit: head position
        // wins, the duplicate is dropped, later ordinary rows keep their order.
        assertEquals(listOf("按兵不动", "其他"),
            IdiomLexicon.mergeWithOrdinaryHead("abbd", listOf(hit), listOf("按兵不动", "其他")))
        // Same overlap with a distinct ordinary head and multiple hits.
        val other = IdiomLexicon.Entry("abbs", "aibingbisheng", "哀兵必胜")
        assertEquals(listOf("阿", "按兵不动", "哀兵必胜", "其他"),
            IdiomLexicon.mergeWithOrdinaryHead("abbd", listOf(hit, other), listOf("阿", "按兵不动", "其他")))
        // Overlap via the suffix-bearing forms used for punctuation lanes.
        assertEquals(listOf("按兵不动。"),
            IdiomLexicon.mergeWithOrdinaryHead("abbd", listOf(hit), listOf("按兵不动。"), suffix = "。"))
    }

    @Test fun nullShardLoadDoesNotPoisonLruAndRetries() {
        var calls = 0
        val lex = IdiomLexicon.Lexicon(openShard = { _ -> calls++
            if (calls == 1) null else "abbd\tanbingbudong\t按兵不动\n".byteInputStream(Charsets.UTF_8) })
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("abbd"))
        assertEquals(0, lex.cache.shardCount())
        assertEquals(listOf("按兵不动"), lex.lookup("abbd").map { it.word })
        assertEquals(2, calls)
        // Successful load is now cached: a repeat does not reopen the shard.
        assertEquals(listOf("按兵不动"), lex.lookup("abbd").map { it.word })
        assertEquals(2, calls)
    }

    @Test fun throwingShardLoadDoesNotPoisonLruAndRetries() {
        var calls = 0
        val lex = IdiomLexicon.Lexicon(openShard = { _ -> calls++
            if (calls == 1) throw IllegalStateException("boom")
            else "abbd\tanbingbudong\t按兵不动\n".byteInputStream(Charsets.UTF_8) })
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("abbd"))
        assertEquals(0, lex.cache.shardCount())
        assertEquals(listOf("按兵不动"), lex.lookup("abbd").map { it.word })
        assertEquals(2, calls)
        assertEquals(listOf("按兵不动"), lex.lookup("abbd").map { it.word })
        assertEquals(2, calls)
    }

    @Test fun emptyAndAllBlankShardLoadsDoNotPoisonLruAndRetry() {
        var calls = 0
        val lex = IdiomLexicon.Lexicon(openShard = { _ -> calls++
            when (calls) {
                1 -> ByteArrayInputStream(ByteArray(0))
                2 -> "\n\n  \n".byteInputStream(Charsets.UTF_8)
                else -> "abbd\tanbingbudong\t按兵不动\n".byteInputStream(Charsets.UTF_8)
            } })
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("abbd"))
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("abbd"))
        assertEquals(0, lex.cache.shardCount())
        assertEquals(listOf("按兵不动"), lex.lookup("abbd").map { it.word })
        assertEquals(3, calls)
        assertEquals(listOf("按兵不动"), lex.lookup("abbd").map { it.word })
        assertEquals(3, calls)
    }

    // Keep the InputStream type referenced for the in-memory opener contract.
    private val streamType: Class<InputStream> = InputStream::class.java
}
