package com.openless.app

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption

data class ClipboardEntry(val text: String, val timestamp: Long, val favorite: Boolean = false)

/** Persisted JSON clipboard history for the IME clipboard panel. */
object OpenLessClipboardHistory {
    private const val FILE_NAME = "openless_clipboard_history.json"
    private const val MAX_ENTRIES = 200
    private const val MAX_ENTRY_CHARS = 32_768
    private var unsavedEntries: List<ClipboardEntry>? = null
    private var cachedPath: String? = null
    private var cachedLastModified: Long = -1L
    private var cachedLength: Long = -1L
    private var cachedEntries: List<ClipboardEntry>? = null

    enum class Category { ALL, RECENT, TEXT, NUMBER, LINK }

    private val urlRegex = Regex("^(https?://|www\\.)\\S+$", RegexOption.IGNORE_CASE)
    private val numberRegex = Regex("^[+-]?\\d+(\\.\\d+)?$")

    fun categoryOf(text: String): Category {
        val trimmed = text.trim()
        return when {
            numberRegex.matches(trimmed) -> Category.NUMBER
            urlRegex.containsMatchIn(trimmed) -> Category.LINK
            else -> Category.TEXT
        }
    }

    fun filter(entries: List<ClipboardEntry>, category: Category): List<ClipboardEntry> = when (category) {
        Category.ALL -> entries
        Category.RECENT -> entries.take(20)
        else -> entries.filter { categoryOf(it.text) == category }
    }

    private fun file(context: Context): File = File(context.filesDir, FILE_NAME)

    @Synchronized
    fun load(context: Context): List<ClipboardEntry> {
        unsavedEntries?.let { return it }
        return try {
            val target = file(context)
            val path = target.absolutePath
            if (!target.exists()) {
                cachedPath = path
                cachedLastModified = -1L
                cachedLength = -1L
                cachedEntries = emptyList()
                return emptyList()
            }
            val modified = target.lastModified()
            val length = target.length()
            if (cachedPath == path && cachedLastModified == modified && cachedLength == length) {
                cachedEntries?.let { return it }
            }
            val array = JSONArray(target.readText())
            val parsed = (0 until array.length()).map { index ->
                val obj = array.getJSONObject(index)
                ClipboardEntry(obj.getString("text"), obj.optLong("ts"), obj.optBoolean("favorite", false))
            }
            cachedPath = path
            cachedLastModified = modified
            cachedLength = length
            cachedEntries = parsed
            parsed
        } catch (error: Exception) {
            android.util.Log.w("OpenLessClipboardHistory", "failed to load history", error)
            emptyList()
        }
    }

    @Synchronized
    private fun save(context: Context, entries: List<ClipboardEntry>): Boolean {
        val target = file(context)
        val temporary = File(target.parentFile, "$FILE_NAME.tmp")
        return try {
            val array = JSONArray()
            entries.forEach { entry ->
                array.put(
                    JSONObject().apply {
                        put("text", entry.text)
                        put("ts", entry.timestamp)
                        put("favorite", entry.favorite)
                    },
                )
            }
            FileOutputStream(temporary).use { output ->
                output.write(array.toString().toByteArray(Charsets.UTF_8))
                output.fd.sync()
            }
            Files.move(temporary.toPath(), target.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
            unsavedEntries = null
            cachedPath = target.absolutePath
            cachedLastModified = target.lastModified()
            cachedLength = target.length()
            cachedEntries = entries
            true
        } catch (error: Exception) {
            unsavedEntries = entries
            android.util.Log.w("OpenLessClipboardHistory", "failed to save history", error)
            false
        } finally {
            temporary.delete()
        }
    }

    /** Prepends or bumps [text] in clipboard history and persists to disk. */
    @Synchronized
    fun recordCopy(context: Context, text: String): Boolean {
        if (text.isBlank()) return false
        val bounded = if (text.length > MAX_ENTRY_CHARS) text.substring(0, MAX_ENTRY_CHARS) else text
        val current = load(context).toMutableList()
        val wasFavorite = current.any { it.text == bounded && it.favorite }
        current.removeAll { it.text == bounded }
        current.add(0, ClipboardEntry(bounded, System.currentTimeMillis(), wasFavorite))
        while (current.size > MAX_ENTRIES) current.removeAt(current.lastIndex)
        return save(context, current)
    }

    @Synchronized
    fun toggleFavorite(context: Context, text: String) {
        val current = load(context).map { entry ->
            if (entry.text == text) entry.copy(favorite = !entry.favorite) else entry
        }
        save(context, current)
    }

    @Synchronized
    fun delete(context: Context, text: String) {
        val current = load(context).filterNot { it.text == text }
        save(context, current)
    }

    @Synchronized
    fun clearNonFavorites(context: Context) {
        val current = load(context).filter { it.favorite }
        save(context, current)
    }
}
