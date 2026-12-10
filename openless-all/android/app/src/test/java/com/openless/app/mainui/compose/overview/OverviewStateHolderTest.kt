package com.openless.app.mainui.compose.overview

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OverviewStateHolderTest {
    private class FakePort(private val emitOnObserve: Boolean = false) : OverviewPort {
        var listener: ((OverviewNativeSnapshot) -> Unit)? = null
        var closed = 0
        val intents = mutableListOf<String>()
        override fun observe(listener: (OverviewNativeSnapshot) -> Unit): AutoCloseable {
            this.listener = listener
            if (emitOnObserve) listener(OverviewNativeSnapshot(backend = OverviewBackendState.Error("sync")))
            return AutoCloseable { closed++ }
        }
        override fun retryStartup() { intents += "retry-startup" }
        override fun retryHistory() { intents += "retry-history" }
        override fun retryActivity() { intents += "retry-activity" }
        override fun requestMicrophonePermission() { intents += "permission" }
        override fun startRecording() { intents += "start" }
        override fun stopRecording() { intents += "stop" }
        override fun cancelRecording() { intents += "cancel" }
        override fun copyResult(text: String) { intents += "copy:$text" }
        override fun openHistory() { intents += "history" }
        override fun openSettings() { intents += "settings" }
    }

    @Test fun intentsDispatchExactlyOnceAndBlankCopyIsIgnored() {
        val port = FakePort()
        val holder = OverviewStateHolder(port, "2026-12-10")
        holder.start()
        holder.dispatch(OverviewIntent.StartRecording)
        holder.dispatch(OverviewIntent.StopRecording)
        holder.dispatch(OverviewIntent.CopyResult(""))
        holder.dispatch(OverviewIntent.CopyResult("result"))
        assertEquals(listOf("start", "stop", "copy:result"), port.intents)
    }

    @Test fun stoppedGenerationIgnoresLateSnapshotAndClosesObserver() {
        val port = FakePort()
        val holder = OverviewStateHolder(port, "2026-12-10")
        holder.start()
        val old = port.listener!!
        holder.stop()
        old(OverviewNativeSnapshot(backend = OverviewBackendState.Error("late")))
        assertFalse(holder.state.backend is OverviewBackendState.Error)
        assertEquals(1, port.closed)
        holder.dispatch(OverviewIntent.RetryStartup)
        assertTrue(port.intents.isEmpty())
    }

    @Test fun synchronousObserveStopClosesSubscriptionAfterObserveReturns() {
        val port = FakePort(emitOnObserve = true)
        lateinit var holder: OverviewStateHolder
        holder = OverviewStateHolder(port, "2026-12-10", onStateChanged = { holder.stop() })
        holder.start()
        assertEquals(1, port.closed)
    }
}