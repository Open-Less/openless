package com.openless.app

import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout

/** Non-grid panels keep their header and original pointer stream during dictation. */
internal class ImePanelVoiceHost(
    content: View, private val palette: ImePalette, private val english: Boolean,
    private val finish: (ImeVoiceSlide.Target) -> Unit,
) : FrameLayout(content.context) {
    private fun dp(n: Int) = (resources.displayMetrics.density * n).toInt()
    private val slide = ImeVoiceSlide()
    private var pointer = -1
    private var caption = ""
    private var targets: ImeVoiceTargetRow? = null
    private val sheet by lazy {
        ImeVoiceOverlay(context, palette).also { overlay ->
            overlay.setOnClickListener { if (!slide.active) finish(ImeVoiceSlide.Target.NORMAL) }
            addView(overlay, LayoutParams(-1, -1).apply { topMargin = dp(40) })
        }
    }
    init { addView(content, LayoutParams(-1, -1)) }
    fun beginHold() {
        if (pointer < 0) return
        slide.start(0f)
        targets = ImeVoiceTargetRow(context, palette, english).also { sheet.addView(it, 0, android.widget.LinearLayout.LayoutParams(-1, dp(66))) }
        render("", true, false, null)
    }
    fun render(message: String, recording: Boolean, busy: Boolean, level: Float?) {
        caption = if (recording) message else ""
        if (!recording && !busy && slide.active) reset(true)
        if (recording || busy || childCount > 1) sheet.render(message, recording, busy, level, english, slide.target.takeIf { slide.active })
    }
    private fun reset(cancel: Boolean): ImeVoiceSlide.Target? {
        val result = slide.finish(cancel) ?: return null
        targets?.let { sheet.removeView(it) }; targets = null
        return result
    }
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) pointer = event.getPointerId(0)
        val index = event.findPointerIndex(pointer)
        val cancelled = action == MotionEvent.ACTION_CANCEL || index < 0
        val terminal = cancelled || action == MotionEvent.ACTION_UP || (action == MotionEvent.ACTION_POINTER_UP && index == event.actionIndex)
        val row = targets
        if (row != null && !cancelled) {
            val before = slide.target
            val target = slide.moveInVisibleTargets(event.rawX + event.getX(index) - event.x,
                event.rawY + event.getY(index) - event.y, row.visibleTargetRects())
            if (before != target) { row.select(target); render(caption, true, false, null) }
        }
        val handled = super.dispatchTouchEvent(event)
        if (terminal) { pointer = -1; reset(cancelled)?.let(finish) }
        return handled || row != null
    }
    override fun onDetachedFromWindow() {
        pointer = -1; reset(true)?.let(finish)
        super.onDetachedFromWindow()
    }
}
