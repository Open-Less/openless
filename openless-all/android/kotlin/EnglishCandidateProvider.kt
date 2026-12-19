package com.openless.app

import android.content.Context
import android.os.Handler
import android.os.Looper

/** English word suggestions backed by Rime's melt_eng schema plus local user words. */
internal class EnglishCandidateProvider(context: Context) {
    private val appContext = context.applicationContext
    private val userFrequency = EnglishUserFrequency(context)
    private val executor = LatestCandidateQuery()
    private val main = Handler(Looper.getMainLooper())

    private var session = ""
    private var sessionGeneration = -1L
    private var loaded = false
    /** Words the user typed that are not in Rime's dictionary (prefix-matched locally). */
    private val customWords = HashSet<String>()
    private val excludedWords = HashSet<String>()

    fun queryTopN(prefix: String, limit: Int = 3, callback: (List<String>) -> Unit) {
        val normalized = prefix.trim().lowercase()
        if (normalized.isEmpty()) {
            cancelPendingQuery()
            callback(emptyList())
            return
        }
        executor.lookup {
            val result = runCatching {
                ensureLoaded()
                val fromRime = queryRime(normalized)
                val fromCustom = customWords.filter { it.startsWith(normalized) }
                (fromCustom + fromRime)
                    .filter { it !in excludedWords }
                    .distinct()
                    .sortedByDescending { userFrequency.score(it) }
                    .take(limit)
            }.getOrElse { failure ->
                android.util.Log.w(
                    "OpenLessEnglish",
                    "rime english query failed: ${failure.javaClass.simpleName}",
                )
                emptyList()
            }
            main.post { callback(result) }
        }
    }

    fun isCustomWord(word: String): Boolean = userFrequency.hasCustomWord(word)

    /** Removes a learned custom word and hides it from future suggestions. */
    fun forgetCustomWord(word: String) {
        val normalized = word.trim().lowercase()
        if (normalized.isEmpty()) return
        executor.execute {
            userFrequency.removeCustomWord(normalized)
            customWords.remove(normalized)
            excludedWords.add(normalized)
        }
    }

    fun recordCommit(word: String) {
        val normalized = word.trim().lowercase()
        if (normalized.length < 2) return
        executor.execute {
            ensureLoaded()
            userFrequency.record(normalized)
            if (normalized !in customWords && !rimeKnows(normalized)) {
                userFrequency.addCustomWord(normalized)
                customWords.add(normalized)
            }
        }
    }

    fun cancelPendingQuery() = executor.cancelPending()

    fun shutdown() {
        cancelPendingQuery()
        executor.execute {
            if (session.isNotEmpty()) {
                runCatching { RimeTaskQueue.run { OpenLessRime.request("destroy", session) } }
            }
            session = ""
        }
        executor.shutdown()
    }

    private fun ensureLoaded() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            runCatching { customWords.addAll(userFrequency.customWords()) }
            loaded = true
        }
    }

    private fun ensureSession() {
        if (session.isNotEmpty() && sessionGeneration == OpenLessRime.sessionGeneration) return
        OpenLessRime.initialize(appContext)
        val created = OpenLessRime.createSession("english")
        session = created.first
        sessionGeneration = created.second
    }

    private fun queryRime(word: String): List<String> = RimeTaskQueue.run {
        ensureSession()
        OpenLessRime.request("clear", session)
        for (letter in word) {
            if (letter !in 'a'..'z') return@run emptyList()
            OpenLessRime.request("key", session, letter.code.toString())
        }
        var state = OpenLessRime.request("candidates", session)
        val rows = mutableListOf<String>()
        rows += strings(state)
        val revision = state.optLong("revision")
        if (state.optBoolean("candidateHasNext")) {
            // Page offset is the number of rows already taken (same contract as
            // "offset@revision" in the Rime decoder); a hardcoded 8 misaligned
            // whenever the first page returned fewer rows.
            state = OpenLessRime.request("candidates", session, "${rows.size}@$revision")
            rows += strings(state)
        }
        rows
    }

    /** True when Rime itself offers [word] for its own prefix (i.e. it is in a dictionary). */
    private fun rimeKnows(word: String): Boolean =
        runCatching { queryRime(word).any { it.equals(word, ignoreCase = true) } }.getOrDefault(false)

    private fun strings(state: org.json.JSONObject): List<String> {
        val rows = state.optJSONArray("candidates") ?: return emptyList()
        return (0 until rows.length()).mapNotNull { rows.optString(it).takeIf(String::isNotEmpty) }
    }
}
