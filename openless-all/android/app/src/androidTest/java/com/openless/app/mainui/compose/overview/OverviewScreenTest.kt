package com.openless.app.mainui.compose.overview

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.openless.app.mainui.capture.MainRecordingState
import com.openless.app.mainui.compose.foundation.OpenLessTheme
import com.openless.app.mainui.screens.NativeMainCapabilities
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class OverviewScreenTest {
    @get:Rule val compose = createComposeRule()

    @Test fun unavailableRecordingIsTruthfulAndDoesNotEmitPermissionIntent() {
        val intents = mutableListOf<OverviewIntent>()
        val state = OverviewStateMapper.map(
            OverviewNativeSnapshot(
                backend = OverviewBackendState.Ready(
                    NativeMainCapabilities(emptySet(), voice = false, overlay = false, readyForDistribution = false)
                ),
                recording = MainRecordingState(available = false),
            ),
            "2026-12-10",
        )
        compose.setContent { OpenLessTheme { OverviewScreen(state, intents::add) } }
        onNodeWithText("Recording unavailable").assertIsNotEnabled().performClick()
        assertEquals(emptyList<OverviewIntent>(), intents)
    }

    @Test fun startAndRetryActionsEmitOneTypedIntentPerClick() {
        val intents = mutableListOf<OverviewIntent>()
        val state = OverviewStateMapper.map(
            OverviewNativeSnapshot(
                backend = OverviewBackendState.Error("native unavailable"),
            ),
            "2026-12-10",
        )
        compose.setContent { OpenLessTheme { OverviewScreen(state, intents::add) } }
        onNodeWithText("Retry startup").assertIsEnabled().performClick()
        assertEquals(listOf(OverviewIntent.RetryStartup), intents)
    }
}
