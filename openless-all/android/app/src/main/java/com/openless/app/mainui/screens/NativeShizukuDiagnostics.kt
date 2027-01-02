package com.openless.app.mainui.screens

import android.content.Context
import android.os.Handler
import android.os.Looper
import com.openless.app.OpenLessShizukuBridge
import org.json.JSONObject
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/** Read-only binder diagnostics. At most one running read and one coalesced refresh;
 * no Activity is passed to the worker, and close clears the UI receiver immediately.
 */
internal class NativeShizukuDiagnostics(
    context: Context,
    private val worker: Executor = executor,
    private val read: (Context) -> String = OpenLessShizukuBridge::getStatusJson,
    onResult: (Result<Status>) -> Unit
) : AutoCloseable {
    data class Status(val state: String, val operational: Boolean)
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val closed = AtomicBoolean(false)
    private var receiver: ((Result<Status>) -> Unit)? = onResult
    private var running = false
    private var again = false

    fun refresh() {
        check(Looper.myLooper() == Looper.getMainLooper())
        if (closed.get()) return
        if (running) { again = true; return }
        running = true
        try {
            worker.execute {
                if (closed.get()) return@execute
                val result = runCatching {
                    check(Looper.myLooper() != Looper.getMainLooper()) { "Binder diagnostics require a worker" }
                    val status = JSONObject(read(app))
                    Status(status.getString("state"), status.optJSONObject("accessibility")?.optBoolean("operational") == true)
                }
                if (!closed.get()) main.post {
                    running = false
                    if (!closed.get()) {
                        if (again) { again = false; refresh() } else receiver?.invoke(result)
                    }
                }
            }
        } catch (failure: java.util.concurrent.RejectedExecutionException) {
            running = false
            receiver?.invoke(Result.failure(failure))
        }
    }
    override fun close() {
        check(Looper.myLooper() == Looper.getMainLooper())
        closed.set(true); receiver = null; again = false
        main.removeCallbacksAndMessages(null)
    }
    companion object {
        private val executor = Executors.newSingleThreadExecutor { task ->
            Thread(task, "NativeShizukuDiagnostics").apply { isDaemon = true }
        }
    }
}
