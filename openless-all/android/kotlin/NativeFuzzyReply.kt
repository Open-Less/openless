package com.openless.app

import org.json.JSONObject

/** A text probe supplies labels only. Its IDs are not transaction handles. */
internal object NativeFuzzyReply {
    fun first(response: JSONObject, request: String, scope: JSONObject, probe: String, seen: Set<String>): String? {
        return singles(response, request, scope, probe)?.firstOrNull { it.length == 1 && it !in seen }
    }

    fun singles(response: JSONObject, request: String, scope: JSONObject, probe: String): List<String>? =
        matching(response, request, scope, probe, 1)

    fun matching(response: JSONObject, request: String, scope: JSONObject, probe: String, units: Int): List<String>? {
        if (units < 1) return null
        if (response.opt("request") != request) return null
        val events = response.optJSONArray("events") ?: return null
        var reply: JSONObject? = null
        for (i in 0 until events.length()) {
            val event = events.optJSONObject(i) ?: return null
            when (event.optString("event")) {
                "rejected" -> return null
                "text_candidates" -> {
                    if (reply != null) return null
                    reply = event.optJSONObject("reply") ?: return null
                }
            }
        }
        val result = reply ?: return null
        if (!result.has("status") || !result.isNull("status")) return null
        for (key in listOf("generation", "revision")) {
            val id = scope.opt(key) as? String ?: return null
            if (id.toULongOrNull() == null || result.opt(key) != id) return null
        }
        val rows = result.optJSONArray("candidates") ?: return null
        val labels = linkedSetOf<String>()
        for (i in 0 until rows.length()) {
            val row = rows.optJSONObject(i) ?: continue
            val text = row.opt("text") as? String ?: continue
            if (row.opt("consume_end") == probe.length && ImeChineseCandidateOrder.hanCount(text) == units)
                labels.add(text)
        }
        return labels.toList()
    }
}
