package com.openless.app.mainui.components

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.view.View
import android.view.ViewGroup
import android.view.animation.LinearInterpolator
import kotlin.math.roundToInt

/** One timeline: fade first, then shrink real slots so siblings and the enclosing card move together. */
internal class NativeRowRemovalAnimator(private val parent: ViewGroup,
    private val motionEnabled: () -> Boolean = ::nativeMotionEnabled
) : AutoCloseable {
    private data class Slot(val view: View, val height: Int, val layoutHeight: Int)
    private var slots = emptyList<Slot>()
    private var animation: ValueAnimator? = null
    val running get() = animation != null
    fun remove(views: List<View>, done: () -> Unit) {
        check(!running) { "A row removal is already running" }
        val targets = views.filter { it.parent === parent }
        if (targets.isEmpty()) { done(); return }
        if (!motionEnabled() || !parent.isLaidOut || targets.any { it.height <= 0 }) {
            targets.forEach(parent::removeView); done(); return
        }
        slots = targets.map { Slot(it, it.height, it.layoutParams.height) }
        val animator = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 360L
            interpolator = LinearInterpolator()
            addUpdateListener {
                val p = it.animatedValue as Float
                // The row remains in-flow until it has faded most of the way out (125ms).
                val fade = (p * 360f / 180f).coerceIn(0f, 1f)
                val collapse = ((p * 360f - 125f) / 235f).coerceIn(0f, 1f)
                val eased = 1f - (1f - collapse) * (1f - collapse) * (1f - collapse)
                slots.forEach { slot ->
                    slot.view.alpha = 1f - fade
                    val height = (slot.height * (1f - eased)).roundToInt().coerceAtLeast(0)
                    if (slot.view.layoutParams.height != height) slot.view.layoutParams = slot.view.layoutParams.apply { this.height = height }
                }
            }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animator: Animator) {
                    if (animation !== animator) return
                    animation = null
                    val completed = slots; slots = emptyList()
                    completed.forEach { if (it.view.parent === parent) parent.removeView(it.view) }
                    done()
                }
            })
        }
        animation = animator
        animator.start()
    }
    /** Closing an old screen never runs its completion callback or schedules another mutation. */
    override fun close() {
        val old = animation; animation = null; old?.cancel()
        slots.forEach { slot ->
            slot.view.alpha = 1f
            slot.view.layoutParams = slot.view.layoutParams.apply { height = slot.layoutHeight }
        }
        slots = emptyList()
    }
}
