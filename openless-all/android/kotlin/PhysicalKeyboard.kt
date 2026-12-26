package com.openless.app

import android.content.res.Configuration
import android.view.InputDevice
import android.view.KeyEvent
import android.view.inputmethod.InputConnection

internal object PhysicalKeyboard {
    fun physical(event: KeyEvent) = event.flags and (KeyEvent.FLAG_SOFT_KEYBOARD or KeyEvent.FLAG_VIRTUAL_HARD_KEY) == 0 &&
        event.isFromSource(InputDevice.SOURCE_KEYBOARD) && event.device?.isVirtual == false

    fun otherModifier(event: KeyEvent) = event.isAltPressed || event.isMetaPressed ||
        event.isFunctionPressed || event.isSymPressed

    fun numpadDigit(key: Int) = key in KeyEvent.KEYCODE_NUMPAD_0..KeyEvent.KEYCODE_NUMPAD_9

    fun candidateKey(key: Int) = if (numpadDigit(key)) KeyEvent.KEYCODE_0 + key - KeyEvent.KEYCODE_NUMPAD_0 else key

    /** A key held across a settings/focus change must not produce a fresh press
     * or an orphan UP in the next editor. Only a draft receives forwarded edges. */
    class Presses {
        private class Press(val downTime: Long, var draft: InputConnection?, var repeatable: Boolean)
        private val held = mutableMapOf<Pair<Int, Int>, Press>()
        private fun KeyEvent.id() = deviceId to keyCode
        private fun KeyEvent.press() = held[id()]?.takeIf { it.downTime == downTime }

        fun consume(event: KeyEvent, draft: InputConnection? = null, repeatable: Boolean = false): Boolean {
            if (event.repeatCount == 0) held[event.id()] = Press(event.downTime, draft, repeatable)
            return true
        }

        fun owns(event: KeyEvent) = event.press() != null
        fun canRepeat(event: KeyEvent, draft: InputConnection?) = event.press()?.let {
            it.repeatable && it.draft === draft
        } == true

        fun release(event: KeyEvent): Boolean {
            val press = event.press() ?: return false
            held.remove(event.id())
            press.draft?.sendKeyEvent(event)
            return true
        }

        fun cancel() {
            held.forEach { (id, press) ->
                press.repeatable = false
                val target = press.draft ?: return@forEach
                press.draft = null
                target.sendKeyEvent(KeyEvent(press.downTime, android.os.SystemClock.uptimeMillis(), KeyEvent.ACTION_UP,
                    id.second, 0, 0, id.first, 0, KeyEvent.FLAG_CANCELED, InputDevice.SOURCE_KEYBOARD))
            }
        }
    }

    fun connected(config: Configuration) = config.keyboard == Configuration.KEYBOARD_QWERTY &&
        config.hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO

    fun compact(physicalInput: Boolean, plainTyping: Boolean) = physicalInput && plainTyping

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
        private var pending: Pair<Int, Int>? = null
        fun down(key: Int, alone: Boolean, device: Int = 0) {
            pending = if (pending == null && alone && isShift(key)) device to key else null
        }
        fun up(key: Int, canceled: Boolean, device: Int = 0): Boolean {
            val toggle = pending == (device to key) && !canceled
            reset()
            return toggle
        }
        fun reset() { pending = null }
        private fun isShift(key: Int) = key == KeyEvent.KEYCODE_SHIFT_LEFT || key == KeyEvent.KEYCODE_SHIFT_RIGHT
    }

    const val PAGE_SIZE = 9
    fun pageDelta(key: Int) = when (key) {
        KeyEvent.KEYCODE_MINUS, KeyEvent.KEYCODE_LEFT_BRACKET, KeyEvent.KEYCODE_PAGE_UP -> -PAGE_SIZE
        KeyEvent.KEYCODE_EQUALS, KeyEvent.KEYCODE_RIGHT_BRACKET, KeyEvent.KEYCODE_PAGE_DOWN -> PAGE_SIZE
        else -> 0
    }
    fun pageStart(current: Int) = current.coerceAtLeast(0) / PAGE_SIZE * PAGE_SIZE
    fun selection(key: Int, current: Int): Int? = when (key) {
        KeyEvent.KEYCODE_SPACE -> pageStart(current)
        in KeyEvent.KEYCODE_1..KeyEvent.KEYCODE_9 -> pageStart(current) + key - KeyEvent.KEYCODE_1
        else -> null
    }
}
