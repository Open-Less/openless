package com.openless.app

import android.animation.ValueAnimator
import android.os.Build
import android.view.animation.Interpolator
import android.view.animation.PathInterpolator

/** Canonical easing curves and durations shared across Android native views. */
internal object OpenLessMotion {
    val EASE_OUT: Interpolator = PathInterpolator(0f, 0f, 0.58f, 1f)
    val EASE_OUT_STRONG: Interpolator = PathInterpolator(0.22f, 1f, 0.36f, 1f)
    val EASE_IN: Interpolator = PathInterpolator(0.42f, 0f, 1f, 1f)
    val EASE_IN_OUT: Interpolator = PathInterpolator(0.42f, 0f, 0.58f, 1f)
    val EASE_OVERSHOOT: Interpolator = PathInterpolator(0.34f, 1.56f, 0.64f, 1f)

    const val DURATION_HOVER_MS: Long = 120L
    const val DURATION_SM_MS: Long = 200L
    const val DURATION_SM_EXIT_MS: Long = 140L
    const val DURATION_MD_MS: Long = 300L
    const val DURATION_MD_EXIT_MS: Long = 200L
    const val DURATION_LG_MS: Long = 400L
    const val DURATION_REDUCED_MS: Long = 150L

    fun animatorsEnabled(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.O || ValueAnimator.areAnimatorsEnabled()
}
