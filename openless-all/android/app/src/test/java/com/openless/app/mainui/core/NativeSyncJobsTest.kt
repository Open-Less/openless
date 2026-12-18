package com.openless.app.mainui.core

import android.app.job.JobScheduler
import android.content.Context
import org.robolectric.RuntimeEnvironment
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class NativeSyncJobsTest {
    private fun status() = JSONObject().put("enabled", true).put("authState", "signed_in")
        .put("keyState", "unlocked").put("syncState", "ready").put("recoveryRequired", false)
    @Test fun onlyReadySignedInUnlockedSyncMayRun() {
        assertTrue(NativeSyncJobs.canSync(status()))
        for ((key, value) in listOf("enabled" to false, "authState" to "expired", "keyState" to "locked",
            "syncState" to "conflict", "syncState" to "failed", "syncState" to "outcome_unknown",
            "syncState" to "recovery_required", "recoveryRequired" to true)) {
            assertFalse("$key=$value", NativeSyncJobs.canSync(status().put(key, value)))
        }
    }
    @Test fun jobsArePersistentNetworkConstrainedIdempotentAndCancelledOnDisable() {
        val context = RuntimeEnvironment.getApplication()
        val scheduler = context.getSystemService(JobScheduler::class.java)
        scheduler.cancelAll()
        NativeSyncJobs.reconcile(context, status())
        NativeSyncJobs.reconcile(context, status())
        assertEquals(1, scheduler.allPendingJobs.size)
        val job: android.app.job.JobInfo = scheduler.getPendingJob(NativeSyncJobs.JOB_ID)!!
        assertTrue(job.isPersisted); assertTrue(job.isPeriodic)
        assertEquals(android.app.job.JobInfo.NETWORK_TYPE_ANY, job.networkType)
        assertEquals(900_000L, job.intervalMillis)
        NativeSyncJobs.reconcile(context, status().put("enabled", false))
        assertNull(scheduler.getPendingJob(NativeSyncJobs.JOB_ID))
    }
}
