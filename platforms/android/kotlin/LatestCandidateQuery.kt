package com.openless.app

import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

/** One FIFO worker for English Rime state and learning. Only replaceable lookups
 * may be removed, and the newest always goes to the tail, after earlier edits. */
internal class LatestCandidateQuery {
    private val worker = ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS, LinkedBlockingQueue()) { task ->
        Thread(task, "openless-english-candidate").apply { isDaemon = true }
    }
    private var pending: Runnable? = null

    @Synchronized fun lookup(query: () -> Unit) {
        cancelPending()
        val task = object : Runnable {
            override fun run() {
                synchronized(this@LatestCandidateQuery) {
                    if (pending !== this) return
                    pending = null
                }
                query()
            }
        }
        pending = task
        worker.execute(task)
    }

    @Synchronized fun cancelPending() {
        pending?.let { worker.remove(it) }
        pending = null
    }

    fun execute(action: () -> Unit) = worker.execute(action)
    fun shutdown() = worker.shutdown()
}
