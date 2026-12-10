package com.openless.app.mainui.compose.overview

/**
 * Lifecycle-free state holder for the presentation seam. The host owns its lifecycle and
 * supplies a typed port; late snapshots from a stopped generation are ignored.
 */
class OverviewStateHolder(
    private val port: OverviewPort,
    private val today: String,
    initialSnapshot: OverviewNativeSnapshot = OverviewNativeSnapshot(),
    private val onStateChanged: (OverviewUiState) -> Unit = {},
) : AutoCloseable {
    var state: OverviewUiState = OverviewStateMapper.map(initialSnapshot, today)
        private set

    private var subscription: AutoCloseable? = null
    private var generation = 0L
    private var active = false
    private var closed = false

    fun start() {
        if (closed || active) return
        active = true
        val current = ++generation
        subscription = port.observe { snapshot ->
            if (active && !closed && current == generation) {
                publish(OverviewStateMapper.map(snapshot, today))
            }
        }
    }

    fun stop() {
        if (!active) return
        active = false
        generation++
        subscription?.close()
        subscription = null
    }

    fun dispatch(intent: OverviewIntent) {
        if (!active || closed) return
        when (intent) {
            OverviewIntent.RetryStartup -> port.retryStartup()
            OverviewIntent.RetryHistory -> port.retryHistory()
            OverviewIntent.RetryActivity -> port.retryActivity()
            OverviewIntent.RequestMicrophonePermission -> port.requestMicrophonePermission()
            OverviewIntent.StartRecording -> port.startRecording()
            OverviewIntent.StopRecording -> port.stopRecording()
            OverviewIntent.CancelRecording -> port.cancelRecording()
            is OverviewIntent.CopyResult -> if (intent.text.isNotBlank()) port.copyResult(intent.text)
            OverviewIntent.OpenHistory -> port.openHistory()
            OverviewIntent.OpenSettings -> port.openSettings()
        }
    }

    override fun close() {
        if (closed) return
        stop()
        closed = true
        generation++
    }

    private fun publish(next: OverviewUiState) {
        state = next
        onStateChanged(next)
    }
}
EOF