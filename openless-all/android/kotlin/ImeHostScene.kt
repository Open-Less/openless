package com.openless.app

import android.text.InputType
import android.view.inputmethod.EditorInfo

/** Scene v1 accepts a classification, not a package identifier. Never retain the latter. */
internal object ImeHostScene {
    fun classify(packageName: String?, type: Int, options: Int): String? {
        if (type and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT ||
            !ImeLearningPolicy.allowsLearning(type, options)) return null
        return when (type and InputType.TYPE_MASK_VARIATION) {
            InputType.TYPE_TEXT_VARIATION_SHORT_MESSAGE, InputType.TYPE_TEXT_VARIATION_LONG_MESSAGE -> "chat"
            InputType.TYPE_TEXT_VARIATION_POSTAL_ADDRESS -> "address"
            InputType.TYPE_TEXT_VARIATION_NORMAL, InputType.TYPE_TEXT_VARIATION_WEB_EDIT_TEXT -> when {
                options and EditorInfo.IME_MASK_ACTION == EditorInfo.IME_ACTION_SEARCH -> "search"
                options and EditorInfo.IME_MASK_ACTION == EditorInfo.IME_ACTION_SEND -> "chat"
                packageName in setOf("com.tencent.mm", "com.tencent.mobileqq", "org.telegram.messenger", "com.whatsapp") -> "chat"
                else -> null
            }
            // Unknown/literal scenes restrict editor grants in v1. Do not guess.
            else -> null
        }
    }
}
