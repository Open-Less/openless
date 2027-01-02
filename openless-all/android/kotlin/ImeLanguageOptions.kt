package com.openless.app

import android.content.Context
import android.content.SharedPreferences
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets
import java.util.UUID

internal fun Context.imeOptions(): SharedPreferences = getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)

internal data class ImeModelLayers(val l2: Boolean, val l3: Boolean) {
    companion object {
        const val LIGHT = "ime_model_l2"
        const val GENERATE = "ime_model_l3"
        fun read(prefs: SharedPreferences) = ImeModelLayers(prefs.getBoolean(LIGHT, true), prefs.getBoolean(GENERATE, false))
    }

    // Greedy two-step generation over the local conditional word model. Never auto-commit.
    fun predict(before: String, next: (String) -> List<String>): List<String> {
        if (!l2 && !l3) return emptyList()
        val first = next(before)
        val base = if (l2) first else emptyList()
        if (!l3) return base
        val seed = first.firstOrNull(RimePrediction::word) ?: return base
        val tail = runCatching { next(RimePrediction.append(before, seed)) }.getOrNull()
            ?.firstOrNull { it != seed && RimePrediction.word(it) } ?: return base
        return (base.take(1) + (seed + tail) + base.drop(1)).distinct()
    }
}

internal object ImeLocalTerms {
    const val CUSTOM = "ime_local_terms"
    const val HOT = "ime_local_hot_terms"
    data class Pack(val key: String, val zh: String, val en: String, val words: Map<String, String>)
    val packs = listOf(
        Pack("ime_terms_it", "IT", "IT", mapOf("yunjisuan" to "云计算", "shujuku" to "数据库", "bianyiqi" to "编译器", "fenbushi" to "分布式", "shenjingwangluo" to "神经网络")),
        Pack("ime_terms_medical", "医学", "Medicine", mapOf("xindiantu" to "心电图", "hecigongzhen" to "核磁共振", "yidaosu" to "胰岛素", "gaoxueya" to "高血压", "linchuang" to "临床")),
        Pack("ime_terms_law", "法律", "Law", mapOf("minfadian" to "民法典", "susong" to "诉讼", "zhongcai" to "仲裁", "weiyuejin" to "违约金", "susongshixiao" to "诉讼时效")),
        Pack("ime_terms_finance", "财经", "Finance", mapOf("zichanfuzhaibiao" to "资产负债表", "xianjinliu" to "现金流", "shiyinglv" to "市盈率", "zhaiquan" to "债券", "liudongxing" to "流动性"))
    )

    enum class OptionalPackCategory(val zh: String, val en: String) {
        WORK("工作", "Work"),
        TECHNOLOGY("工程技术", "Technology"),
        LEARNING("医学与教育", "Health and education"),
        CREATIVE("创作", "Creative"),
        LIFESTYLE("生活", "Lifestyle"),
    }

    data class OptionalPack(val id: String, val category: OptionalPackCategory, val zh: String, val en: String)

    // Single source for downloadable pack ids, labels and UI categories.
    val optionalPacks = listOf(
        OptionalPack("software", OptionalPackCategory.TECHNOLOGY, "软件", "Software"),
        OptionalPack("photography", OptionalPackCategory.CREATIVE, "摄影", "Photography"),
        OptionalPack("medical", OptionalPackCategory.LEARNING, "医学扩展", "Medical extension"),
        OptionalPack("machinery", OptionalPackCategory.TECHNOLOGY, "机械", "Machinery"),
        OptionalPack("office", OptionalPackCategory.WORK, "办公", "Office"),
        OptionalPack("accounting", OptionalPackCategory.WORK, "财会", "Accounting"),
        OptionalPack("law", OptionalPackCategory.WORK, "法律", "Law"),
        OptionalPack("education", OptionalPackCategory.LEARNING, "教育", "Education"),
        OptionalPack("automotive", OptionalPackCategory.TECHNOLOGY, "汽车", "Automotive"),
        OptionalPack("electrical", OptionalPackCategory.TECHNOLOGY, "电气", "Electrical"),
        OptionalPack("construction", OptionalPackCategory.TECHNOLOGY, "建筑", "Construction"),
        OptionalPack("digital", OptionalPackCategory.TECHNOLOGY, "数码", "Digital"),
        OptionalPack("music", OptionalPackCategory.CREATIVE, "音乐", "Music"),
        OptionalPack("sports", OptionalPackCategory.LIFESTYLE, "运动", "Sports"),
        OptionalPack("cooking", OptionalPackCategory.LIFESTYLE, "烹饪", "Cooking"),
        OptionalPack("travel", OptionalPackCategory.LIFESTYLE, "旅行", "Travel"),
    )

