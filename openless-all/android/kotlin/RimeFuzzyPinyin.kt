package com.openless.app

import android.content.SharedPreferences

/** Optional fuzzy-pinyin rule pairs applied via a .custom.yaml patch. */
internal object RimeFuzzyPinyin {
    data class Group(val id: String, val labelZh: String, val labelEn: String, val rules: List<String>)

    val groups = listOf(
        Group("zcs", "z c s = zh ch sh", "z c s = zh ch sh", listOf("derive/^([zcs])h/\$1/", "derive/^([zcs])([^h])/\$1h\$2/")),
        Group("nl", "n = l", "n = l", listOf("derive/^n/l/", "derive/^l/n/")),
        Group("fh", "f = h", "f = h", listOf("derive/^f/h/", "derive/^h/f/")),
        Group("rl", "r = l", "r = l", listOf("derive/^r/l/", "derive/^l/r/")),
        Group("ang", "an = ang（含 ian、uan）", "an = ang (incl. ian, uan)", listOf("derive/ang\$/an/", "derive/an\$/ang/")),
        Group("eng", "en = eng", "en = eng", listOf("derive/eng\$/en/", "derive/en\$/eng/")),
        Group("ing", "in = ing", "in = ing", listOf("derive/ing\$/in/", "derive/in\$/ing/")),
    )

    private const val KEY = "pinyin_fuzzy_groups"

    // Only probe one feature of a complete syllable; never cross an explicit boundary.
    fun nativeVariants(raw: String, ids: Set<String>): List<String> {
        if (ids.isEmpty() || raw.length !in 2..6 || raw.any { it !in 'a'..'z' } ||
            !ImePinyinPrior.complete(raw)) return emptyList()
        val first = raw.first()
        return buildList {
            if ("zcs" in ids && first in "zcs")
                add(if (raw[1] == 'h') raw.removeRange(1, 2) else first + "h" + raw.drop(1))
            for (pair in listOf("nl", "fh", "rl")) {
                if (pair in ids && first in pair) add(pair[1 - pair.indexOf(first)] + raw.drop(1))
            }
            for (end in listOf("ang", "eng", "ing")) {
                if (end !in ids) continue
                if (raw.endsWith(end)) add(raw.dropLast(1))
                else if (raw.endsWith(end.take(2))) add(raw + 'g')
            }
        }.filter(ImePinyinPrior::complete)
    }

    fun selected(prefs: SharedPreferences): Set<String> {
        val known = groups.map { it.id }.toSet()
        return prefs.getString(KEY, "").orEmpty().split(',').filter { it in known }.toSet()
    }

    private const val PENDING = "legacy_fuzzy_pending"

    @Synchronized fun save(prefs: SharedPreferences, ids: Set<String>) {
        prefs.edit().putString(KEY, groups.map { it.id }.filter { it in ids }.joinToString(","))
            .putBoolean(PENDING, true).apply()
    }

    fun deployPending(prefs: SharedPreferences, deploy: (Set<String>) -> Unit) {
        if (!prefs.getBoolean(PENDING, false)) return
        val groups = selected(prefs)
        deploy(groups)
        // A newer choice may have arrived during the expensive rebuild.
        synchronized(this) {
            if (selected(prefs) == groups) prefs.edit().remove(PENDING).apply()
        }
    }

    fun customYaml(ids: Set<String>): String? {
        val rules = groups.filter { it.id in ids }.flatMap { it.rules }
        if (rules.isEmpty()) return null
        return buildString {
            append("# Written by OpenLess keyboard settings (fuzzy pinyin); changes here are overwritten.\n")
            append("patch:\n")
            append("  \"speller/algebra/+\":\n")
            rules.forEach { append("    - ").append(it).append('\n') }
        }
    }
}
