package com.openless.app

/** Presentation only: never modifies key actions or committed Unicode. */
internal enum class ImeKeyboardForm(val title: String) {
    Normal("普通"), Left("左单手"), Right("右单手"), Floating("悬浮"), Split("拇指分体");
    fun next() = entries[(ordinal + 1) % entries.size]
    fun insets(width: Int, floatingOffset: Float = 0.5f): Pair<Int, Int> {
        val gap = (width.coerceAtLeast(0) * when (this) {
            Left, Right -> 0.24f
            Floating -> 0.20f
            else -> 0f
        }).toInt()
        val left = when (this) {
            Right -> gap
            Floating -> (gap * floatingOffset.coerceIn(0f, 1f)).toInt()
            else -> 0
        }
        return left to gap - left
    }
}

internal enum class ImeLocalFont(val title: String, val family: String?) {
    System("系统默认", null), Sans("无衬线", "sans-serif"), Serif("衬线", "serif"), Mono("等宽", "monospace");
    fun next() = entries[(ordinal + 1) % entries.size]
}
