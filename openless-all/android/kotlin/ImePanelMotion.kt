package com.openless.app

import android.view.View
import android.view.ViewGroup

/** UI-thread, weakly owned gate. A stream begun during motion stays consumed through UP. */
internal object ImeMotionGate {
    private val moving = java.util.WeakHashMap<View, Any>()
    fun begin(view: View): Any = Any().also { moving[view] = it }
    fun end(view: View, ticket: Any) { if (moving[view] === ticket) moving.remove(view) }
    fun blocked(view: View): Boolean = moving.keys.any { root ->
        fun contains(parent: View, child: View): Boolean = parent === child ||
            parent is ViewGroup && (0 until parent.childCount).any { contains(parent.getChildAt(it), child) }
        contains(view, root) || contains(root, view)
    }
}

/** Explicit panel/header identities, independent of speech draft and raised-host wrappers. */
internal class ImePanelMotion(private val panel: View, private val header: View?) {
    fun targets(): List<View> {
        fun collect(view: View): List<View> {
            if (view === header) return emptyList()
            if (header != null && view is ViewGroup) {
                val children = (0 until view.childCount).map(view::getChildAt)
                if (children.any { contains(it, header) }) return children.flatMap(::collect)
            }
            return listOf(view)
        }
        return collect(panel)
    }
    private fun contains(view: View, target: View): Boolean = view === target ||
        view is ViewGroup && (0 until view.childCount).any { contains(view.getChildAt(it), target) }
    fun slide(offset: Float) {
        val children = targets()
        children.forEach { it.animate().cancel() }
        // Cancel previous ownership before moving geometry, even with animations disabled.
        val now = android.os.SystemClock.uptimeMillis()
        val cancel = android.view.MotionEvent.obtain(now, now, android.view.MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
        try { panel.dispatchTouchEvent(cancel) } finally { cancel.recycle() }
        panel.cancelPendingInputEvents()
        val recipe = ImeSemanticTokens.Motion.resolve(!android.animation.ValueAnimator.areAnimatorsEnabled())
        children.forEach { child ->
            child.translationX = if (recipe.reduced) 0f else offset
            if (child.translationX != 0f) {
                val ticket = ImeMotionGate.begin(child)
                child.animate().translationX(0f).setDuration(recipe.durationMs)
                    .setListener(object : android.animation.AnimatorListenerAdapter() {
                        override fun onAnimationEnd(animation: android.animation.Animator) { ImeMotionGate.end(child, ticket) }
                        override fun onAnimationCancel(animation: android.animation.Animator) { ImeMotionGate.end(child, ticket) }
                    }).setInterpolator(android.view.animation.DecelerateInterpolator()).start()
            }
        }
    }
}
