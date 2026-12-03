package com.openless.app

import android.text.InputType
import android.view.inputmethod.EditorInfo

internal data class AndroidCursorContext(
    val before: String,
    val after: String,
    val packageName: String?,
)

/** Gates for reading cursor context from the host editor. */
internal object ImePrivacyPolicy {
    const val CURSOR_BEFORE_CHARS = 600
    const val CURSOR_AFTER_CHARS = 200

    private val sensitivePackageHints =
        listOf("keepass", "bitwarden", "1password", "lastpass", "dashlane", "termux", "password")

    fun isSensitivePackage(packageName: String?): Boolean {
        val name = packageName?.lowercase().orEmpty()
        return sensitivePackageHints.any { name.contains(it) }
    }

    fun allowsCursorContext(inputType: Int, imeOptions: Int, packageName: String?): Boolean =
        inputType != InputType.TYPE_NULL && !ImeLearningPolicy.isPassword(inputType) &&
            imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING == 0 &&
            !isSensitivePackage(packageName)

    fun captureCursorContext(
        enabled: Boolean,
        inputType: Int,
        imeOptions: Int,
        packageName: String?,
        readBefore: (Int) -> CharSequence?,
        readAfter: (Int) -> CharSequence?,
    ): AndroidCursorContext? {
        if (!enabled || !allowsCursorContext(inputType, imeOptions, packageName)) return null
        val before = runCatching { readBefore(CURSOR_BEFORE_CHARS)?.toString() }.getOrNull().orEmpty()
            .let { if (it.firstOrNull()?.isLowSurrogate() == true) it.drop(1) else it }
        val after = runCatching { readAfter(CURSOR_AFTER_CHARS)?.toString() }.getOrNull().orEmpty()
            .let { if (it.lastOrNull()?.isHighSurrogate() == true) it.dropLast(1) else it }
        if (before.isBlank() && after.isBlank()) return null
        return AndroidCursorContext(before, after, packageName)
    }
}
