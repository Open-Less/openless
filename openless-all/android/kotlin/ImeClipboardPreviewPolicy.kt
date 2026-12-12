package com.openless.app

/** Preview decisions never normalize, trim, decode URLs or parse numeric text. */
internal object ImeClipboardPreviewPolicy {
    const val QUICK_LIMIT = 120
    fun requiresPreview(text: String): Boolean = text.length > QUICK_LIMIT || text.any { it == '\n' || it == '\r' || it == '\u2028' || it == '\u2029' }
}

/** Fail closed if complete editor evidence is unavailable or has changed. */
internal data class ImeClipboardEditorSnapshot(
    val text: String,
    val start: Int,
    val end: Int,
    val composingStart: Int,
    val composingEnd: Int,
    val revision: Long,
)
