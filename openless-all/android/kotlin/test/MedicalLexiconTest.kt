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
import java.io.File
import java.util.concurrent.Executor
import java.util.concurrent.TimeUnit

/**
 * Medical lexicon integration through the real decoder entry point, mirroring
 * [IdiomLexiconTest]: Robolectric real assets, a fake Rime bridge that only
 * ever returns ordinary rows, and a draining [DirectExecutor] so the lexicon
 * path runs deterministically on the decoder's lane.
 *
 * Real-shard expectations (assets/lexicon/medical/shards, copied verbatim
 * from the verified THUOCL medical projection):
 *  - `amxl` -> 阿莫西林 (unique exact 简拼 in the subset; longer amxl* words
 *    such as 阿莫西林胶囊 must never appear for the exact code),
 *  - `ysejsg` -> 盐酸二甲双胍 (unique exact 简拼, 6 letters),
 *  - `amoxilin` -> 阿莫西林 (exact full pinyin),
 *  - `abdz` -> 阿苯达唑 (unique exact 4-letter 简拼, no leading seat),
 *  - `axlwrg` -> 阿昔洛韦软膏 / 阿昔洛韦乳膏 (two rows share the 简拼).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class MedicalLexiconTest {
    @Test fun nativeTermsUseRealShardsWithoutLegacyRequestsOrLearning() {
        val app = RuntimeEnvironment.getApplication()
        var calls = 0
        val decoder = ImeLiveRimeDecoder(app, initialize = { calls++ },
            request = { _, _, _ -> calls++; JSONObject() }, executor = DirectExecutor())
        for (code in listOf("amoxilin", "amxl", "ysejsg")) {
            val expected = if (code == "ysejsg") "盐酸二甲双胍" else "阿莫西林"
            assertEquals(expected, decoder.localTerm(code))
            assertEquals(expected, decoder.localTerm(code)) // recheck at selection
        }
        for (code in listOf("amoxili", "am", "abdz", "axlwrg", "amo'xilin", "amxl1"))
            assertEquals(null, decoder.localTerm(code))
        assertEquals(null, ImeLiveRimeDecoder(app, scheme = "wubi86").localTerm("amxl"))
        assertEquals(0, calls)
    }

    /** Synchronous executor drained by the test; the decoder's Rime lane runs
     * inline, exactly like IdiomLexiconTest. */
    private class DirectExecutor : Executor {
        val tasks = ArrayDeque<Runnable>()
        override fun execute(command: Runnable) { tasks.addLast(command) }
        fun drain() { while (tasks.isNotEmpty()) tasks.removeFirst().run() }
    }

    /**
     * Fake Rime bridge: answers the candidates query with [rows] as ordinary
     * rows and echoes the same row text on every selection. It never returns
     * a medical word, so any medical word in the result proves the lexicon
     * path ran. Tests drive it with several ordinary rows to prove ordinary
     * rows are never truncated or reordered by a lexicon insertion.
     */
    private val ordinaryRows = listOf("阿", "其他", "多余")

    private fun decoder(
        executor: Executor,
        assets: AssetManager = RuntimeEnvironment.getApplication().assets,
    ): ImeLiveRimeDecoder {
        val ctx = object : android.content.ContextWrapper(RuntimeEnvironment.getApplication()) {
            override fun getAssets(): AssetManager = assets
        }
        return ImeLiveRimeDecoder(ctx, initialize = {}, generation = { 1L }, executor = executor,
            request = { op, _, arg -> when (op) {
                "create_exact" -> JSONObject().put("session", "s")
                "set_spelling" -> JSONObject().put("revision", 1)
                "candidates" -> JSONObject().put("revision", 1).put("candidateOffset", 0)
                    .put("candidateHasNext", false)
                    .put("candidates", JSONArray(ordinaryRows))
                // Honour the absolute index ("<index>@<revision>") so each
                // ordinary row commits its own text, in order.
                "select_absolute" -> {
                    val index = arg.substringBefore('@').toIntOrNull() ?: 0
                    JSONObject().put("input", "")
                        .put("commit", ordinaryRows.getOrElse(index) { ordinaryRows.first() })
                }
                "destroy" -> JSONObject()
                else -> error(op)
            } })
    }

    private fun decode(executor: DirectExecutor, d: ImeLiveRimeDecoder, raw: String): List<String> {
        val f = d.decode(raw)
        executor.drain()
        return f.get(3, TimeUnit.SECONDS)
    }

    private fun assets(): AssetManager = RuntimeEnvironment.getApplication().assets

    private fun bundledDir(start: File = File(System.getProperty("user.dir") ?: ".")): File? {
        var dir: File? = start.absoluteFile
        repeat(12) {
            val d = dir ?: return null
            val hit = sequenceOf(d.resolve("assets/lexicon/medical"), d.resolve("control/assets/lexicon/medical"))
                .firstOrNull { it.isDirectory }
            if (hit != null) return hit
            dir = d.parentFile
        }
        return null
    }

    private fun bundledText(name: String): String {
        val dir = bundledDir()
        return if (dir != null) dir.resolve(name).readText(Charsets.UTF_8)
        else assets().open("lexicon/medical/$name").bufferedReader(Charsets.UTF_8).readText()
    }

    @Test fun realShardsHold18749ThreeColumnRows() {
        // Real shipped shards: 23 files, 18749 rows, exactly 3 TAB columns a row.
        val letters = "abcdefghjklmnopqrstwxyz".toCharArray()
        var total = 0
        for (letter in letters) {
            val text = assets().open("lexicon/medical/shards/$letter.tsv")
                .bufferedReader(Charsets.UTF_8).readText()
            for (line in text.lineSequence()) {
                if (line.isBlank()) continue
                val cols = line.split('\t')
                assertEquals(3, cols.size)
                assertEquals(letter, cols[0].first())
                total++
            }
        }
        assertEquals(18749, total)
    }

    @Test fun amxlLeadsWithExactMedicalWordOnly() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            val r = decode(ex, d, "amxl")
            assertEquals("阿莫西林", r.first())
            assertFalse(r.contains("阿莫西林胶囊"))
            assertTrue(d.wholeChoices("amxl", emptyList()).contains("阿莫西林"))
        } finally { d.close() }
    }

    @Test fun uniqueLongAbbreviatedCodeLeads() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            val r = decode(ex, d, "ysejsg")
            assertEquals("盐酸二甲双胍", r.first())
            assertTrue(d.wholeChoices("ysejsg", emptyList()).contains("盐酸二甲双胍"))
        } finally { d.close() }
    }

    @Test fun fullPinyinExactMatchLeads() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            val r = decode(ex, d, "amoxilin")
            assertEquals("阿莫西林", r.first())
            assertTrue(d.wholeChoices("amoxilin", emptyList()).contains("阿莫西林"))
        } finally { d.close() }
    }

    @Test fun prefixCodesNeverRecallMedicalWords() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            // amx / amxlf are fabricated prefixes, not exact codes: no medical word.
            assertFalse(decode(ex, d, "amx").contains("阿莫西林"))
            assertFalse(decode(ex, d, "amxlf").contains("阿莫西林"))
            assertFalse(decode(ex, d, "ysej").contains("盐酸二甲双胍"))
            // Exact lookup itself is exact-only too.
            val lex = MedicalLexicon.Lexicon(
                openShard = { c -> assets().open("lexicon/medical/shards/$c.tsv") })
            assertEquals(listOf("阿莫西林"), lex.lookup("amxl").map { it.word })
            assertEquals(emptyList<String>(), lex.lookup("amx").map { it.word })
            assertEquals(emptyList<String>(), lex.lookup("amxljnx").map { it.word })
        } finally { d.close() }
    }

    @Test fun uniqueFourLetterAbbreviatedCodeDoesNotTakeFirstSeat() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            // abdz -> 阿苯达唑 is unique in the real shard but only 4 letters
            // and not the amxl special case: ordinary head keeps the first seat.
            val r = decode(ex, d, "abdz")
            assertEquals("阿", r.first())
            assertEquals("阿苯达唑", r[1])
            assertTrue(d.wholeChoices("abdz", emptyList()).contains("阿苯达唑"))
        } finally { d.close() }
    }

    @Test fun nonUniqueLongAbbreviatedCodeDoesNotTakeFirstSeat() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            // axlwrg (>=5 letters) is shared by two real rows; neither may
            // impersonate a unique first choice ahead of the ordinary head.
            val r = decode(ex, d, "axlwrg")
            assertEquals("阿", r.first())
            val soft = r.indexOf("阿昔洛韦软膏")
            val cream = r.indexOf("阿昔洛韦乳膏")
            assertTrue(soft > 0 && cream > 0)
            assertTrue(soft < cream) // shard order preserved
            assertTrue(d.wholeChoices("axlwrg", emptyList()).containsAll(listOf("阿昔洛韦软膏", "阿昔洛韦乳膏")))
        } finally { d.close() }
    }

    @Test fun ordinaryRowsAreNeverTruncatedOrReordered() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            // Leading medical insertion keeps every ordinary row, in order.
            val lead = decode(ex, d, "ysejsg")
            assertEquals(listOf("盐酸二甲双胍", "阿", "其他", "多余"), lead)
            // Non-leading insertion also keeps them all, in order.
            val behind = decode(ex, d, "abdz")
            assertEquals(listOf("阿", "阿苯达唑", "其他", "多余"), behind)
        } finally { d.close() }
    }

    @Test fun duplicateOrdinaryRowIsNotRepeated() {
        val lex = MedicalLexicon.Lexicon(openShard = { c ->
            assets().open("lexicon/medical/shards/$c.tsv") })
        val hits = lex.lookup("amxl")
        assertEquals(listOf("阿莫西林"), hits.map { it.word })
        // Ordinary head already the medical word: it keeps the lead, once.
        val ordinary = listOf("阿莫西林", "其他")
        val merged = MedicalLexicon.mergeCombined("amxl", hits, emptyList(), ordinary)
        assertEquals(ordinary, merged)
        assertEquals(1, merged.count { it == "阿莫西林" })
    }

    @Test fun sameCodeIdiomAndMedicalStayDeduplicatedWithMedicalLead() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            // adsq: real rows are medical 昂丹司琼 and idiom 挨打受气,
            // both unique 4-letter 简拼. Neither abbreviated
            // 简拼 displaces the ordinary head; every word appears once and
            // no ordinary row is lost.
            val r = decode(ex, d, "adsq")
            assertEquals("阿", r.first())
            assertEquals(1, r.count { it == "昂丹司琼" })
            assertEquals(1, r.count { it == "挨打受气" })
            assertTrue(r.containsAll(listOf("其他", "多余")))
            assertTrue(d.wholeChoices("adsq", emptyList()).containsAll(listOf("昂丹司琼", "挨打受气")))
        } finally { d.close() }
    }

    @Test fun nonPrimaryLanesNeverRecallMedicalWords() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        fun run(f: java.util.concurrent.CompletableFuture<List<String>>): List<String> {
            ex.drain(); return f.get(3, TimeUnit.SECONDS)
        }
        try {
            assertFalse(run(d.decodeGlide("ysejsg")).contains("盐酸二甲双胍"))
            assertFalse(run(d.decodeVariant("ysejsg")).contains("盐酸二甲双胍"))
            assertFalse(run(d.decodeCorrection("amxl")).contains("阿莫西林"))
            assertFalse(run(d.decodePrefix("amxl")).contains("阿莫西林"))
        } finally { d.close() }
    }

    @Test fun shortCodesNeverTouchTheLexicon() {
        val opened = mutableListOf<Char>()
        val lex = MedicalLexicon.Lexicon(openShard = { c -> opened += c; ByteArrayInputStream(ByteArray(0)) })
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("abb"))
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("ab"))
        assertEquals(emptyList<IdiomLexicon.Entry>(), lex.lookup("a"))
        assertEquals(emptyList<Char>(), opened)
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            assertEquals(listOf("阿", "其他", "多余"), decode(ex, d, "ab"))
            assertFalse(decode(ex, d, "am").contains("阿莫西林"))
        } finally { d.close() }
    }

    @Test fun trailingPunctuationIsPreservedOnMedicalAndOrdinaryRows() {
        val ex = DirectExecutor()
        val d = decoder(ex)
        try {
            val dotted = decode(ex, d, "amxl。")
            assertEquals("阿莫西林。", dotted.first())
            assertTrue(dotted.contains("阿。"))
            // Re-decode the 。 variant last so its menu is the one consulted below.
            assertEquals("阿莫西林.", decode(ex, d, "amxl.").first())
            decode(ex, d, "amxl。")
            assertTrue(d.wholeChoices("amxl。", emptyList()).contains("阿莫西林。"))
        } finally { d.close() }
    }

    @Test fun sourceNoticeAndLicenseNameUpstream() {
        val notice = bundledText("SOURCE-NOTICE.txt")
        assertTrue(notice.contains("https://github.com/thunlp/THUOCL"))
        assertTrue(notice.contains("a30ce79d895d01ab5132a5c74c29703ff7efb4cc"))
        assertTrue(notice.contains("MIT"))
        assertTrue(notice.contains("18749"))
        assertTrue(notice.contains("Copyright (c) 2018 THUNLP"))
        assertTrue(notice.contains("THUOCL_medical.txt"))
        // No local absolute paths masquerading as the upstream source.
        assertFalse(notice.contains("/data-win"))
        assertFalse(notice.contains("med304"))
        val license = assets().open("lexicon/medical/LICENSE-THUOCL.txt")
            .bufferedReader(Charsets.UTF_8).readText()
        assertTrue(license.contains("MIT License"))
        assertTrue(license.contains("Copyright (c) 2018 THUNLP"))
        assertEquals(1063, license.encodeToByteArray().size)
    }

    @Test fun leadsPredicateEncodesTheRecallRules() {
        val one = listOf(IdiomLexicon.Entry("amxl", "amoxilin", "阿莫西林"))
        assertTrue(MedicalLexicon.leads("amxl", one))          // special case
        assertTrue(MedicalLexicon.leads("amoxilin", one))      // full pinyin
        val long = listOf(IdiomLexicon.Entry("ysejsg", "yansuanerjiashuanggua", "盐酸二甲双胍"))
        assertTrue(MedicalLexicon.leads("ysejsg", long))       // unique >=5
        val short = listOf(IdiomLexicon.Entry("abdz", "abendazuo", "阿苯达唑"))
        assertFalse(MedicalLexicon.leads("abdz", short))       // unique <5, not amxl
        val two = listOf(
            IdiomLexicon.Entry("axlwrg", "axiluoweiruangao", "阿昔洛韦软膏"),
            IdiomLexicon.Entry("axlwrg", "axiluoweirugao", "阿昔洛韦乳膏"))
        assertFalse(MedicalLexicon.leads("axlwrg", two))       // >=5 but not unique
        assertFalse(MedicalLexicon.leads("amxl", emptyList()))
        // Prefix query: no hit exists at all, so nothing can lead.
        assertFalse(MedicalLexicon.leads("amx", emptyList()))
    }
}
