package com.openless.app.mainui.compose.host

import android.content.Intent

/** Renderer selection is resolved once at the Activity host boundary. */
enum class HostMode { VIEWS, COMPOSE }

object HostModeResolver {
    const val EXTRA_COMPOSE_CANDIDATE = "com.openless.app.native.COMPOSE_CANDIDATE"
    const val EXTRA_FORCE_VIEWS = "com.openless.app.native.FORCE_VIEWS"

    fun resolve(intent: Intent?, debuggable: Boolean): HostMode = when {
        intent?.getBooleanExtra(EXTRA_FORCE_VIEWS, false) == true -> HostMode.VIEWS
        debuggable && intent?.getBooleanExtra(EXTRA_COMPOSE_CANDIDATE, false) == true -> HostMode.COMPOSE
        else -> HostMode.COMPOSE
    }
}
