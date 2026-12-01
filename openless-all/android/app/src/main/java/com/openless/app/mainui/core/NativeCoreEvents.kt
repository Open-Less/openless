package com.openless.app.mainui.core

import android.os.Handler
import android.os.Looper
import java.io.Closeable
import java.lang.ref.WeakReference
import java.util.concurrent.atomic.AtomicReference

/** JNI event receiver separate from existing IME/overlay listeners.
 * UI access stays on the main thread; no Activity/View is retained by native
 * worker callbacks. https://developer.android.com/topic/performance/threads
 */
object NativeCoreEvents {
    interface Listener { fun onCoreEvent(kind: String, payloadJson: String) }
    private val main = Handler(Looper.getMainLooper())
    private val lock = Any()
    private var nextId = 0L
    private val listeners = mutableMapOf<Long, WeakReference<Subscription>>()

    /** Caller must retain this token and close it when its UI lifetime ends. */
    class Subscription internal constructor(internal val id: Long, listener: Listener) : Closeable {
        internal val receiver = AtomicReference<Listener?>(listener)
        override fun close() {
            receiver.set(null)
            synchronized(lock) { listeners.remove(id) }
        }
    }

    fun observe(listener: Listener): Subscription = synchronized(lock) {
        val token = Subscription(++nextId, listener)
        listeners[token.id] = WeakReference(token)
        token
    }

    @JvmStatic
    fun onCoreEvent(kind: String, payloadJson: String) {
        if (kind !in setOf("backend:event", "backend:resync", "backend:bootstrap", "capture:event", "android:overlay-state")) return
        if (payloadJson.length > 1_048_576) return
        // Only data is captured by the posted work. Look up live receivers at
        // delivery, so unsubscribe clears a destroyed screen immediately.
        val ids = synchronized(lock) { listeners.keys.toList() }
        main.post {
            for (id in ids) {
                val token = synchronized(lock) {
                    val current = listeners[id]?.get()
                    if (current == null) listeners.remove(id)
                    current
                }
                token?.receiver?.get()?.onCoreEvent(kind, payloadJson)
            }
        }
    }
}
