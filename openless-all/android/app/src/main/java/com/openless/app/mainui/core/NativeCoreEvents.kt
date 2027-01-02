package com.openless.app.mainui.core

import android.os.Handler
import android.os.Looper
import java.io.Closeable
import java.lang.ref.WeakReference
import java.util.concurrent.atomic.AtomicReference

/** Dispatches native Core events to main-thread listeners. */
object NativeCoreEvents {
    interface Listener { fun onCoreEvent(kind: String, payloadJson: String) }
    private val main = Handler(Looper.getMainLooper())
    private val lock = Any()
    private var nextId = 0L
    private val listeners = mutableMapOf<Long, WeakReference<Subscription>>()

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
        if (kind !in setOf("backend:event", "backend:resync", "backend:bootstrap", "capture:event", "android:overlay-state", "android:restore-target")) return
        if (payloadJson.length > 1_048_576) return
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
