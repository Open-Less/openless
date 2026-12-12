package com.openless.app.mainui.compose.accessibility

/** Named bounds for product text scaling; values are normalized before rendering. */
data class FontScaleBounds(
    val minimum: Float = AccessibilityTokens.MinimumFontScale,
    val maximum: Float? = null,
    val default: Float = AccessibilityTokens.DefaultFontScale,
) {
    init {
        require(minimum.isFinite() && minimum > 0f) { "minimum font scale must be finite and positive" }
        require(maximum == null || (maximum.isFinite() && maximum >= minimum)) {
            "maximum font scale must be finite and not below minimum"
        }
        require(default.isFinite() && default > 0f) { "default font scale must be finite and positive" }
        require(default >= minimum && (maximum == null || default <= maximum)) {
            "default font scale must be within bounds"
        }
    }

    fun normalize(rawScale: Float): Float = when {
        rawScale.isNaN() || rawScale.isInfinite() -> default
        else -> maximum?.let { rawScale.coerceIn(minimum, it) } ?: rawScale.coerceAtLeast(minimum)
    }
}

enum class AccessibilityLayoutDirection {
    LTR,
    RTL,
}

enum class AccessibilityTransparency {
    NORMAL,
    REDUCED,
}

enum class AccessibilityColorMode {
    NORMAL,
    FORCED,
}

data class AccessibilityPreferences(
    val fontScale: Float = AccessibilityTokens.DefaultFontScale,
    val rtl: Boolean = false,
    val reduceTransparency: Boolean = false,
    val forcedColors: Boolean = false,
    val highContrast: Boolean = false,
    val reduceMotion: Boolean = false,
)

data class AccessibilityPolicy(
    val fontScale: Float,
    val layoutDirection: AccessibilityLayoutDirection,
    val transparency: AccessibilityTransparency,
    val colors: AccessibilityColorMode,
    val highContrast: Boolean,
    val reduceMotion: Boolean,
) {
    val usesSolidSurfaces: Boolean get() = transparency == AccessibilityTransparency.REDUCED
    val usesForcedColors: Boolean get() = colors == AccessibilityColorMode.FORCED

    /** Converts a physical horizontal delta to logical start-to-end movement. */
    fun logicalHorizontalDelta(physicalDeltaPx: Float): Float =
        if (layoutDirection == AccessibilityLayoutDirection.RTL) -physicalDeltaPx else physicalDeltaPx
}

object AccessibilityTokens {
    // The lower bound is intentionally named here rather than scattered through
    // UI. Android may expose valid system scales above 2.0, so the default
    // product policy has no upper cap; callers can pass FontScaleBounds(maximum=…)
    // when a bounded surface explicitly requires one.
    const val MinimumFontScale: Float = 0.85f
    const val DefaultFontScale: Float = 1f
}

fun normalizeFontScale(
    rawScale: Float,
    bounds: FontScaleBounds = FontScaleBounds(),
): Float = bounds.normalize(rawScale)

fun resolveAccessibilityPolicy(
    preferences: AccessibilityPreferences = AccessibilityPreferences(),
    bounds: FontScaleBounds = FontScaleBounds(),
): AccessibilityPolicy = AccessibilityPolicy(
    fontScale = bounds.normalize(preferences.fontScale),
    layoutDirection = if (preferences.rtl) {
        AccessibilityLayoutDirection.RTL
    } else {
        AccessibilityLayoutDirection.LTR
    },
    transparency = if (preferences.reduceTransparency) {
        AccessibilityTransparency.REDUCED
    } else {
        AccessibilityTransparency.NORMAL
    },
    colors = if (preferences.forcedColors || preferences.highContrast) {
        AccessibilityColorMode.FORCED
    } else {
        AccessibilityColorMode.NORMAL
    },
    highContrast = preferences.highContrast,
    reduceMotion = preferences.reduceMotion,
)
