package com.openless.app

import android.view.KeyEvent
import android.view.inputmethod.InputConnection

/** Let the editor own atomic spans and Unicode boundaries. Never retry an
 * accepted/unknown key event with a UTF-16 deletion (that can delete twice). */
internal object ImeOrdinaryBackspace {
    fun send(connection: InputConnection) {
        if (!connection.getSelectedText(0).isNullOrEmpty()) {
            connection.commitText("", 1)
        } else {
            connection.sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DEL))
            connection.sendKeyEvent(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_DEL))
        }
    }
}
