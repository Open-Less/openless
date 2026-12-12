package com.openless.app

/** One capture, one terminal decision; coordinates share the target host's coordinate system. */
internal class ImeVoiceSlide {
    enum class Target { NORMAL, CANCEL, TRANSLATE, POLISH }
    var active = false; private set
    var target = Target.NORMAL; private set
    private var originY = 0f
    fun start(y: Float) { active = true; originY = y; target = Target.NORMAL }
    fun move(x: Float, y: Float, width: Float, threshold: Float): Target {
        if (!active) return target
        target = when {
            width <= 0 || x < 0 || x >= width -> Target.CANCEL
            originY - y < threshold -> Target.NORMAL
            x < width / 3 -> Target.CANCEL
            x < width * 2 / 3 -> Target.TRANSLATE
            else -> Target.POLISH
        }
        return target
    }
    /** Physical screen bounds are taken from the actual rendered overlay. */
    fun moveInTargets(x: Float, y: Float, left: Float, top: Float, right: Float, bottom: Float,
        firstRight: Float = left + (right - left) / 3f,
        secondRight: Float = left + (right - left) * 2f / 3f): Target {
        if (!active) return target
        target = when {
            right <= left || bottom <= top -> Target.NORMAL
            y >= bottom -> Target.NORMAL
            y < top || x < left || x >= right -> Target.CANCEL
            x < firstRight -> Target.CANCEL
            x < secondRight -> Target.TRANSLATE
            else -> Target.POLISH
        }
        return target
    }
    /** Only visible target rectangles admit an action; transparent gutters stay NORMAL. */
    fun moveInVisibleTargets(x: Float, y: Float, rects: List<android.graphics.Rect>): Target {
        if (!active) return target
        val index = rects.indexOfFirst { !it.isEmpty && x >= it.left && x < it.right && y >= it.top && y < it.bottom }
        target = when (index) { 0 -> Target.CANCEL; 1 -> Target.TRANSLATE; 2 -> Target.POLISH; else -> Target.NORMAL }
        return target
    }
    fun finish(cancelled: Boolean = false): Target? {
        if (!active) return null
        active = false
        val result = if (cancelled) Target.CANCEL else target
        target = Target.NORMAL
        return result
    }
}
