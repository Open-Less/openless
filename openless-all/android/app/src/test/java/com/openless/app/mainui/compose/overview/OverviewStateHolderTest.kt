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

    private class CloseReentrantPort : OverviewPort {
        var observed = 0
        var closed = 0
        var onClose: (() -> Unit)? = null

        override fun observe(listener: (OverviewNativeSnapshot) -> Unit): AutoCloseable {
            observed++
            return AutoCloseable {
                closed++
                onClose?.invoke()
            }
        }
        override fun retryStartup() = Unit
        override fun retryHistory() = Unit
        override fun retryActivity() = Unit
        override fun requestMicrophonePermission() = Unit
        override fun startRecording() = Unit
        override fun stopRecording() = Unit
        override fun cancelRecording() = Unit
        override fun copyResult(text: String) = Unit
        override fun openHistory() = Unit
        override fun openSettings() = Unit
    }

    @Test fun intentsDispatchExactlyOnceAndBlankCopyIsIgnored() {
        val port = FakePort()
        val holder = OverviewStateHolder(port, "2026-12-10")
        holder.start()
        holder.dispatch(OverviewIntent.StartRecording)
        holder.dispatch(OverviewIntent.StopRecording)
        holder.dispatch(OverviewIntent.CopyResult(""))
        holder.dispatch(OverviewIntent.CopyResult("result"))
        holder.dispatch(OverviewIntent.CopyResult("x".repeat(MAX_OVERVIEW_CLIPBOARD_CODE_POINTS + 10_000)))
        holder.dispatch(OverviewIntent.CopyResult(" \n\t".repeat(10_000)))
        holder.dispatch(OverviewIntent.CopyResult("x".repeat(1_000)))
        assertEquals(
            listOf(
                "start",
                "stop",
                "copy:result",
                "copy:${"x".repeat(MAX_OVERVIEW_CLIPBOARD_CODE_POINTS)}",
                "copy:${"x".repeat(1_000)}",
            ),
            port.intents,
        )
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

    @Test fun subscriptionCloseReentrantStartKeepsNewGenerationOwned() {
        val port = CloseReentrantPort()
        lateinit var holder: OverviewStateHolder
        holder = OverviewStateHolder(port, "2026-12-10")
        port.onClose = { if (port.closed == 1) holder.start() }
        holder.start()
        holder.stop()
        assertEquals(2, port.observed)
        assertEquals(1, port.closed)
        holder.stop()
        assertEquals(2, port.closed)
    }
}