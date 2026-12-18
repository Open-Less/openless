package com.openless.app

import android.text.InputType

/** Pure auto-text rules (auto-capitals, double-space full stop, punctuation spacing). */
internal object EnglishAutoText {
    /** Marks that take the place of a candidate's trailing space: "word " + "," becomes "word, ". */
    private val SPACE_SWALLOWING_PUNCTUATION = setOf(".", ",", "!", "?", ";", ":")
    private val SENTENCE_ENDS = setOf('.', '!', '?')

    const val SENTENCE_LOOKBEHIND = 64

    /** Returns true at field/line start or after sentence-ending mark + whitespace. */
    fun isSentenceStart(before: CharSequence): Boolean {
        if (before.isBlank()) return true
        val last = before.last()
        if (last == '\n') return true
        if (!last.isWhitespace()) return false
        val mark = before.trimEnd().lastOrNull() ?: return true
        return mark in SENTENCE_ENDS
    }

    fun allowsAutoCapitals(inputType: Int): Boolean {
        if (inputType and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT) return false
        return when (inputType and InputType.TYPE_MASK_VARIATION) {
            InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS,
            InputType.TYPE_TEXT_VARIATION_URI,
            InputType.TYPE_TEXT_VARIATION_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD -> false
            else -> true
        }
    }

    /** Preserve the capitalization already typed when a completion replaces its prefix. */
    fun candidateText(word: String, typedPrefix: CharSequence, capsLock: Boolean): String = when {
        capsLock || (typedPrefix.length > 1 && typedPrefix.all { it.isUpperCase() }) -> word.uppercase()
        typedPrefix.firstOrNull()?.isUpperCase() == true -> word.replaceFirstChar { it.titlecase() }
        else -> word
    }

    /** Turns a second quick space after a word into ". ". */
    fun doubleSpaceMakesFullStop(before: CharSequence): Boolean {
        if (before.length < 2 || before.last() != ' ') return false
        return before[before.length - 2].isLetterOrDigit()
    }

    fun swallowsAutoSpace(char: String): Boolean = char in SPACE_SWALLOWING_PUNCTUATION
}
