package com.openless.app

import java.io.InputStream
import java.util.LinkedHashMap

/**
 * Static idiom (成语) lexicon from THUOCL, MIT License Copyright (c) 2018 THUNLP.
 * See assets/lexicon/idiom/LICENSE-THUOCL.txt and SOURCE-NOTICE.txt (copied verbatim).
 *
 * Shard TSV: exactly 3 TAB columns per row:
 *   1 initial_code  简拼 (per-syllable first letter, len == word char count)
 *   2 fullpinyin    full pinyin, toneless lowercase (first letter = shard key)
 *   3 word          Han idiom text
 *
 * Minimal by design: only exact full-pinyin or exact 简拼 (>=4 letters) lookup.
 * Sharding is by first letter of the code; a leading letter that differs between
 * the 简拼 (first syllable's initial) and the 全拼 (first syllable's first letter)
 * is identical by construction, so one shard serves both code forms.
 * Loading happens lazily one shard at a time from the caller's lane (the decoder
 * always calls [lookup] from its existing Rime queue lane, never the UI thread);
 * cached shards live in an access-order LRU bounded to [MAX_CACHED_SHARDS].
 *
 * This object is pure logic only: the caller injects how a shard `InputStream`
 * is obtained (see [Lexicon] `openShard`). No bundled-directory probing or
 * other test/desktop file access lives here; tests that need files on disk
 * supply their own opener.
 */
object IdiomLexicon {

    /** One parsed shard row. */
    data class Entry(val initialCode: String, val fullPinyin: String, val word: String)

    const val MAX_CACHED_SHARDS = 8
    const val MIN_CODE_LETTERS = 4

    /**
     * Fault-tolerant shard parse: blank lines, rows with !=3 columns (a 4th `1`
     * column in priority.tsv style rows is tolerated, other widths/flags skipped),
     * empty fields, non-[a-z] codes and exact duplicates are skipped.
     * Never throws on bad rows.
     */
    fun parseShard(lines: Sequence<String>): List<Entry> {
        val seen = LinkedHashSet<Triple<String, String, String>>()
        val out = ArrayList<Entry>()
        for (raw in lines) {
            val line = raw.removeSuffix("\r")
            if (line.isBlank()) continue
            val cols = line.split('\t')
            if (cols.size != 3 && cols.size != 4) continue
            if (cols.size == 4 && cols[3].trim() != "1") continue
            val (code, full, word) = Triple(cols[0].trim(), cols[1].trim(), cols[2].trim())
            if (code.isEmpty() || full.isEmpty() || word.isEmpty()) continue
            if (code.any { it !in 'a'..'z' } || full.any { it !in 'a'..'z' }) continue
            if (code.length != word.length) continue
            if (!seen.add(Triple(code, full, word))) continue
            out.add(Entry(code, full, word))
        }
        return out
    }

    fun parseShardText(text: String): List<Entry> = parseShard(text.lineSequence())

    /**
     * Same-code placement: an exact 简拼 idiom must never displace the ordinary
     * first row for the same typed code, so the ordinary head stays first and
     * the idiom rows follow immediately after it (front of the strip, not last).
     * An exact full-pinyin hit is the canonical spelling of the idiom itself and
     * leads. With no ordinary row the idiom leads. Text already present keeps
     * its earlier position. Pure function of the inputs; the caller decides
     * whether a lexicon lookup is allowed at all (primary, non-glide, long code).
     */
    fun mergeWithOrdinaryHead(code: String, hits: List<Entry>, ordinary: List<String>, suffix: String = ""): List<String> {
        if (hits.isEmpty()) return ordinary
        val clean = code.replace("'", "").lowercase()
        val fullPinyinHits = hits.filter { it.fullPinyin == clean }.map { it.word + suffix }
        val abbreviatedHits = hits.filter { it.fullPinyin != clean }.map { it.word + suffix }
        return if (fullPinyinHits.isNotEmpty() || ordinary.isEmpty()) {
            (fullPinyinHits + abbreviatedHits + ordinary).distinct()
        } else (listOf(ordinary.first()) + abbreviatedHits + ordinary.drop(1)).distinct()
    }

    /** Access-order LRU holding at most [maxShards] shards; the eldest (least
     * recently used) shard is evicted on overflow. */
    class ShardCache(private val maxShards: Int = MAX_CACHED_SHARDS) {
        private val map = object : LinkedHashMap<Char, List<Entry>>(16, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Char, List<Entry>>): Boolean =
                size > maxShards
        }

        @Synchronized fun get(letter: Char): List<Entry>? = map[letter]
        // Empty results (null/exception/all-blank loads) are never cached, so a
        // later lookup retries the underlying shard instead of hitting a poisoned entry.
        @Synchronized fun put(letter: Char, entries: List<Entry>) { if (entries.isNotEmpty()) map[letter] = entries }
        @Synchronized fun shardCount(): Int = map.size
        @Synchronized fun cachedLetters(): Set<Char> = map.keys.toSet()
        @Synchronized fun clear() = map.clear()
    }

    /**
     * Shard-by-first-letter lexicon. [lookup] loads at most the single shard
     * keyed by the code's first letter on first use and then serves exact
     * matches only: `code == fullPinyin` (full pinyin) or `code == initialCode`
     * (简拼). Codes shorter than [MIN_CODE_LETTERS] letters never touch the
     * lexicon, nor do codes that are not plain `a-z`. Callers must invoke
     * [lookup] on a background lane — the decoder does so from its existing
     * Rime queue lane.
     */
    class Lexicon(
        private val openShard: (Char) -> InputStream?,
        val cache: ShardCache = ShardCache(),
    ) {
        private val loadLock = Any()

        /** Exact match only. Hits keep shard (source-table) order; duplicate
         * words are collapsed keeping the first occurrence. */
        fun lookup(code: String): List<Entry> {
            val clean = code.replace("'", "").lowercase()
            if (clean.length < MIN_CODE_LETTERS || clean.any { it !in 'a'..'z' }) return emptyList()
            val letter = clean.first()
            val shard = cache.get(letter) ?: synchronized(loadLock) {
                cache.get(letter) ?: try {
                    openShard(letter)?.bufferedReader(Charsets.UTF_8)?.useLines { parseShard(it) } ?: emptyList()
                } catch (_: Exception) {
                    emptyList()
                }.also { if (it.isNotEmpty()) cache.put(letter, it) }
            }
            if (shard.isEmpty()) return emptyList()
            val seen = HashSet<String>()
            val out = ArrayList<Entry>()
            for (e in shard) {
                if ((e.fullPinyin == clean || e.initialCode == clean) && seen.add(e.word)) out.add(e)
            }
            return out
        }

    }
}