    private val entry = Regex("([a-z]{1,64})[ \\t]+([\\p{IsHan}]{1,24})")
    fun parse(text: String): Set<String> {
        require(text.length <= 32768)
        val rows = text.lineSequence().map(String::trim).filter(String::isNotEmpty).map { line ->
            val (code, word) = requireNotNull(entry.matchEntire(line)).destructured
            "$code\t$word"
        }.toSet()
        require(rows.size <= 500)
        return rows
    }

    // Optional installed packs, independent of the built-in packs above and
    // of the personal CUSTOM/HOT lists: installing or toggling one never
    // rewrites the others. Ids are the wire ids in the OPENLESS1 header.
    // The "medical" pack is the downloadable medical extension; it is
    // isolated by its own ime_pack_medical keys and the ime_terms_medical
    // built-in preset above remains untouched and independently switchable.
    private val packIds = optionalPacks.mapTo(linkedSetOf()) { it.id }

    // "lue" is the regular v-spelling of the complete syllable lü written
    // "lv" in ImePinyinPrior's table, which omits it outright ("lv"/"lve"
    // are present). Professional packs use it (e.g. ce lue = strategy);
    // without this allowance the whole pack would be rejected.
    private val PACK_EXTRA_SYLLABLES = setOf("lue")
    private fun packSyllableComplete(syllable: String) =
        syllable in PACK_EXTRA_SYLLABLES || ImePinyinPrior.complete(syllable)
    private const val PACK_MAX_BYTES = 65536
    private const val PACK_MAX_ROWS = 500
    private const val PACK_HEADER = "OPENLESS1"

    private fun packDataKey(id: String) = "ime_pack_$id"
    private fun packEnabledKey(id: String) = "ime_pack_${id}_enabled"
    private fun packRevKey(id: String) = "ime_pack_${id}_rev"
    private fun packVersionKey(id: String) = "ime_pack_${id}_version"

    private fun requirePackId(id: String) {
        require(id in packIds) { "Unknown pack id" }
    }

