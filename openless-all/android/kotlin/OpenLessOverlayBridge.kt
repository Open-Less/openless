package com.openless.app

import android.os.Handler
import android.os.Looper
import androidx.annotation.Keep

/** The standalone host can deny direct service starts; legacy keeps its own authority. */
interface OpenLessOverlayAuthority {
    fun allowsNativeOverlay(): Boolean
    fun nativeOverlayStateChanged()
}

/** Rust calls back into this object to refresh overlay UI state. */
@Keep
object OpenLessOverlayBridge {
    private val mainHandler = Handler(Looper.getMainLooper())

    @Volatile var listener: OverlayStateListener? = null
    @Volatile var imeListener: OverlayStateListener? = null
    @Volatile var imeSessionListener: ((String) -> Unit)? = null

    interface OverlayStateListener {
        fun onCapsuleStateChanged(state: String, message: String?, level: Float)

        /** Called only after the overlay start request returns its own backend session id. */
        fun onOverlaySessionStarted(startGeneration: Long, sessionId: String) = Unit

        /** Called when the overlay start request fails before a session exists. */
        fun onOverlaySessionStartFailed(startGeneration: Long, message: String?) = Unit

        /** Legacy observers can keep implementing only the original callback. */
        fun onCapsuleStateChangedWithSession(state: String, message: String?, level: Float, sessionId: String?) {
            onCapsuleStateChanged(state, message, level)
        }
    }

    @Keep
    @JvmStatic
    fun onCapsuleStateChanged(state: String, message: String?, level: Float) {
        onCapsuleStateChangedWithSession(state, message, level, null)
    }

    @Keep
    @JvmStatic
    fun onCapsuleStateChangedWithSession(state: String, message: String?, level: Float, sessionId: String?) {
        val identity = sessionId?.takeUnless { it.isBlank() }
        mainHandler.post {
            listener?.onCapsuleStateChangedWithSession(state, message, level, identity)
            imeListener?.onCapsuleStateChangedWithSession(state, message, level, identity)
        }
    }

    @Keep
    @JvmStatic
    fun onOverlaySessionStarted(startGeneration: Long, sessionId: String) {
        mainHandler.post {
            val hasListener = listener != null
            listener?.onOverlaySessionStarted(startGeneration, sessionId)
            imeListener?.onOverlaySessionStarted(startGeneration, sessionId)
            if (!hasListener) {
                runCatching { OpenLessNative.nativeCancelDictationSession(sessionId) }
            }
        }
    }

    @Keep
    @JvmStatic
    fun onOverlaySessionStartFailed(startGeneration: Long, message: String?) {
        mainHandler.post {
            listener?.onOverlaySessionStartFailed(startGeneration, message)
            imeListener?.onOverlaySessionStartFailed(startGeneration, message)
        }
    }

    @Keep
    @JvmStatic
    fun onImeSessionEvent(json: String) {
        mainHandler.post { imeSessionListener?.invoke(json) }
    }

    @Keep
    @JvmStatic
    fun showToast(message: String) {
        mainHandler.post {
            val service = OpenLessOverlayService.instance ?: return@post
            OpenLessNativeNotice.makeText(
                    service.applicationContext,
                    message,
                    android.widget.Toast.LENGTH_SHORT,
                )
                .show()
        }
    }
}
