package com.openless.app.mainui.compose.bridge

import com.openless.app.mainui.core.NativeCoreEvents

fun interface Issue14EventSubscription {
    fun close()
}

fun interface Issue14EventSource {
    fun observe(listener: NativeCoreEvents.Listener): Issue14EventSubscription
}

object NativeIssue14EventSource : Issue14EventSource {
    override fun observe(listener: NativeCoreEvents.Listener): Issue14EventSubscription {
        val subscription = NativeCoreEvents.observe(listener)
        return Issue14EventSubscription { subscription.close() }
    }
}
