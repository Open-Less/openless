package com.openless.app.mainui.compose.host

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.foundation.OpenLessSemanticAction
import com.openless.app.mainui.compose.foundation.OpenLessTheme
import androidx.compose.ui.unit.dp

/** Host shell only: feature pages remain owned by the existing Views fallback. */
@Composable
fun ComposeMainRoot(
    state: ComposeHostState,
    onIntent: (ComposeHostIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    OpenLessTheme {
        Column(
            modifier = modifier.fillMaxSize().safeDrawingPadding().padding(24.dp),
        ) {
            BasicText("OpenLess Compose candidate")
            if (state.migrationNotice != null) {
                BasicText(state.migrationNotice, modifier = Modifier.padding(vertical = 16.dp))
                OpenLessSemanticAction(
                    label = "OK",
                    state = com.openless.app.mainui.compose.foundation.OpenLessComponentState(),
                    onClick = { onIntent(ComposeHostIntent.DismissMigrationNotice) },
                )
            }
            BasicText(
                state.nativeControlsUnavailableNotice,
                modifier = Modifier.padding(vertical = 16.dp),
            )
            OpenLessSemanticAction(
                label = "Return to Views",
                state = com.openless.app.mainui.compose.foundation.OpenLessComponentState(),
                onClick = { onIntent(ComposeHostIntent.ReturnToViews) },
            )
            BasicText(
                state.hostError
                    ?: when (state.bridge.connection) {
                        ConnectionState.IDLE -> "Compose host is idle."
                        ConnectionState.CONNECTING -> "Connecting native presentation bridge…"
                        ConnectionState.READY -> "Typed native bridge is ready. Feature pages remain in the Views fallback."
                        ConnectionState.FAILED -> "Native presentation bridge failed; no silent fallback was performed."
                    },
                modifier = Modifier.padding(vertical = 16.dp),
            )
            if (state.hostError != null || state.bridge.error != null) {
                OpenLessSemanticAction(
                    label = "Retry Compose host",
                    state = com.openless.app.mainui.compose.foundation.OpenLessComponentState(),
                    onClick = { onIntent(ComposeHostIntent.Retry) },
                )
            }
        }
    }
}
