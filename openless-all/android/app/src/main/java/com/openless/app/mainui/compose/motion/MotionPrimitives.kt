package com.openless.app.mainui.compose.motion

import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.sin
import kotlin.math.sqrt

/** Pure damped-spring parameters suitable for an interruptible retarget. */
data class InterruptibleSpringSpec(
    val stiffness: Float = MotionTokens.DefaultSpringStiffness,
    val damping: Float = MotionTokens.DefaultSpringDamping,
    val mass: Float = MotionTokens.DefaultSpringMass,
) {
    init {
        require(stiffness.isFinite() && stiffness > 0f) {
            "stiffness must be finite and positive"
        }
        require(damping.isFinite() && damping > 0f) {
            "damping must be finite and positive"
        }
        require(mass.isFinite() && mass > 0f) {
            "mass must be finite and positive"
        }
    }

    fun retarget(
        currentValue: Float,
        currentVelocity: Float,
        targetValue: Float,
        policy: MotionPolicy = MotionPolicy(),
    ): InterruptibleSpring = InterruptibleSpring(
        startValue = currentValue,
        startVelocity = currentVelocity,
        targetValue = targetValue,
        spec = this,
        policy = policy,
    )
}

data class InterruptibleSpring(
    val startValue: Float,
    val startVelocity: Float,
    val targetValue: Float,
    val spec: InterruptibleSpringSpec,
    val policy: MotionPolicy,
) {
    /**
     * Returns the value at elapsed time in milliseconds. The first sample is
     * exactly startValue, preserving continuity when a running spring retargets.
     */
    fun valueAt(elapsedMillis: Long): Float {
        if (policy.isReducedMotion) return targetValue
        if (elapsedMillis <= 0L) return startValue
        val t = elapsedMillis / 1000f
        val displacement = startValue - targetValue
        val angularFrequency = sqrt(spec.stiffness / spec.mass)
        val dampingRatio = spec.damping / (2f * sqrt(spec.stiffness * spec.mass))
        val residual = when {
            dampingRatio < 1f -> {
                val dampedFrequency = angularFrequency * sqrt(1f - dampingRatio * dampingRatio)
                val coefficient =
                    (startVelocity + dampingRatio * angularFrequency * displacement) / dampedFrequency
                exp(-dampingRatio * angularFrequency * t) * (
                    displacement * cos(dampedFrequency * t) + coefficient * sin(dampedFrequency * t)
                )
            }

            dampingRatio == 1f -> {
                exp(-angularFrequency * t) *
                    (displacement + (startVelocity + angularFrequency * displacement) * t)
            }

            else -> {
                val root = sqrt(dampingRatio * dampingRatio - 1f)
                val firstRoot = -angularFrequency * (dampingRatio - root)
                val secondRoot = -angularFrequency * (dampingRatio + root)
                val secondCoefficient = (startVelocity - firstRoot * displacement) /
                    (secondRoot - firstRoot)
                val firstCoefficient = displacement - secondCoefficient
                firstCoefficient * exp(firstRoot * t) + secondCoefficient * exp(secondRoot * t)
            }
        }
        return targetValue + residual
    }
}

data class MotionBounds(
    val left: Float,
    val top: Float,
    val width: Float,
    val height: Float,
) {
    init {
        require(width >= 0f) { "width must not be negative" }
        require(height >= 0f) { "height must not be negative" }
    }
}

data class FlipTransform(
    val translationX: Float,
    val translationY: Float,
    val scaleX: Float,
    val scaleY: Float,
)

/** Progress for a transform driven by a continuously changing source/target. */
fun containerTransformProgress(
    rawProgress: Float,
    policy: MotionPolicy = MotionPolicy(),
): Float = policy.resolveProgress(rawProgress)

/**
 * Computes the inverse transform for a FLIP transition using the default
 * center transform origin used by Compose graphicsLayer. At progress 0 the
 * target is drawn at its old bounds; at progress 1 it is at identity. Callers
 * must apply this translation with the same center-origin contract.
 */