    /**
     * Parses and installs one OPENLESS1 pack: a strict UTF-8 TSV whose first
     * line is `OPENLESS1<TAB>` followed by a registered optional pack id, and whose remaining lines
     * are `<space-separated toneless lowercase syllables><TAB><Han word>`.
     * Every row is fully validated before anything is stored; any violation
     * throws [IllegalArgumentException] and leaves prefs untouched. On
     * success the pack replaces only its own key, is enabled in the same
     * apply(), and the installed row count is returned.
     */
    fun installPack(prefs: SharedPreferences, bytes: ByteArray): Int {
        require(bytes.size <= PACK_MAX_BYTES) { "Pack too large" }
        val text = try {
            StandardCharsets.UTF_8.newDecoder()
                .onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT)
                .decode(ByteBuffer.wrap(bytes)).toString()
        } catch (error: CharacterCodingException) {
            throw IllegalArgumentException("Pack is not strict UTF-8", error)
        }
        val split = text.split('\n')
        val lines = split.map { it.removeSuffix("\r") }
        val body = if (text.endsWith("\n")) lines.dropLast(1) else lines
        require(body.isNotEmpty()) { "Empty pack" }
        val header = body.first().split('\t')
        require(header.size == 2 && header[0] == PACK_HEADER) { "Bad pack header" }
        val id = header[1]
        require(id in packIds) { "Unknown pack id" }
        val dataLines = body.drop(1)
        require(dataLines.size in 1..PACK_MAX_ROWS) { "Bad pack row count" }
        val seen = HashSet<String>()
        val rows = ArrayList<String>(dataLines.size)
        for (line in dataLines) {
            val parts = line.split('\t')
            require(parts.size == 2) { "Bad pack row" }
            val syllables = parts[0].split(' ')
            val word = parts[1]
            require(syllables.size in 2..12) { "Bad syllable count" }
            require(syllables.all { syllable ->
                syllable.isNotEmpty() && syllable.all { it in 'a'..'z' } &&
                    packSyllableComplete(syllable)
            }) { "Bad syllable" }
            val charCount = word.codePointCount(0, word.length)
            require(charCount in 2..12) { "Bad word length" }
            require(word.codePoints().allMatch {
                Character.UnicodeScript.of(it) == Character.UnicodeScript.HAN
            }) { "Word is not Han" }
            require(syllables.size == charCount) { "Syllable/character mismatch" }
            require(seen.add(syllables.joinToString(""))) { "Duplicate pack entry" }
            rows.add("${parts[0]}\t$word")
        }
        prefs.edit()
            .putStringSet(packDataKey(id), rows.toSet())
            .putBoolean(packEnabledKey(id), true)
            .putInt(packRevKey(id), prefs.getInt(packRevKey(id), 0) + 1)
            .putString(packVersionKey(id), UUID.randomUUID().toString())
            .apply()
        invalidatePackCache(prefs)
        return rows.size
    }

    fun packCount(prefs: SharedPreferences, id: String): Int {
        requirePackId(id)
        return prefs.getStringSet(packDataKey(id), emptySet()).orEmpty().size
    }

    fun packEnabled(prefs: SharedPreferences, id: String): Boolean {
        requirePackId(id)
        return prefs.getBoolean(packEnabledKey(id), false)
    }

    fun setPackEnabled(prefs: SharedPreferences, id: String, enabled: Boolean) {
        requirePackId(id)
        if (prefs.getBoolean(packEnabledKey(id), false) == enabled) return
        prefs.edit().putBoolean(packEnabledKey(id), enabled)
            .putInt(packRevKey(id), prefs.getInt(packRevKey(id), 0) + 1)
            .putString(packVersionKey(id), UUID.randomUUID().toString())
            .apply()
        invalidatePackCache(prefs)
    }

    // Lookup indexes over enabled packs are rebuilt only after pack changes.
    // Per-keystroke lookup checks a generation and reads the cached maps.
    // Ambiguous codes across packs remain excluded from all indexes.
    private class PackLookupCache {
        val lock = Any()
        val revision = java.util.concurrent.atomic.AtomicLong(0L)
        @Volatile var builtRevision = -1L
        @Volatile var full: Map<String, String> = emptyMap()
        @Volatile var jianpin: Map<String, String> = emptyMap()
        @Volatile var firstFull: Map<String, String> = emptyMap()
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (key == null || key.startsWith("ime_pack_")) revision.incrementAndGet()
        }
    }

    // Single volatile holder so the prefs/cache pairing is published atomically.
    private class PackCacheSlot(val prefs: SharedPreferences, val cache: PackLookupCache)

    private val packCacheLock = Any()
    private val packCaches = java.util.WeakHashMap<SharedPreferences, PackLookupCache>()
    @Volatile private var lastPackCacheSlot: PackCacheSlot? = null

    private fun packCache(prefs: SharedPreferences): PackLookupCache {
        lastPackCacheSlot?.let { if (it.prefs === prefs) return it.cache }
        synchronized(packCacheLock) {
            lastPackCacheSlot?.let { if (it.prefs === prefs) return it.cache }
            val cache = packCaches[prefs] ?: PackLookupCache().also {
                packCaches[prefs] = it
                prefs.registerOnSharedPreferenceChangeListener(it.listener)
            }
            lastPackCacheSlot = PackCacheSlot(prefs, cache)
            return cache
        }
    }

    private fun invalidatePackCache(prefs: SharedPreferences) {
        val cached = lastPackCacheSlot?.takeIf { it.prefs === prefs }?.cache
            ?: synchronized(packCacheLock) { packCaches[prefs] }
        cached?.revision?.incrementAndGet()
    }

    private fun packWordFor(prefs: SharedPreferences, code: String): String? {
        val cache = packCache(prefs)
        if (cache.builtRevision != cache.revision.get()) {
            synchronized(cache.lock) {
                while (cache.builtRevision != cache.revision.get()) {
                    val revision = cache.revision.get()
                    val fullWords = HashMap<String, MutableSet<String>>()
                    val jianpinWords = HashMap<String, MutableSet<String>>()
                    val firstFullWords = HashMap<String, MutableSet<String>>()
                    for (id in packIds) {
                        if (!prefs.getBoolean(packEnabledKey(id), false)) continue
                        for (row in prefs.getStringSet(packDataKey(id), emptySet()).orEmpty()) {
                            val tab = row.indexOf('\t')
                            if (tab <= 0) continue
                            val word = row.substring(tab + 1)
                            if (word.isEmpty()) continue
                            val syllables = row.substring(0, tab).split(' ')
                            if (syllables.any { !packSyllableComplete(it) }) continue
                            if (word.codePointCount(0, word.length) != syllables.size) continue
                            val joined = syllables.joinToString("")
                            fullWords.getOrPut(joined) { mutableSetOf() }.add(word)
                            if (syllables.size >= 3) {
                                val jianpin = syllables.joinToString("") { it.substring(0, 1) }
                                jianpinWords.getOrPut(jianpin) { mutableSetOf() }.add(word)
                                val firstFull = syllables[0] +
                                    syllables.drop(1).joinToString("") { it.substring(0, 1) }
                                firstFullWords.getOrPut(firstFull) { mutableSetOf() }.add(word)
                            }
                        }
                    }
                    cache.full = fullWords.filterValues { it.size == 1 }.mapValues { it.value.first() }
                    cache.jianpin = jianpinWords.filterValues { it.size == 1 }.mapValues { it.value.first() }
                    cache.firstFull = firstFullWords.filterValues { it.size == 1 }.mapValues { it.value.first() }
                    cache.builtRevision = revision
                }
            }
        }
        return cache.full[code] ?: cache.jianpin[code] ?: cache.firstFull[code]
    }

    fun hitWord(prefs: SharedPreferences, input: String): String? =
        input.replace("'", "").takeIf { it.isNotEmpty() }?.let { packWordFor(prefs, it) }

    fun merge(prefs: SharedPreferences, input: String, native: List<String>): List<String> {
        val code = input.replace("'", "")
        if (code.isEmpty()) return native
        val terms = sequenceOf(CUSTOM, HOT).flatMap { prefs.getStringSet(it, emptySet()).orEmpty().asSequence() }
            .filter { it.startsWith("$code\t") }.map { it.substringAfter('\t') }.sorted().take(5).toMutableList()
        packs.forEach { pack -> if (prefs.getBoolean(pack.key, false)) pack.words[code]?.let(terms::add) }
        val packWord = packWordFor(prefs, code)
        if (terms.isEmpty() && packWord == null) return native
        val promoted = terms.distinct().filterNot { it == native.firstOrNull() }
        // Local terms append at the tail; the final menu is then ordered
        // strictly long-to-short by the caller, so a short custom term
        // never lands ahead of a longer native phrase.
        val merged = native + promoted.filterNot { it in native }
        if (packWord == null) return merged
        if (packWord == native.firstOrNull())
            return merged.filterIndexed { index, value -> value != packWord || index == 0 }
        // Preserve the first native row even if the pack word already occurs
        // later in the menu. Move that occurrence instead of duplicating it.
        return merged.filterNot { it == packWord }.toMutableList().apply {
            add(if (native.isEmpty()) 0 else 1, packWord)
        }
    }
}
