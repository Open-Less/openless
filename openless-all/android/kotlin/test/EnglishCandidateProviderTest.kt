package com.openless.app

import android.content.Context
import android.os.Looper
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

/**
 * Real Robolectric coverage for the Rime-free English candidate provider.
 *
 * The provider under test is the production class wired to the real bundled
 * `assets/english-frequency.tsv`, the real SharedPreferences-backed
 * [EnglishUserFrequency] store and the real single-worker
 * [LatestCandidateQuery] queue. No Rime/JNI bridge is installed or faked:
 * under Robolectric `OpenLessRime` cannot initialise its native library, so a
 * passing bundled-lexicon query proves the English path no longer depends on
 * it. Callbacks are posted to the (paused) main looper and learning writes run
 * on the FIFO worker, exactly as in production; helpers below pump that looper
 * while the worker finishes.
 *
 * Verbatim storage (requirements 1-6): the provider returns bundled
 * text exactly as stored (base (w, w); supplement source (text, code)),
 * so `AutoCAD` and `New York` (code NewYork) reach the caller unmangled.
 * Submission applies the REAL production contract in
 * `EnglishAutoText.candidateText` (EnglishAutoText.kt:37-40), which
 * [EnglishAutoText] itself (elsewhere, not in this scratch directory)
 * implements and these assertions encode: capsLock OR a typed prefix
 * of length > 1 that is all-uppercase => `word.uppercase()`; else if
 * the first typed character is uppercase => titlecase the word's first
 * character only (rest unchanged); else the word verbatim. So typed
 * case DOES rewrite candidates at submission (e.g. ("hello","He") ->
 * "Hello", ("AutoCAD","AUTOCAD"/true) -> "AUTOCAD") while lowercase
 * typing leaves even mixed-case candidates verbatim.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class EnglishCandidateProviderTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private val providers = mutableListOf<EnglishCandidateProvider>()

    private fun provider(): EnglishCandidateProvider =
        EnglishCandidateProvider(context).also { providers += it }

    @Before
    fun clearLearningStores() {
        // Same stores EnglishUserFrequency owns. Its frequency cache is a
        // process-wide singleton shared across tests, so clear through the
        // class itself (which invalidates that cache) as well as committing
        // the custom-word store, before any provider is built.
        EnglishUserFrequency(context).clear()
        context.getSharedPreferences("openless_english_custom_words", Context.MODE_PRIVATE)
            .edit().clear().commit()
    }

    @org.junit.After
    fun shutDownProviders() {
        providers.forEach { runCatching { it.shutdown() } }
        providers.clear()
    }

    /** Structural guard: no Rime/JNI type or entry point remains on the provider. */
    @Test
    fun providerDeclaresNoRimeDependency() {
        val clazz = EnglishCandidateProvider::class.java
        val fieldTypes = clazz.declaredFields.map { it.type.name }
        val methodNames = clazz.declaredMethods.map { it.name }
        assertTrue(
            "Rime-typed fields remain: $fieldTypes",
            fieldTypes.none { it.contains("Rime") },
        )
        assertTrue(
            "Rime entry points remain: $methodNames",
            methodNames.none { it.contains("Rime", ignoreCase = true) },
        )
    }

    @Test
    fun bundledLexiconCandidatesAreAvailableWithoutRime() {
        val provider = provider()
        // Frequency order of the shipped asset: th -> the, that, this, ...
        assertEquals(listOf("the", "that", "this"), awaitQuery(provider, "th"))
        // Upper-case typing still matches case-insensitively, and the
        // provider returns the stored text verbatim (lowercase here;
        // any case change happens later, in candidateText at commit).
        assertEquals(listOf("help", "hello", "hell"), awaitQuery(provider, "HEL"))
        // Unknown prefixes degrade to no candidates, not an error.
        // ("th3" is unknown: no stored code starts with it.)
        assertEquals(emptyList<String>(), awaitQuery(provider, "zzqx"))
        // A bundled word is not a user-learned word, so it stays non-removable
        // via the custom-word path (the old rimeKnows contract).
        assertFalse(provider.isCustomWord("hello"))
    }

    @Test
    fun mixedCaseCommitIsLearnedLowercaseAndCandidateSubmitsVerbatim() {
        val provider = provider()
        provider.recordCommit("QwZxTy")

        // Learning is applied on the worker; a later FIFO query must see it.
        val results = awaitQueryUntil(provider, "QW") { it.contains("qwzxty") }
        assertTrue(awaitUntil { provider.isCustomWord("QWZXTY") })
        // The learned custom word itself stays lowercase; bundled supplement
        // proper forms (e.g. "Qwen") may also match "qw" and keep their
        // stored case (candidateText may then rewrite case at commit).
        assertTrue(results.contains("qwzxty"))

        // Real candidateText contract (EnglishAutoText.kt:37-40): a
        // titlecase typed prefix titlecases the word's first char only,
        // an all-uppercase (len > 1) typed prefix or caps lock uppercases
        // the whole word, lowercase typing leaves the word verbatim.
        assertEquals("Qwzxty", EnglishAutoText.candidateText("qwzxty", "Qw", capsLock = false))
        assertEquals("Hello", EnglishAutoText.candidateText("hello", "He", capsLock = false))
        assertEquals("HELLO", EnglishAutoText.candidateText("hello", "HE", capsLock = false))
        assertEquals("HELLO", EnglishAutoText.candidateText("hello", "HE", capsLock = true))
    }

    @Test
    fun knownWordCommittedInCapsDoesNotBecomeCustomButStillLearnsFrequency() {
        val provider = provider()
        repeat(30) { provider.recordCommit("HELL") }

        // "hell" is in the bundled lexicon: frequency learning applies, but it
        // must not be recorded as a removable custom word.
        val results = awaitQueryUntil(provider, "hel") { it.firstOrNull() == "hell" }
        assertEquals("hell", results.first())
        assertFalse(provider.isCustomWord("hell"))
    }

    @Test
    fun forgottenCustomWordIsExcludedFromLaterQueries() {
        val provider = provider()
        provider.recordCommit("qwzxty")
        assertTrue(awaitQueryUntil(provider, "qw") { it.contains("qwzxty") }.contains("qwzxty"))
        assertTrue(awaitUntil { provider.isCustomWord("qwzxty") })

        provider.forgetCustomWord("QWZXTY")
        assertTrue(awaitUntil { !provider.isCustomWord("qwzxty") })
        val after = awaitQueryUntil(provider, "qw") { !it.contains("qwzxty") }
        assertFalse(after.contains("qwzxty"))
    }

    @Test
    fun queryIsAsynchronousAndCallbackIsDeliveredOnMainLooper() {
        val provider = provider()
        val latch = CountDownLatch(1)
        val result = AtomicReference<List<String>>()
        // Returns immediately; the lookup and lexicon load run on the worker
        // and the result is posted to the paused main looper, so nothing has
        // been delivered synchronously on this calling thread.
        provider.queryTopN("th", 3) { result.set(it); latch.countDown() }
        assertNull(result.get())
        awaitLatch(latch)
        assertEquals(listOf("the", "that", "this"), result.get())
    }

    @Test
    fun emptyPrefixCancelsAndReturnsImmediatelyWithoutLearningAnything() {
        val provider = provider()
        var delivered: List<String>? = null
        provider.queryTopN("  ") { delivered = it }
        // Synchronous empty answer on the calling thread; no worker lookup queued.
        assertEquals(emptyList<String>(), delivered)
        // A following real query is unaffected and learning stores stay empty
        // of custom words (no word was ever committed).
        assertEquals(listOf("the", "that", "this"), awaitQuery(provider, "th"))
        assertFalse(provider.isCustomWord("th"))
    }

    @Test
    fun meltSupplementWordsAreAvailableWithoutRime() {
        val provider = provider()
        // Melt words absent from english-frequency.tsv, in every source
        // case/form: lowercase common words, Title-case and ALL-CAPS
        // proper forms, mixed-case forms and space-containing texts.
        // Texts keep the melt form verbatim; matching is by code,
        // case-insensitively; the provider returns text verbatim and
        // EnglishAutoText.candidateText applies its contract at commit.
        assertEquals(listOf("Aaliyah"), awaitQuery(provider, "aal"))
        assertEquals(listOf("abolish"), awaitQuery(provider, "abol"))
        assertEquals(listOf("Kubernetes"), awaitQuery(provider, "kuber"))
        // The verbatim ADHD text's code is also "ADHD": lowercase typing
        // is a case-folded-only match, so the earlier lowercase-code
        // supplement rows (adhere, adherence, adhesion) rank ahead of it.
        assertEquals(listOf("adhere", "adherence", "adhesion"), awaitQuery(provider, "adh"))
        assertTrue(awaitQuery(provider, "adh", limit = 10).contains("ADHD"))
        // Base frequency matches still rank ahead of supplement matches.
        assertEquals(
            listOf("accessible", "accessibility"),
            awaitQuery(provider, "accessib", limit = 2),
        )
        // Real candidateText contract: lowercase typing keeps the stored
        // mixed case, all-caps typing/caps lock uppercases, titlecase
        // typing titlecases only the first character.
        assertEquals("Aaliyah", EnglishAutoText.candidateText("Aaliyah", "aal", capsLock = false))
        assertEquals("AALIYAH", EnglishAutoText.candidateText("Aaliyah", "AAL", capsLock = false))
        assertEquals("AALIYAH", EnglishAutoText.candidateText("AALIYAH", "AAL", capsLock = false))
        assertEquals("ADHD", EnglishAutoText.candidateText("ADHD", "adh", capsLock = false))
        assertEquals("ADHD", EnglishAutoText.candidateText("ADHD", "ADH", capsLock = true))
    }

    @Test
    fun meltSupplementAliasCodesResolveToFullDisplays() {
        val provider = provider()
        // "sep" is a pure-letter alias code for the base word "September";
        // the full display, not the typed alias, is the candidate.
        val sepResults = awaitQuery(provider, "sep", limit = 10)
        // The alias maps to the base frequency word "september" (itself
        // already a match for the "sep" prefix), shown once.
        assertTrue("sep alias missing: $sepResults", sepResults.contains("september"))
        assertTrue("september must appear once: $sepResults", sepResults.count { it == "september" } == 1)
        assertTrue("sep must not surface as its own word: $sepResults", "sep" !in sepResults)
        // The self-code word "sept" (melt supplement) is distinct.
        val septResults = awaitQuery(provider, "sept", limit = 10)
        assertTrue("sept missing: $septResults", septResults.contains("sept"))
    }

    @Test
    fun meltSupplementWordsAreNotCustomWords() {
        val provider = provider()
        // Bundled supplement words follow the base-lexicon contract:
        // committing one learns frequency but never marks it removable.
        repeat(3) { provider.recordCommit("AALiyah") }
        val results = awaitQueryUntil(provider, "aal") { it.contains("Aaliyah") }
        assertTrue(results.contains("Aaliyah"))
        assertFalse(provider.isCustomWord("aaliyah"))
        assertFalse(provider.isCustomWord("ADHD"))
    }

    @Test
    fun mixedCaseAndSpaceContainingMeltFormsArePreservedVerbatim() {
        val provider = provider()
        // Formerly excluded mixed-case forms now surface verbatim under
        // case-insensitive code matching (requirement 2).
        assertEquals(listOf("FedEx"), awaitQuery(provider, "fedex"))
        assertEquals(listOf("APIs"), awaitQuery(provider, "apis"))
        // Code "qBit" is a prefix of both self-codes; both texts kept.
        assertEquals(
            listOf("qBittorrent", "qBittorrent Enhanced Edition"),
            awaitQuery(provider, "qbit", limit = 10),
        )
        assertEquals("FedEx", EnglishAutoText.candidateText("FedEx", "fedex", capsLock = false))
        assertEquals("APIs", EnglishAutoText.candidateText("APIs", "apis", capsLock = false))
        // Titlecase typing titlecases first char only (rest unchanged,
        // here already "F"/"A"), caps lock uppercases the whole word.
        assertEquals("FedEx", EnglishAutoText.candidateText("FedEx", "Fe", capsLock = false))
        assertEquals("FEDEX", EnglishAutoText.candidateText("FedEx", "FEDEX", capsLock = true))
    }

    @Test
    fun properNounsAndSpacelessCodesSurviveVerbatim() {
        val provider = provider()
        // Requirement 1: AutoCAD must not be case-mangled, and the
        // spaceless code NewYork must submit its spaced text, not revert.
        assertEquals(listOf("AutoCAD"), awaitQuery(provider, "autocad"))
        assertEquals(listOf("AutoCAD"), awaitQuery(provider, "AutoCAD"))
        assertEquals(listOf("New York"), awaitQuery(provider, "newy"))
        assertEquals(listOf("New York"), awaitQuery(provider, "NewY"))
        assertEquals(listOf("New York"), awaitQuery(provider, "newyork"))
        // Lowercase typing keeps AutoCAD verbatim; caps lock uppercases
        // it. "New York" (spaced text) is likewise verbatim under
        // lowercase typing and fully uppercased under caps lock.
        assertEquals("AutoCAD", EnglishAutoText.candidateText("AutoCAD", "autocad", capsLock = false))
        assertEquals("AUTOCAD", EnglishAutoText.candidateText("AutoCAD", "AUTOCAD", capsLock = true))
        assertEquals("New York", EnglishAutoText.candidateText("New York", "newy", capsLock = false))
        assertEquals("NEW YORK", EnglishAutoText.candidateText("New York", "NEWY", capsLock = true))
        // Every valid code maps to its original text: hyphenated and
        // numeric codes/texts are preserved too, not filtered to a-z.
        assertEquals(listOf("add-on", "add-ons"), awaitQuery(provider, "add-", limit = 10))
        assertEquals(listOf("a11y", "accessibility"), awaitQuery(provider, "a11y", limit = 10))
    }

    @Test
    fun exactCaseCodeMatchOutranksCaseFoldedMatch() {
        val provider = provider()
        // Requirement 6: code "ADHD" matches typed "ADH" exactly, so its
        // texts lead the supplement tier; lowercase typing is only a
        // case-folded match and the lowercase-code rows lead instead.
        assertEquals("ADHD", awaitQuery(provider, "ADH", limit = 10).first())
        assertEquals("adhere", awaitQuery(provider, "adh", limit = 10).first())
        // Tie-break after tier is bundled file order (deterministic):
        // "ADHD" precedes its same-code long form in the supplement.
        assertTrue(
            awaitQuery(provider, "ADH", limit = 10).indexOf("ADHD") <
                awaitQuery(provider, "ADH", limit = 10)
                    .indexOf("attention deficit hyperactivity disorder"),
        )
        // Base tier still precedes the supplement exact tier: "Auto"
        // exactly prefixes base codes but AutoCAD is supplement-tier, so
        // base matches come first (top-3 are base words).
        val auto = awaitQuery(provider, "Auto", limit = 3)
        assertFalse("AutoCAD must not lead base tier: $auto", auto.first() == "AutoCAD")
    }

    @Test
    fun sameCodeKeepsEveryDistinctText() {
        val provider = provider()
        // Requirement 4: code "hell" carries both the base word "hell"
        // and, in the supplement, the distinct text "he'll"; neither is
        // deduplicated away. Code "ADHD" likewise carries two texts.
        val hell = awaitQuery(provider, "hell", limit = 10)
        assertTrue("hell missing: $hell", "hell" in hell)
        assertTrue("he'll missing: $hell", "he'll" in hell)
        val adhd = awaitQuery(provider, "ADH", limit = 10)
        assertTrue("ADHD missing: $adhd", "ADHD" in adhd)
        assertTrue(
            "long ADHD text missing: $adhd",
            "attention deficit hyperactivity disorder" in adhd,
        )
        // And code "qBit"/"qbit" keeps qBittorrent plus its long form.
        val qbit = awaitQuery(provider, "qbit", limit = 10)
        assertTrue("qBittorrent missing: $qbit", "qBittorrent" in qbit)
    }

    @Test
    fun previouslySuppressedExactAaronAndAiFormsAreBundledNotCustom() {
        val provider = provider()
        // Exact (Aaron, Aaron) and (AI, AI) supplement pairs: their
        // lowercase forms (aaron/ai) are base words, but the verbatim
        // pairs are not in english-frequency.tsv, so they must be
        // bundled supplement entries (1806 such pairs overall).
        // Dedup is by exact text, so base and supplement forms coexist;
        // ordering is simulation-verified over the regenerated assets:
        // for "aaro"/"Aaro" the result is exactly [aaron, Aaron] (base
        // tier first), and for "AI" exactly one "AI" and one "ai" occur
        // within the full 52-candidate match set (top-3 are base words).
        assertEquals(listOf("aaron", "Aaron"), awaitQuery(provider, "aaro"))
        assertEquals(listOf("aaron", "Aaron"), awaitQuery(provider, "Aaro"))
        assertEquals(listOf("aaron", "Aaron"), awaitQuery(provider, "aaron"))
        assertEquals(listOf("aaron", "Aaron"), awaitQuery(provider, "Aaron"))
        assertEquals(listOf("ain", "air", "airport"), awaitQuery(provider, "AI"))
        val aiAll = awaitQuery(provider, "AI", limit = 100)
        assertTrue(aiAll.count { it == "AI" } == 1)
        assertTrue(aiAll.count { it == "ai" } == 1)
        assertTrue(aiAll.indexOf("AI") < aiAll.indexOf("AIDS"))
        val aiLower = awaitQuery(provider, "ai", limit = 100)
        assertTrue(aiLower.count { it == "AI" } == 1)
        assertTrue(aiLower.count { it == "ai" } == 1)
        // Real candidateText contract for these forms: lowercase typing
        // keeps the stored form, titlecase typing titlecases the first
        // character only, all-caps/caps lock uppercases the whole word.
        assertEquals("AI", EnglishAutoText.candidateText("AI", "ai", capsLock = false))
        assertEquals("AI", EnglishAutoText.candidateText("AI", "Ai", capsLock = false))
        assertEquals("AI", EnglishAutoText.candidateText("AI", "AI", capsLock = false))
        assertEquals("AI", EnglishAutoText.candidateText("AI", "AI", capsLock = true))
        assertEquals("Aaron", EnglishAutoText.candidateText("Aaron", "aaron", capsLock = false))
        assertEquals("Aaron", EnglishAutoText.candidateText("Aaron", "Aa", capsLock = false))
        assertEquals("AARON", EnglishAutoText.candidateText("Aaron", "AARON", capsLock = false))
        assertEquals("AARON", EnglishAutoText.candidateText("Aaron", "AARON", capsLock = true))
        assertEquals("aaron", EnglishAutoText.candidateText("aaron", "aaro", capsLock = false))
        assertEquals("Aaron", EnglishAutoText.candidateText("aaron", "Aa", capsLock = false))
        assertEquals("ai", EnglishAutoText.candidateText("ai", "ai", capsLock = false))
        assertEquals("Ai", EnglishAutoText.candidateText("ai", "Ai", capsLock = false))
        assertEquals("AI", EnglishAutoText.candidateText("ai", "AI", capsLock = false))
        // Committing bundled Aaron/AI forms (any case) learns frequency
        // but must never make them removable custom words.
        provider.recordCommit("Aaron")
        provider.recordCommit("AI")
        provider.recordCommit("aaron")
        assertTrue(awaitQueryUntil(provider, "aaro") { it.contains("Aaron") }.contains("Aaron"))
        assertFalse(provider.isCustomWord("aaron"))
        assertFalse(provider.isCustomWord("Aaron"))
        assertFalse(provider.isCustomWord("ai"))
        assertFalse(provider.isCustomWord("AI"))
    }

    @Test
    fun emptyAndControlCharacterPrefixesReturnNoCandidates() {
        val provider = provider()
        // Requirement 5 guard at the query boundary: empty and
        // control-char-containing prefixes never match stored entries.
        var delivered: List<String>? = null
        provider.queryTopN("\u0001th") { delivered = it }
        assertEquals(emptyList<String>(), delivered)
        assertEquals(emptyList<String>(), awaitQuery(provider, "th\u0003"))
    }

    @Test
    fun fullyCodedRemainderCandidatesEnterTopTenWithoutDisplacingFirstThree() {
        val provider = provider()
        // Original order (base tier, case tier, index; no learning score
        // differences in this cleared store) keeps its first three fixed;
        // any fully folded-coded text among the remainder may move ahead
        // of the rest of the remainder, into the top ten at limit=10.
        val cases = listOf(
            "abs" to listOf("absolutely", "absolute", "absurd"),
            "ann" to listOf("anna", "annie", "announcer"),
            "ai" to listOf("ain", "air", "airport"),
            "newyork" to listOf("New York"),
        )
        for ((prefix, expectedHead) in cases) {
            val results = awaitQuery(provider, prefix, limit = 10)
            assertEquals("head for $prefix: $results", expectedHead, results.take(3))
            assertTrue(
                "fully coded target for $prefix in top10: $results",
                results.any { it.equals(prefix, ignoreCase = true) ||
                    (prefix == "newyork" && it == "New York") },
            )
        }
        // The rejected global-exact behaviour stays rejected: under "th"
        // the head is unchanged and "the" is not passed by "th".
        assertEquals(
            listOf("the", "that", "this"),
            awaitQuery(provider, "th", limit = 10).take(3),
        )
        assertEquals("help", awaitQuery(provider, "hel", limit = 10).first())
    }

    private fun awaitQuery(
        provider: EnglishCandidateProvider,
        prefix: String,
        limit: Int = 3,
    ): List<String> {
        val latch = CountDownLatch(1)
        val result = AtomicReference<List<String>>()
        provider.queryTopN(prefix, limit) { result.set(it); latch.countDown() }
        awaitLatch(latch)
        val value = result.get()
        assertNotNull("no callback for prefix=$prefix", value)
        return value
    }

    /** Learning runs on the FIFO worker, so poll fresh queries until visible. */
    private fun awaitQueryUntil(
        provider: EnglishCandidateProvider,
        prefix: String,
        predicate: (List<String>) -> Boolean,
    ): List<String> {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        var last: List<String> = emptyList()
        while (System.nanoTime() < deadline) {
            last = awaitQuery(provider, prefix)
            if (predicate(last)) return last
            Thread.sleep(10)
        }
        fail("prefix=$prefix never satisfied predicate; last=$last")
        return last
    }

    private fun awaitUntil(predicate: () -> Boolean): Boolean {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (System.nanoTime() < deadline) {
            if (predicate()) return true
            ShadowLooper.idleMainLooper()
            Thread.sleep(10)
        }
        return predicate()
    }

    private fun awaitLatch(latch: CountDownLatch) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (System.nanoTime() < deadline) {
            ShadowLooper.idleMainLooper()
            if (latch.await(20, TimeUnit.MILLISECONDS)) return
        }
        // One last pump in case delivery raced the deadline check.
        ShadowLooper.idleMainLooper()
        if (!latch.await(1, TimeUnit.SECONDS)) fail("callback never delivered on main looper")
    }

    @Suppress("unused")
    private fun mainLooper() = Looper.getMainLooper()
}