fun flipTransform(
    from: MotionBounds,
    to: MotionBounds,
    rawProgress: Float,
    policy: MotionPolicy = MotionPolicy(),
): FlipTransform {
    val progress = containerTransformProgress(rawProgress, policy)
    val inverseX = from.left + from.width / 2f - (to.left + to.width / 2f)
    val inverseY = from.top + from.height / 2f - (to.top + to.height / 2f)
    val inverseScaleX = if (to.width == 0f) 1f else from.width / to.width
    val inverseScaleY = if (to.height == 0f) 1f else from.height / to.height
    return FlipTransform(
        translationX = inverseX * (1f - progress),
        translationY = inverseY * (1f - progress),
        scaleX = lerp(inverseScaleX, 1f, progress),
        scaleY = lerp(inverseScaleY, 1f, progress),
    )
}

/** Generic morph progress with reduced-motion terminal-pose semantics. */
fun morphProgress(
    rawProgress: Float,
    policy: MotionPolicy = MotionPolicy(),
): Float = policy.resolveProgress(rawProgress)

data class TitleCollapseProgress(
    val progress: Float,
    val largeTitleAlpha: Float,
    val centeredTitleAlpha: Float,
)

/** NAV-01 title collapse: scroll 0..36px, centered title alpha 0.52..1.0. */
fun titleCollapseProgress(
    scrollOffsetPx: Float,
    collapseDistancePx: Float = MotionTokens.TitleCollapseDistancePx,
    policy: MotionPolicy = MotionPolicy(),
): TitleCollapseProgress {
    require(collapseDistancePx > 0f) { "collapseDistancePx must be positive" }
    val boundedScrollOffset = if (scrollOffsetPx.isFinite()) {
        scrollOffsetPx
    } else {
        MotionTokens.InvalidProgressFallback
    }
    val normalizedScroll = (boundedScrollOffset / collapseDistancePx).coerceIn(0f, 1f)
    val progress = if (policy.isReducedMotion) {
        if (normalizedScroll > MotionTokens.ReducedTitleCollapseSnapThreshold) 1f else 0f
    } else {
        policy.resolveProgress(normalizedScroll)
    }
    return TitleCollapseProgress(
        progress = progress,
        largeTitleAlpha = 1f - progress,
        centeredTitleAlpha = lerp(MotionTokens.CollapsedTitleStartAlpha, 1f, progress),
    )
}

data class SearchMorphProgress(
    val progress: Float,
    val sourceAlpha: Float,
    val destinationAlpha: Float,
)

/** Search morph helper shared by the top-bar and bottom 48pt search variants. */
fun searchMorphProgress(
    rawProgress: Float,
    policy: MotionPolicy = MotionPolicy(),
): SearchMorphProgress {
    val progress = morphProgress(rawProgress, policy)
    return SearchMorphProgress(
        progress = progress,
        sourceAlpha = 1f - progress,
        destinationAlpha = progress,
    )
}

/** Returns the bounded cascade delay for one item in a six-item entrance. */
fun cascadeDelayMillis(
    index: Int,
    policy: MotionPolicy = MotionPolicy(),
    startDelayMillis: Int = MotionTokens.CascadeStartDelayMillis,
    stepMillis: Int = MotionTokens.CascadeStepMillis,
    maxItems: Int = MotionTokens.CascadeMaxItems,
): Int {
    require(startDelayMillis >= 0) { "startDelayMillis must not be negative" }
    require(stepMillis >= 0) { "stepMillis must not be negative" }
    require(maxItems > 0) { "maxItems must be positive" }
    if (policy.isReducedMotion) return 0
    val boundedIndex = index.coerceAtLeast(0).coerceAtMost(maxItems - 1)
    return policy.resolveDelay(startDelayMillis + boundedIndex * stepMillis)
}

private fun lerp(start: Float, end: Float, progress: Float): Float =
    start + (end - start) * progress
