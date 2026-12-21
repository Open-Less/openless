package com.openless.app.mainui.capture

import androidx.annotation.Keep

/** Lightweight JNI bridge for capture admission registry bookkeeping. */
@Keep
object CaptureNative {
    @Keep @JvmStatic external fun nativeControl(requestJson: String): String
}

fun interface CaptureControlTransport {
    fun control(requestJson: String): String
}
