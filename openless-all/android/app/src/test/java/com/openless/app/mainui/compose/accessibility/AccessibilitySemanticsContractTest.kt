package com.openless.app.mainui.compose.accessibility

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AccessibilitySemanticsContractTest {
    @Test
    fun activationPolicyCanDisableOneInputPathWithoutChangingTheOthers() {
        val policy = ActivationPolicy(
            touchEnabled = true,
            keyboardEnabled = false,
            switchAccessEnabled = true,
        )

        assertTrue(policy.allows(ActivationInput.TOUCH))
        assertFalse(policy.allows(ActivationInput.KEYBOARD))
        assertTrue(policy.allows(ActivationInput.SWITCH_ACCESS))
    }
}
