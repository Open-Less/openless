package com.openless.app.mainui.core

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.util.Log
import org.json.JSONObject

/** System-owned wakeups, not a microphone/foreground service or a permanent process. */
internal object NativeSyncJobs {
    const val JOB_ID = 0x4f4c53
    fun enabled(status: JSONObject) = status.optBoolean("enabled")
    fun canSync(status: JSONObject) = enabled(status) && status.optString("authState") == "signed_in" &&
        status.optString("keyState") == "unlocked" && status.optString("syncState") in setOf("ready", "pending") &&
        !status.optBoolean("recoveryRequired")

    fun reconcile(context: Context, status: JSONObject) {
        runCatching { schedule(context, status) }.onFailure {
            // A successful Core mutation must never become an unknown IPC outcome
            // just because a vendor scheduler rejected the optional wakeup.
            Log.w("OpenLessSync", "Background sync scheduling unavailable")
        }
    }
    private fun schedule(context: Context, status: JSONObject) {
        val scheduler = context.getSystemService(JobScheduler::class.java) ?: return
        if (!enabled(status)) { scheduler.cancel(JOB_ID); return }
        if (scheduler.getPendingJob(JOB_ID) != null) return
        val job = JobInfo.Builder(JOB_ID, ComponentName(context, NativeSyncJobService::class.java))
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            .setPersisted(true)
            .setPeriodic(15 * 60_000L)
            .setBackoffCriteria(30_000L, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
            .build()
        if (scheduler.schedule(job) != JobScheduler.RESULT_SUCCESS) Log.w("OpenLessSync", "Background sync scheduling rejected")
    }
}

/** Scope retirement prevents stale callbacks completing a stopped/replaced job. Core owns all
 * sign-in, key recovery, consent, CAS and conflicts; a system wakeup never enables/unlocks sync. */
class NativeSyncJobService : JobService() {
    private var scope: NativeCommandQueue.Scope? = null
    override fun onStartJob(params: JobParameters): Boolean {
        scope?.close()
        val current = NativeRuntime.openScreenScope().also { scope = it }
        fun finish(retry: Boolean) {
            if (scope !== current) return
            scope = null; current.close(); jobFinished(params, retry)
        }
        NativeRuntime.initialize(this, current) { boot ->
            if (scope !== current) return@initialize
            if (boot.isFailure) { finish(true); return@initialize }
            NativeRuntime.invoke(current, "cloud_sync_e2ee_status", decode = { it as JSONObject }) { reply ->
                if (scope !== current) return@invoke
                val status = reply.getOrNull()
                if (status == null) { finish(true); return@invoke }
                if (!NativeSyncJobs.canSync(status)) { finish(false); return@invoke }
                NativeRuntime.invoke(current, "cloud_sync_e2ee_sync_now", decode = { it as JSONObject }) { result ->
                    // Never automatically repeat a failed/unknown PUT. Core reconciles pending
                    // outcomes on its next safe startup; network wakeups are not user consent.
                    if (result.isFailure) Log.w("OpenLessSync", "Background sync needs review; no immediate retry")
                    finish(false)
                }
            }
        }
        return true
    }
    override fun onStopJob(params: JobParameters): Boolean {
        scope?.close(); scope = null
        return true
    }
    override fun onDestroy() { scope?.close(); scope = null; super.onDestroy() }
}
