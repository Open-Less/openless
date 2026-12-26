package com.openless.app.mainui.components

import android.transition.AutoTransition
import android.transition.TransitionManager
import android.view.View
import android.view.ViewGroup

/** Retain disappearing content in the native overlay; replacing an in-flight change is safe. */
internal fun beginContentTransition(group: ViewGroup) {
    TransitionManager.endTransitions(group)
    if (group.isLaidOut && group.isAttachedToWindow && nativeMotionEnabled()) {
        TransitionManager.beginDelayedTransition(group, AutoTransition().apply {
            duration = 220L
            ordering = android.transition.TransitionSet.ORDERING_TOGETHER
            interpolator = android.view.animation.PathInterpolator(.22f, 1f, .36f, 1f)
        })
    }
}

/** Coalesces read-back rebinds and continues interruptions from the currently visible alpha. */
internal class NativeTextTransition(private val view: android.widget.TextView) {
    private var target: CharSequence? = null
    fun bind(text: CharSequence) {
        if (target?.toString() == text.toString()) return
        target = text
        view.animate().withEndAction(null).cancel()
        if (!view.isShown || !view.isLaidOut || !nativeMotionEnabled() || view.text.isEmpty()) {
            view.text = text; view.alpha = 1f; return
        }
        view.animate().alpha(0f).setDuration(90L).withEndAction {
            view.text = text
            view.animate().alpha(1f).setDuration(150L).withEndAction(null).start()
        }.start()
    }
    fun cancel() { view.animate().withEndAction(null).cancel(); view.alpha = 1f }
}

internal fun setTreeEnabled(view: View, enabled: Boolean) {
    view.isEnabled = enabled
    if (view is ViewGroup) for (i in 0 until view.childCount) setTreeEnabled(view.getChildAt(i), enabled)
}
