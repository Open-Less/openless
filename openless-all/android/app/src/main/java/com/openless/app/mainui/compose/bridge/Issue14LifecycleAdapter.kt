package com.openless.app.mainui.compose.bridge

import android.content.Context

/** Lifecycle boundary for the presentation adapter; the UI receives only typed state/intents. */
class Issue14LifecycleAdapter(
    context: Context,
    port: Issue14NativePort,
    eventSource: Issue14EventSource = NativeIssue14EventSource,
    stateSink: Issue14StateSink = Issue14StateSink { },
    effectSink: Issue14EffectSink = Issue14EffectSink { },
) : AutoCloseable {
    private val appContext = context.applicationContext
    private val delegate = Issue14UiAdapter(port, eventSource, stateSink, effectSink)

    val state: Issue14UiState get() = delegate.state

    fun onStart() = delegate.start(appContext)
    fun onStop() = delegate.stop()
    fun dispatch(intent: Issue14UiIntent) = delegate.dispatch(intent)
    fun saveRestoration(): Issue14Restoration = delegate.saveRestoration()
    override fun close() = delegate.close()
}
