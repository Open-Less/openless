package com.openless.app.mainui.capture

import androidx.annotation.Keep

/** Fast registry bookkeeping only. Never initializes Core, reads disk, performs
 * network work, requests a permission, or starts a recorder. Caller bootstraps
 * the native library separately before calling this production transport.
 */
@Keep
object CaptureNative {
    @Keep @JvmStatic external fun nativeControl(requestJson: String): String
}

fun interface CaptureControlTransport {
    fun control(requestJson: String): String
}
