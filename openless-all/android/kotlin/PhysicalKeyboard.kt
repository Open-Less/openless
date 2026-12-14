package com.openless.app

import android.content.res.Configuration
import android.view.KeyEvent

internal object PhysicalKeyboard {
    fun connected(config: Configuration) = config.keyboard == Configuration.KEYBOARD_QWERTY &&
        config.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO

    fun compact(connected: Boolean, physicalInput: Boolean, plainTyping: Boolean) =
        (connected || physicalInput) && plainTyping

    enum class Shortcut { VOICE, LANGUAGE }

    fun shortcut(key: Int, ctrl: Boolean, shift: Boolean, other: Boolean, voiceEnabled: Boolean): Shortcut? = when {
        other -> null
        ctrl && !shift && key == KeyEvent.KEYCODE_SPACE -> Shortcut.LANGUAGE
        !voiceEnabled -> null
        ctrl && shift && key == KeyEvent.KEYCODE_V -> Shortcut.VOICE
        !ctrl && !shift && (key == KeyEvent.KEYCODE_F4 || key == KeyEvent.KEYCODE_VOICE_ASSIST) -> Shortcut.VOICE
        else -> null
    }

    class ShiftTap {
        private var pending: Int? = null
        fun down(key: Int, alone: Boolean) {
            pending = key.takeIf { pending == null && alone && isShift(key) }
        }
        fun up(key: Int, canceled: Boolean): Boolean {
            val toggle = pending == key && !canceled
            reset()
            return toggle
        }
        fun reset() { pending = null }
        private fun isShift(key: Int) = key == KeyEvent.KEYCODE_SHIFT_LEFT || key == KeyEvent.KEYCODE_SHIFT_RIGHT
    }

    const val PAGE_SIZE = 9
    fun pageDelta(key: Int) = when (key) {
        KeyEvent.KEYCODE_MINUS, KeyEvent.KEYCODE_LEFT_BRACKET -> -PAGE_SIZE
        KeyEvent.KEYCODE_EQUALS, KeyEvent.KEYCODE_RIGHT_BRACKET -> PAGE_SIZE
        else -> 0
    }
    fun pageStart(current: Int) = current.coerceAtLeast(0) / PAGE_SIZE * PAGE_SIZE
    fun selection(key: Int, current: Int): Int? = when (key) {
        KeyEvent.KEYCODE_SPACE -> pageStart(current)
        in KeyEvent.KEYCODE_1..KeyEvent.KEYCODE_9 -> pageStart(current) + key - KeyEvent.KEYCODE_1
        else -> null
    }
}
