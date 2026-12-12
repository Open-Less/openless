package com.openless.app

import android.content.Context
import android.view.MotionEvent
import android.widget.FrameLayout

/** The common typing tree owns only this shell until handwriting is actually requested. */
internal class ImeLazyInkOverlay(context: Context, private val changed: (List<List<Pair<Float, Float>>>) -> Unit) : FrameLayout(context) {
    internal var content: ImeHandwritingView? = null; private set
    private fun ensureContent(): ImeHandwritingView = content ?: ImeHandwritingView(context, true, changed).also {
        content = it
        addView(it, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        if (width > 0 && height > 0) {
            it.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY))
            it.layout(0, 0, width, height)
        }
    }
    fun setInk(ink: List<List<Pair<Float, Float>>>) {
        if (ink.isNotEmpty()) ensureContent().setInk(ink) else content?.setInk(ink)
    }
    fun feed(event: MotionEvent) = ensureContent().feed(event)
    fun reset() { content?.reset() }
    fun release() { content?.reset(); removeAllViews(); content = null }
}
