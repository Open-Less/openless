package com.openless.app

import java.io.File

internal object ImeDictionarySnapshot {
    fun select(shared: File, candidate: String, requiredMarker: String?): String {
        val bundled = shared.absolutePath
        if (!candidate.startsWith("$bundled/public-updates-v1/") || candidate.split('/').contains("..")) return bundled
        if (requiredMarker != null && !File(candidate, requiredMarker).isFile) return bundled
        val prediction = File(candidate, "predict.db")
        return if (prediction.isFile && prediction.length() > 0L) candidate else bundled
    }
}
