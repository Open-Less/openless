package com.openless.app

import java.io.InputStream

/**
 * Static medical lexicon from THUOCL, MIT License Copyright (c) 2018 THUNLP.
 * See assets/lexicon/medical/LICENSE-THUOCL.txt and SOURCE-NOTICE.txt.
 *
 * Reuses [IdiomLexicon]'s three-column shard parsing, access-order LRU shard
 * cache and exact-match lookup, but on its own independent [Lexicon] instance
 * pointing at assets/lexicon/medical/shards/. Loading stays lazy and
 * single-shard: both candidate workers share a bounded cache, with no preload.
 *
 * Recall rules (exact matches only; prefix queries never recall a word):
 *  - an exact full-pinyin hit leads, as with idioms;
 *  - an exact 简拼 hit leads only when it is unique for the code and either
 *    at least 5 letters long or the verified special case `amxl`
 *    (阿莫西林, unique in the medical subset despite longer amxl* words);
 *  - a non-unique 简拼 hit, or a unique short 简拼 hit below 5 letters
 *    (amxl excepted), never displaces the ordinary first row: it follows
 *    immediately after that head, in shard order.
 * Ordinary rows are never truncated or reordered by the merge; duplicates
 * keep their earliest position.
 */
object MedicalLexicon {

    /** The one verified sub-5-letter 简拼 code allowed to lead: amxl -> 阿莫西林. */
    const val LEADING_SHORT_CODE = "amxl"

    /** Independent medical lexicon instance; delegates shard parsing/caching
     * and exact lookup to [IdiomLexicon] (same 3-column TSV format). */
    class Lexicon(
        openShard: (Char) -> InputStream?,
        cache: IdiomLexicon.ShardCache = IdiomLexicon.ShardCache(),
    ) {
        private val delegate = IdiomLexicon.Lexicon(openShard, cache)
        val shardCache: IdiomLexicon.ShardCache get() = delegate.cache

        /** Exact full-pinyin or exact 简拼 match only; codes with fewer than
         * [IdiomLexicon.MIN_CODE_LETTERS] letters never touch the shard. */
        fun lookup(code: String): List<IdiomLexicon.Entry> = delegate.lookup(code)

        // The native strip has one promotion slot. Leave ambiguous spellings,
        // short homophones and explicit syllable boundaries to the native ranker.
        fun nativeLeader(code: String): String? {
            if (code.any { it !in 'a'..'z' }) return null
            val hits = lookup(code)
            val hit = hits.singleOrNull() ?: return null
            return hit.word.takeIf { it.length >= 3 && leads(code, hits) }
        }
    }

    private fun cleaned(code: String): String =
        code.replace("'", "").filter { it in 'a'..'z' }.lowercase()

    /** Whether the medical hits may take the first seat for [code]. */
    fun leads(code: String, hits: List<IdiomLexicon.Entry>): Boolean {
        if (hits.isEmpty()) return false
        val clean = cleaned(code)
        if (hits.any { it.fullPinyin == clean }) return true
        if (hits.size != 1) return false
        val hit = hits[0]
        if (hit.initialCode != clean || hit.fullPinyin == clean) return false
        return clean.length >= 5 || clean == LEADING_SHORT_CODE
    }

    /** Full-pinyin words first (in shard order), then 简拼 words; each word
     * once, re-attached with [suffix]. Mirrors [IdiomLexicon]'s grouping. */
    private fun orderedWords(clean: String, hits: List<IdiomLexicon.Entry>, suffix: String): List<String> {
        val full = hits.filter { it.fullPinyin == clean }.map { it.word + suffix }
        val abbreviated = hits.filter { it.fullPinyin != clean }.map { it.word + suffix }
        return (full + abbreviated).distinct()
    }

    /**
     * Merge medical + idiom hits around the ordinary rows.
     *
     * Order: a leading medical block first; then a leading idiom block
     * (exact full-pinyin, or any idiom when there is no ordinary row —
     * the pre-existing [IdiomLexicon.mergeWithOrdinaryHead] behaviour);
     * then the ordinary head; then any non-leading medical words; then any
     * non-leading idiom words; then the remaining ordinary rows in their
     * original order. Every input word appears at most once and no ordinary
     * row is dropped.
     */
    fun mergeCombined(
        code: String,
        medicalHits: List<IdiomLexicon.Entry>,
        idiomHits: List<IdiomLexicon.Entry>,
        ordinary: List<String>,
        suffix: String = "",
    ): List<String> {
        if (medicalHits.isEmpty() && idiomHits.isEmpty()) return ordinary
        val clean = cleaned(code)
        val medicalWords = orderedWords(clean, medicalHits, suffix)
        val idiomWords = orderedWords(clean, idiomHits, suffix)
        val medicalLeads = leads(code, medicalHits)
        val idiomLeads = idiomHits.any { it.fullPinyin == clean } || ordinary.isEmpty()
        val out = ArrayList<String>()
        fun add(words: List<String>) {
            for (word in words) if (word !in out) out.add(word)
        }
        if (medicalLeads) add(medicalWords)
        if (idiomLeads) add(idiomWords)
        if (ordinary.isNotEmpty()) add(listOf(ordinary.first()))
        if (!medicalLeads) add(medicalWords)
        if (!idiomLeads) add(idiomWords)
        if (ordinary.size > 1) add(ordinary.drop(1))
        return out
    }
}
