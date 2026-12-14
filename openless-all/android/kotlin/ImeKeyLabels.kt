package com.openless.app

internal object ImeKeyLabels {
    fun codeHint(spec: ImeKeySpec, language: ImeTypingLanguage, layer: ImeKeyboardLayer, mode: String?): String? {
        if (language != ImeTypingLanguage.PINYIN || layer != ImeKeyboardLayer.LETTERS) return null
        if (mode != "double" && mode != "wubi") return null
        val key = (spec.action as? ImeKeyAction.Text)?.value?.singleOrNull() ?: return null
        return ImeChineseCodes.hint(mode, key.lowercaseChar())
    }

    /** Hide only the redundant digit legend, not the swipe/hold action. */
    fun secondary(spec: ImeKeySpec, numberRow: Boolean): String? {
        val letter = (spec.action as? ImeKeyAction.Text)?.value?.lowercase()
        val index = letter?.takeIf { it.length == 1 }?.let { "qwertyuiop".indexOf(it) } ?: -1
        return if (numberRow && index >= 0 && spec.secondary == "1234567890"[index].toString()) null else spec.secondary
    }
}
