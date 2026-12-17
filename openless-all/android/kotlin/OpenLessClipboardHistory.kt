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
    private var unsavedEntries: List<ClipboardEntry>? = null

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

    private data class PendingCopy(val entry: ClipboardEntry, val catchUp: Boolean)
    private val pending = java.util.concurrent.ConcurrentLinkedQueue<PendingCopy>()
    private val writer = java.util.concurrent.Executors.newSingleThreadExecutor()

    // Never wait for an earlier fsync on the clipboard notification thread.
    fun enqueueCopy(context: Context, text: String, catchUp: Boolean = false, completed: () -> Unit) {
        if (text.isBlank() || ImeStructuredClipboard.ephemeral(text)) return
        val app = context.applicationContext
        pending.add(PendingCopy(ClipboardEntry(text, System.currentTimeMillis()), catchUp))
        writer.execute {
            synchronized(this) { if (pending.isNotEmpty()) load(app) }
            completed()
        }
    }

    // Synchronous edits must see earlier notifications, even before the writer runs.
    @Synchronized
    fun load(context: Context): List<ClipboardEntry> {
        val current = readHistory(context)
        val first = pending.poll() ?: return current
        val entries = current.toMutableList()
        var next = first
        var changed = false
        do {
            // Compare after merging earlier notifications, not against a stale disk snapshot.
            if (!next.catchUp || entries.firstOrNull()?.text != next.entry.text) {
                prepend(entries, next.entry)
                changed = true
            }
            next = pending.poll() ?: break
        } while (true)
        if (changed) save(context, entries)
        return entries
    }

    private fun readHistory(context: Context): List<ClipboardEntry> {
        unsavedEntries?.let { return it }
        return try {
            val target = file(context)
            if (!target.exists()) return emptyList()
            val array = JSONArray(target.readText())
            (0 until array.length()).map { index ->
                val obj = array.getJSONObject(index)
                ClipboardEntry(obj.getString("text"), obj.optLong("ts"), obj.optBoolean("favorite", false))
            }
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
        if (text.isBlank() || ImeStructuredClipboard.ephemeral(text)) return false
        val current = load(context).toMutableList()
        prepend(current, ClipboardEntry(text, System.currentTimeMillis()))
        return save(context, current)
    }

    private fun prepend(current: MutableList<ClipboardEntry>, entry: ClipboardEntry) {
        val favorite = current.any { it.text == entry.text && it.favorite }
        current.removeAll { it.text == entry.text }
        current.add(0, entry.copy(favorite = favorite))
        while (current.size > MAX_ENTRIES) current.removeAt(current.lastIndex)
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
