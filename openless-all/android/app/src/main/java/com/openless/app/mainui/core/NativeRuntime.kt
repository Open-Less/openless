package com.openless.app.mainui.core

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import com.openless.app.OpenLessAppContext
import com.openless.app.OpenLessNative
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import org.json.JSONObject

/**
 * Process host wiring. Closing a screen scope never stops IME/overlay Core.
 * Native bootstrap/commands/JSON decoding NEVER wait on the UI thread: the
 * credential vault may itself marshal work to that thread.
 * https://developer.android.com/topic/performance/threads
 *
 * DATA_READY is deliberately not full IME/overlay/recording readiness. Screens
 * must use get_native_capabilities; this migration's data slice is not a user
 * replacement APK until every required port is implemented and verified.
 */
object NativeRuntime {
    private const val BOOTSTRAP = "__native_initialize"
    private val app = AtomicReference<Context?>()
    private val threadId = AtomicInteger()
    private val main = Handler(Looper.getMainLooper())
    private val workers = Executors.newFixedThreadPool(2) { work ->
        Thread({
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND)
            work.run()
        }, "OpenLessNative-${threadId.incrementAndGet()}").apply { isDaemon = true }
    }
    private val ui = Executor { work ->
        if (!main.post(work)) throw RejectedExecutionException("UI looper is unavailable")
    }
    private val queue = NativeCommandQueue(workers, ui) { command, args ->
        if (command == BOOTSTRAP) {
            OpenLessNative.nativeInitialize(checkNotNull(app.get()) { "Application context unavailable" })
        } else {
            OpenLessNative.nativeInvoke(command, args)
        }
    }
    private val processScope = queue.openScope()
    private val bootLock = Any()
    private var attemptInFlight = false
    private var dataReady = false
    private var lastAttempt = Long.MIN_VALUE
    private var lastError: String? = null
    private var overlaySupported = false
    private var distributionReady = false

    data class BootStatus(val attemptInFlight: Boolean, val dataReady: Boolean, val error: String?)

    private fun installContext(context: Context) {
        val application = requireNotNull(context.applicationContext) { "Application context required" }
        val previous = app.get()
        check(previous == null || previous.packageName == application.packageName) { "Application identity changed" }
        app.compareAndSet(null, application)
        OpenLessAppContext.initialize(application)
    }

    fun status(): BootStatus = synchronized(bootLock) { BootStatus(attemptInFlight, dataReady, lastError) }
    fun openScreenScope(): NativeCommandQueue.Scope = queue.openScope()
    fun canRunOverlay(): Boolean = synchronized(bootLock) { NativeOverlayPolicy.hostAllowsOverlay(distributionReady, overlaySupported) }

    /** Service/IME cold start: no Activity, no permission request, no blocking wait. */
    fun ensureStarted(context: Context, explicitRetry: Boolean = false) {
        installContext(context)
        val now = SystemClock.elapsedRealtime()
        synchronized(bootLock) {
            if (attemptInFlight || dataReady) return
            if (!explicitRetry && lastAttempt != Long.MIN_VALUE && now - lastAttempt < 30_000L) return
            attemptInFlight = true
            lastAttempt = now
            lastError = null
        }
        queue.submitDecoded(processScope, BOOTSTRAP, "{}", ::decodeStartup) { result ->
            synchronized(bootLock) {
                attemptInFlight = false
                dataReady = result.isSuccess
                lastError = result.exceptionOrNull()?.let(::readableError)
            }
            emitBootStatus()
            if (result.isSuccess) refreshCapabilities()
        }
    }

    private fun emitBootStatus() {
        val current = status()
        NativeCoreEvents.onCoreEvent("backend:bootstrap", JSONObject()
            .put("dataReady", current.dataReady)
            .put("attemptInFlight", current.attemptInFlight)
            .put("overlayAvailable", canRunOverlay())
            .put("error", current.error ?: JSONObject.NULL).toString())
    }

    private fun refreshCapabilities() {
        queue.submitDecoded(processScope, "get_native_capabilities", "{}", { raw ->
            val caps = replyValue(raw) as? JSONObject ?: error("Invalid native capabilities")
            check(caps.optString("contractVersion") == "2.0.0") { "Unsupported capability contract" }
            caps
        }) { result ->
            synchronized(bootLock) {
                overlaySupported = result.getOrNull()?.optJSONObject("platform")
                    ?.optBoolean("supportsOverlay", false) == true
                distributionReady = result.getOrNull()?.optBoolean("readyForDistribution", false) == true
            }
            emitBootStatus()
        }
    }

    /** Idempotent native initialization plus a screen-owned startup reply. */
    fun initialize(context: Context, scope: NativeCommandQueue.Scope, onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call {
        installContext(context)
        return queue.submitDecoded(scope, BOOTSTRAP, "{}", ::decodeStartup, onResult)
    }

    /** Decoders are data-only and execute on workers, never Activity methods. */
    fun <T> invoke(
        scope: NativeCommandQueue.Scope,
        command: String,
        args: JSONObject = JSONObject(),
        decode: (Any) -> T,
        onResult: (Result<T>) -> Unit,
    ): NativeCommandQueue.Call = queue.submitDecoded(scope, command, args.toString(),
        { raw -> decode(replyValue(raw)) }, onResult)

    private fun decodeStartup(raw: String): JSONObject {
        val startup = replyValue(raw) as? JSONObject ?: error("Invalid native startup reply")
        check(startup.optString("contractVersion") == "2.0.0") { "Unsupported native backend contract" }
        check(startup.optJSONObject("backend") != null) { "Missing data backend snapshot" }
        check(startup.optJSONObject("portStatus") != null) { "Missing host capability status" }
        return startup
    }

    private fun replyValue(raw: String): Any {
        val envelope = JSONObject(raw)
        if (!envelope.optBoolean("ok", false)) {
            throw IllegalStateException(envelope.optString("error", "Native command failed"))
        }
        check(envelope.has("value")) { "Missing native result value" }
        return envelope.get("value")
    }

    fun readableError(error: Throwable): String = when (error) {
        is LinkageError -> "原生库或接口尚未准备完成"
        else -> error.message?.take(400) ?: "原生操作失败，请重试"
    }
}
