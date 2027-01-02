package com.openless.app

import android.content.Context
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject
import java.text.Normalizer

/** Separate from learned Rime data. Only explicit saves enter this dictionary. */
internal class ImeQuickPhrases(context: Context) {
    data class Entry(val text: String, val pinned: Boolean = false)
    private val prefs = context.getSharedPreferences("ime_saved_phrases", Context.MODE_PRIVATE)
    private val entriesKey = "entries"

    fun snapshot(): String? = prefs.getString(entriesKey, null)

    fun entries(data: String? = snapshot()): List<Entry> {
        if (data == null) return emptyList()
        return runCatching {
            val array = JSONArray(data)
            List(array.length()) { i ->
                val obj = array.getJSONObject(i)
                Entry(obj.getString("text"), obj.optBoolean("pinned"))
            }
        }.getOrDefault(emptyList())
    }

    private fun write(rows: List<Entry>) {
        val array = JSONArray()
        rows.sortedByDescending { it.pinned }.forEach {
            array.put(JSONObject().put("text", it.text).put("pinned", it.pinned))
        }
        prefs.edit().putString(entriesKey, array.toString()).apply()
    }

    fun save(text: String, original: String? = null): Boolean {
        val old = entries()
        if (text.isBlank() || (original != null && old.none { it.text == original })) return false
        val keep = old.filterNot { it.text == original || it.text == text }
        write(listOf(Entry(text, old.any { it.pinned && (it.text == original || it.text == text) })) + keep)
        return true
    }

    fun delete(text: String) = write(entries().filterNot { it.text == text })
    fun toggle(text: String) = write(entries().map { if (it.text == text) it.copy(pinned = !it.pinned) else it })

    // Built lazily on the decoder worker, never while rendering a card. Compare the
    // serialized snapshot so edits in another panel invalidate even an existing decoder.
    private var indexed: String? = null
    private var index = emptyList<Pair<String, List<String>>>()
    private val transliterator by lazy {
        if (Build.VERSION.SDK_INT >= 29) runCatching {
            android.icu.text.Transliterator.getInstance("Han-Latin")
        }.getOrNull() else null
    }

    private fun keys(text: String): List<String> {
        // Grapheme-safe: a raw take(96) can end mid surrogate/ZWJ sequence, so
        // the transliteration input (and startsWith keys derived from it) must
        // cut on whole clusters, exactly like the clipboard preview.
        val start = ImeGraphemeText.safePrefix(text.trimStart(), 96)
        val latin = if (Build.VERSION.SDK_INT >= 29) transliterator?.transliterate(start) ?: start else start
        val plain = Normalizer.normalize(latin.lowercase(), Normalizer.Form.NFD)
            .replace("u\u0308", "v").filterNot { it.category == CharCategory.NON_SPACING_MARK }
        val words = Regex("[a-z]+").findAll(plain).map { it.value }.toList()
        return listOf(words.joinToString(""), words.joinToString("") { it.take(1) })
    }

    @Synchronized fun rank(raw: String, native: List<String>): List<String> {
        val query = raw.lowercase().replace("'", "")
        val snapshot = snapshot() ?: return native
        if (query.isEmpty()) return native
        if (snapshot != indexed) {
            index = entries(snapshot).map { it.text to keys(it.text) }
            indexed = snapshot
        }
        // Native triggers also cover alternate readings and pre-29 devices.
        val triggers = native.take(4).filter { it.isNotBlank() && it.all(::isPinyinHan) }
        val hits = index.asSequence().filter { (text, keys) ->
            keys.any { it.startsWith(query) } || text.startsWith(query, true) || triggers.any(text::startsWith)
        }.take(3).map { it.first }.toList()
        return if (hits.isEmpty()) native else hits + native.filterNot { it in hits }
    }
}
