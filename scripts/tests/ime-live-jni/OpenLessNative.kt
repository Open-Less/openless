package com.openless.app

/** Host-JVM test declaration only. Production declaration remains OpenLessNative.kt and is
 * compiled by the Android app. JNI symbol/class/signature are intentionally identical. */
object OpenLessNative {
    @JvmStatic external fun nativeImeActorLiveCall(operation: String, handle: String, payload: String): String
}
