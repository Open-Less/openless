package com.openless.app.mainui.compose.motion

/**
 * Product-owned accessibility inputs used to resolve motion and visual policy.
 * The values intentionally do not expose Mochi or Compose implementation types.
 */
enum class MotionPreference {
    NORMAL,
    REDUCED,
}

enum class TransparencyPreference {
    NORMAL,
    REDUCED,
}

enum class ColorPreference {
    NORMAL,
    FORCED,
}

/**
 * Explicit mapping for the system accessibility switches that affect this seam.
 * Reduced motion is a snap policy, not a shortened animation: every helper
 * resolves directly to its stable terminal pose so a transition cannot jump
 * through an intermediate frame.
 */
data class MotionPolicy(
    val motion: MotionPreference = MotionPreference.NORMAL,
    val transparency: TransparencyPreference = TransparencyPreference.NORMAL,
    val colors: ColorPreference = ColorPreference.NORMAL,
) {
    val isReducedMotion: Boolean get() = motion == MotionPreference.REDUCED
    val isReducedTransparency: Boolean get() = transparency == TransparencyPreference.REDUCED
    val usesForcedColors: Boolean get() = colors == ColorPreference.FORCED

    fun resolveProgress(rawProgress: Float): Float = when {
        isReducedMotion -> 1f
        !rawProgress.isFinite() -> MotionTokens.InvalidProgressFallback
        else -> rawProgress.coerceIn(0f, 1f)
    }

    fun resolveDuration(normalDurationMillis: Int): Int =
        if (isReducedMotion) 0 else normalDurationMillis.coerceAtLeast(0)

    fun resolveDelay(normalDelayMillis: Int): Int =
        if (isReducedMotion) 0 else normalDelayMillis.coerceAtLeast(0)

    companion object {
        fun from(
            reduceMotion: Boolean = false,
            reduceTransparency: Boolean = false,
            forcedColors: Boolean = false,
        ): MotionPolicy = MotionPolicy(
            motion = if (reduceMotion) MotionPreference.REDUCED else MotionPreference.NORMAL,
            transparency = if (reduceTransparency) {
                TransparencyPreference.REDUCED
            } else {
                TransparencyPreference.NORMAL
            },
            colors = if (forcedColors) ColorPreference.FORCED else ColorPreference.NORMAL,
        )
    }
}

/** Named values from the 393 x 852 mobile design contract. */
object MotionTokens {
    // Runtime callers must convert these design dp tokens using measured density.
    const val EdgeBackEdgeZoneDp: Float = 28f
    const val EdgeBackStatusInsetDp: Float = 54f
    const val EdgeBackBaselineWidthDp: Float = 393f

    // The wireframe names the gesture as 1:1 but leaves release thresholds open.
    // These named tokens keep that product decision in one replaceable seam:
    // 35% is a deliberate “more than a short accidental drag” distance and
    // 1000 px/s is a deliberate high-velocity fling escape hatch.
    const val EdgeBackCommitDisplacementFraction: Float = 0.35f
    const val EdgeBackCommitVelocityPxPerSecond: Float = 1000f

    // MotionV2 uses a 160ms entrance lead, 24ms stagger, and a six-item cap.
    const val CascadeStartDelayMillis: Int = 160
    const val CascadeStepMillis: Int = 24
    const val CascadeMaxItems: Int = 6

    // NAV-01 in the wireframe interpolates over 0..36px and fades the centered
    // title from 0.52 to 1.0.
    const val TitleCollapseDistancePx: Float = 36f
    const val CollapsedTitleStartAlpha: Float = 0.52f
    // Reduced motion preserves scroll semantics: 0 at or below the midpoint,
    // 1 above it, so an unscrolled page keeps its large title.
    const val ReducedTitleCollapseSnapThreshold: Float = 0.5f
    // Invalid normal-motion progress uses the stable first frame; reduced
    // motion still resolves to the terminal pose above.
    const val InvalidProgressFallback: Float = 0f

    const val DefaultSpringStiffness: Float = 420f
    const val DefaultSpringDamping: Float = 26f
    const val DefaultSpringMass: Float = 1f
}
