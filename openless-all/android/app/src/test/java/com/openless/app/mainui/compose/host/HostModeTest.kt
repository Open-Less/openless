package com.openless.app.mainui.compose.host

import android.content.Intent
import org.junit.Assert.assertEquals
import org.junit.Test

class HostModeTest {
    @Test fun defaultsToViewsWithoutAnExplicitCandidate() {
        assertEquals(HostMode.VIEWS, HostModeResolver.resolve(Intent(), debuggable = true))
    }

    @Test fun explicitDebugCandidateSelectsCompose() {
        val intent = Intent().putExtra(HostModeResolver.EXTRA_COMPOSE_CANDIDATE, true)
        assertEquals(HostMode.COMPOSE, HostModeResolver.resolve(intent, debuggable = true))
    }

    @Test fun releaseGateRejectsComposeCandidate() {
        val intent = Intent().putExtra(HostModeResolver.EXTRA_COMPOSE_CANDIDATE, true)
        assertEquals(HostMode.VIEWS, HostModeResolver.resolve(intent, debuggable = false))
    }

    @Test fun explicitRollbackWinsOverCandidate() {
        val intent = Intent()
            .putExtra(HostModeResolver.EXTRA_COMPOSE_CANDIDATE, true)
            .putExtra(HostModeResolver.EXTRA_FORCE_VIEWS, true)
        assertEquals(HostMode.VIEWS, HostModeResolver.resolve(intent, debuggable = true))
    }
}
