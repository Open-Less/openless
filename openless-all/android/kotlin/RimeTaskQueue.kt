package com.openless.app

import java.util.concurrent.Callable
import java.util.concurrent.ExecutionException
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.Semaphore
import java.util.concurrent.atomic.AtomicBoolean

/** Input (including editor delivery and ack) and session-closing maintenance share one queue. */
internal object RimeTaskQueue {
    @Volatile private var workerThread: Thread? = null
    // Input admission is bounded separately: teardown/maintenance must always
    // enter the serial lane, even when slow initialization fills input capacity.
    const val INPUT_CAPACITY = 256
    private val inputSlots = Semaphore(INPUT_CAPACITY)
    val executor = ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS, LinkedBlockingQueue<Runnable>()) { task ->
        Thread(task, "openless-rime").apply { isDaemon = true; workerThread = this }
    }

    private class InputTask(val owner: Any, val action: () -> Unit, val completed: () -> Unit) : Runnable {
        private val finished = AtomicBoolean(false)
        fun finish() { if (finished.compareAndSet(false, true)) { inputSlots.release(); completed() } }
        override fun run() { try { action() } finally { finish() } }
    }

    fun offerInput(owner: Any, completed: () -> Unit = {}, action: () -> Unit): Boolean {
        if (!inputSlots.tryAcquire()) return false
        val task = InputTask(owner, action, completed)
        try { executor.execute(task) } catch (error: RuntimeException) { task.finish(); throw error }
        return true
    }

    fun cancelInput(owner: Any) {
        executor.queue.toTypedArray().forEach { task ->
            if (task is InputTask && task.owner === owner && executor.remove(task)) task.finish()
        }
    }

    fun <T> run(task: () -> T): T {
        if (Thread.currentThread() === workerThread) return task()
        return try {
            executor.submit(Callable { task() }).get()
        } catch (error: InterruptedException) {
            Thread.currentThread().interrupt()
            throw error
        } catch (error: ExecutionException) {
            throw error.cause ?: error
        }
    }
}
