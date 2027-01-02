package com.openless.app

import android.content.Context
import kotlin.math.exp
import kotlin.math.ln

/** Local English word usage and custom-word frequency store. */
internal class EnglishUserFrequency(context: Context) {
    private val preferences = context.applicationContext.getSharedPreferences(STORE, Context.MODE_PRIVATE)
    private val customWordsPrefs = context.applicationContext.getSharedPreferences(CUSTOM_STORE, Context.MODE_PRIVATE)
    private val cache = FrequencyStampCache.of(context, STORE)

    @Volatile
    private var approxSize = -1

    fun score(word: String, now: Long = System.currentTimeMillis()): Double {
        val stamp = cache.get(key(word)) ?: return 0.0
        val ageDays = ((now - stamp.lastUsedMs).coerceAtLeast(0L)).toDouble() / MILLIS_PER_DAY
        return ln(1.0 + stamp.count) * COUNT_WEIGHT + exp(-ageDays / RECENCY_HALF_LIFE_DAYS) * RECENCY_WEIGHT
    }

    fun record(word: String) {
        if (word.isBlank()) return
        val entryKey = key(word)
        val isNewEntry = !preferences.contains(entryKey)
        val count = (cache.get(entryKey)?.count ?: 0) + 1
        val now = System.currentTimeMillis()
        preferences.edit().putString(entryKey, "$count,$now").apply()
        cache.put(entryKey, FrequencyStampCache.Stamp(count, now))
        if (isNewEntry) {
            val size = resolvedSize() + 1
            approxSize = size
            if (size > MAX_ENTRIES) trimIfNeeded()
        }
    }

    fun clear() {
        preferences.edit().clear().apply()
        cache.invalidate()
        approxSize = 0
    }

    fun size(): Int = resolvedSize()

    fun capacity(): Int = MAX_ENTRIES

    private fun resolvedSize(): Int {
        val cached = approxSize
        if (cached >= 0) return cached
        val size = preferences.all.size
        approxSize = size
        return size
    }

    fun addCustomWord(rawWord: String): Boolean {
        val word = normalize(rawWord)
        if (word.isEmpty() || word.length > MAX_CUSTOM_WORD_LENGTH) return false
        if (customWordsPrefs.contains(word)) return false
        customWordsPrefs.edit().putBoolean(word, true).apply()
        return true
    }

    fun removeCustomWord(rawWord: String) {
        customWordsPrefs.edit().remove(normalize(rawWord)).apply()
    }

    fun hasCustomWord(rawWord: String): Boolean = customWordsPrefs.contains(normalize(rawWord))

    fun customWords(): Set<String> = customWordsPrefs.all.keys

    private fun normalize(word: String): String = word.trim().lowercase()

    private fun key(word: String) = normalize(word)

    private fun trimIfNeeded() {
        val all = preferences.all
        approxSize = all.size
        if (all.size <= MAX_ENTRIES) return
        val removeCount = all.size - MAX_ENTRIES
        val oldest = all.entries
            .sortedBy { it.value.toString().substringAfterLast(',').toLongOrNull() ?: 0L }
            .take(removeCount)
        preferences.edit().apply {
            oldest.forEach { remove(it.key) }
        }.apply()
        approxSize = all.size - oldest.size
    }

    private companion object {
        const val STORE = "openless_english_frequency"
        const val CUSTOM_STORE = "openless_english_custom_words"
        const val MAX_ENTRIES = 3000
        const val MAX_CUSTOM_WORD_LENGTH = 40
        const val MILLIS_PER_DAY = 86_400_000L
        const val RECENCY_HALF_LIFE_DAYS = 30.0
        const val COUNT_WEIGHT = 80.0
        const val RECENCY_WEIGHT = 24.0
    }
}
