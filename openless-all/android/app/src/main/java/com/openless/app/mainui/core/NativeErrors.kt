package com.openless.app.mainui.core

/** Pure error copy helper: formatting an error never initializes JNI or pools. */
object NativeErrors {
    fun message(error: Throwable): String = when (error) {
        is LinkageError -> "Native library or binding is not ready"
        else -> error.message?.take(400) ?: "Native operation failed; please retry"
    }
}
