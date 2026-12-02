package com.openless.app.mainui.core

import com.openless.app.mainui.navigation.NativeSettingsRoute
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.junit.Assert.*
import org.junit.Test

class NativeSettingsRouteTest {
    @Test fun explicitAncestryPreservesSourceWhileRootModelEntryHasNoParent() {
        val diagnostics = NativeSettingsRoute(Page.DIAGNOSTICS)
        val channels = diagnostics.child(Page.CHANNELS)
        val model = channels.child(Page.LOCAL_MODELS)
        assertEquals(channels, model.parent)
        assertEquals(diagnostics, model.parent!!.parent)
        assertNull(model.parent!!.parent!!.parent)
        assertNull(NativeSettingsRoute(Page.LOCAL_MODELS, ancestors = emptyList()).parent)
        assertEquals(NativeSettingsRoute(Page.CHANNELS), NativeSettingsRoute(Page.ASR_EDITOR, "channel").parent)
        assertEquals(Page.INPUT, NativeSettingsRoute(Page.INPUT).child(Page.SHIZUKU).parent!!.page)
    }
    @Test fun cyclesAndUnboundedSettingsStacksAreRejected() {
        assertThrows(IllegalArgumentException::class.java) { NativeSettingsRoute(Page.INPUT, ancestors = listOf(Page.INPUT)) }
        assertThrows(IllegalArgumentException::class.java) { NativeSettingsRoute(Page.ABOUT, ancestors = listOf(Page.INPUT, Page.INPUT)) }
    }
}
