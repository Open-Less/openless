package com.openless.app

internal data class ImeSurfaceSize(val keyboard: Int, val draft: Int) {
    val total: Int get() = keyboard + draft
}

/** Resolve the rendered page's bottom, not the palette's gradient start.
 * Solid stroke/clipboard/voice pages and expanded typing pages use surface;
 * ordinary docked typing uses the actual gradient endpoint. */
internal object ImeSurfaceBackground {
    fun bottomColor(view: android.view.View, palette: ImePalette): Int {
        fun typing(v: android.view.View): ImeTypingPanel? {
            if (v is ImeTypingPanel) return v
            if (v is android.view.ViewGroup) for (i in 0 until v.childCount) {
                typing(v.getChildAt(i))?.let { return it }
            }
            return null
        }
        return typing(view)?.bottomBackgroundColor() ?: palette.surface
    }
}

internal object ImeSurfaceLayout {
    fun resolve(
        preferredKeyboard: Int,
        desiredDraft: Int,
        available: Int,
        minimumKeyboard: Int,
    ): ImeSurfaceSize {
        val limit = available.coerceAtLeast(0)
        val preferred = preferredKeyboard.coerceAtLeast(0).coerceAtMost(limit)
        val reservedKeys = minimumKeyboard.coerceAtLeast(0).coerceAtMost(preferred)
        val draft = desiredDraft.coerceAtLeast(0).coerceAtMost(limit - reservedKeys)
        val keyboard = preferred.coerceAtMost(limit - draft)
        return ImeSurfaceSize(keyboard, draft)
    }
}
