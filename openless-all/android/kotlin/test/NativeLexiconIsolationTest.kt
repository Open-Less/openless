package com.openless.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Test

/** The host JVM intentionally has no Android Rime shared library. */
class NativeLexiconIsolationTest {
    @Test fun accessingNativeAssetStagingDoesNotRequireLegacyJni() {
        val prepare = OpenLessRime::prepareNativeLexicon
        assertNotNull(prepare)
        assertFalse(OpenLessRime.isReady)
    }
}
