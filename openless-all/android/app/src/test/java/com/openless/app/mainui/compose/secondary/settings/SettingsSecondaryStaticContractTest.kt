package com.openless.app.mainui.compose.secondary.settings

import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsSecondaryStaticContractTest {
    @Test
    fun staticContractMatchesDesignAcceptance() {
        val contract = SettingsSecondaryStaticContract()
        assertEquals(68f, contract.portalZIndex, 0f)
        assertEquals(66f, contract.pickerZIndex, 0f)
        assertEquals(4, contract.keyboardSnapCount)
        assertEquals(32, contract.sheetCornerRadiusDp)
        assertTrue(contract.sheetMasksUnderlyingPage)
        assertFalse(contract.toastBlocksPointerInput)
        assertTrue(OpenLessMochiAdapter.PINNED_SOURCE_REVISION == "ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3")
    }
}
