package com.openless.app

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LatestCandidateQueryTest {
    @Test fun onlyNewestWaitingLookupRunsAfterLearning() {
        val worker = LatestCandidateQuery()
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val drained = CountDownLatch(1)
        val order = mutableListOf<Int>()
        try {
            worker.lookup { started.countDown(); release.await(); order += 0 }
            assertTrue(started.await(2, TimeUnit.SECONDS))
            repeat(100) { n -> worker.lookup { order += n + 1 } }
            worker.execute { order += 101 }
            worker.lookup { order += 102 }
            worker.cancelPending() // prefix cleared / suggestions disabled
            worker.lookup { order += 103 }
            worker.execute { drained.countDown() }
            release.countDown()
            assertTrue(drained.await(2, TimeUnit.SECONDS))
            assertEquals(listOf(0, 101, 103), order)
        } finally { release.countDown(); worker.shutdown() }
    }
}
