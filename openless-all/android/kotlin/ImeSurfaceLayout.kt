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

    /**
     * Docked keyboard budget for one orientation. Portrait keeps the stored
     * panel preference. Landscape targets ~57% of the screen height (inside
     * the 55%-60% touch budget) so a portrait-sized 780px panel does not cover
     * most of a 1080px-tall screen; the minimum-key floor yields to that target.
     */
    fun dockedKeyboardHeight(
        preferred: Int,
        screenHeight: Int,
        landscape: Boolean,
        minimumKeyboard: Int,
        editorMargin: Int,
    ): Int {
        val pref = preferred.coerceAtLeast(0)
        if (!landscape) return pref
        val height = screenHeight.coerceAtLeast(0)
        val usable = (height - editorMargin.coerceAtLeast(0)).coerceAtLeast(0)
        val target = minOf(usable, (height * 0.57f).toInt())
        val floor = minimumKeyboard.coerceAtLeast(0).coerceAtMost(target)
        return pref.coerceAtMost(target).coerceAtLeast(floor)
    }

    /**
     * A stored floating size survives rotation, but its window position must
     * re-anchor: the same offset fraction and lift clamp into the new frame
     * instead of being left past the new edge.
     */
    fun floatingPosition(
        offsetXFraction: Float,
        liftPx: Int,
        frameWidth: Int,
        frameHeight: Int,
        cardWidth: Int,
        cardHeight: Int,
    ): Pair<Float, Int> {
        val roomX = (frameWidth - cardWidth).coerceAtLeast(0)
        val roomY = (frameHeight - cardHeight).coerceAtLeast(0)
        val fraction = if (roomX <= 0) 0.5f else offsetXFraction.coerceIn(0f, 1f)
        return fraction to liftPx.coerceIn(0, roomY)
    }
}
