package com.openless.app.mainui.compose.host

import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14UiError
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.LifecycleState
import com.openless.app.mainui.compose.bridge.MutationState
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HostRecoveryTest {
    @Test fun onlyLiveRecoverableFailuresOfferRestart() {
        val bridge = Issue14UiState(lifecycle = LifecycleState.STARTED, connection = ConnectionState.FAILED,
            error = Issue14UiError.NativeUnavailable)
        val state = ComposeHostState(bridge = bridge, migrationNotice = "Notice")
        assertTrue(state.canRetryConnection)
        assertTrue(ComposeHostState(hostError = "failed start").canRetryConnection)
        assertFalse(state.copy(bridge = bridge.copy(lifecycle = LifecycleState.STOPPED)).canRetryConnection)
        assertFalse(state.copy(bridge = bridge.copy(mutation = MutationState.IN_FLIGHT)).canRetryConnection)
        assertFalse(state.copy(bridge = bridge.copy(error = Issue14UiError.ContractViolation("missing"))).canRetryConnection)
        val loading = state.copy(bridge = bridge.copy(connection = ConnectionState.CONNECTING))
        assertEquals(HostConnectionNotice.CONNECTING, loading.connectionNotice)
        assertFalse(loading.canRetryConnection)
        val closed = state.copy(hostError = "cleanup", recoveryClosed = true)
        assertEquals(HostConnectionNotice.CLOSED, closed.connectionNotice)
        assertFalse(closed.canRetryConnection)
        assertEquals(null, state.copy(bridge = bridge.copy(connection = ConnectionState.READY, error = null)).connectionNotice)
    }

    @Test fun explanationsAreOptionalAndCannotReplayRecording() {
        val root = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
            .first { it.resolve("app/build.gradle.kts").isFile }
        val app = root.resolve("app/src/main/java/com/openless/app")
        val main = app.resolve("MainActivity.kt").readText().replace("\r\n", "\n")
        val result = main.substringAfter("{ granted ->").substringBefore("private val copy")
        assertTrue(result.contains("granted && microphoneGranted()"))
        assertFalse(result.contains("startFromUserGesture("))
        assertTrue(main.contains("permissionExplanation(this, title, message, cancel, confirm, ::launchMicrophonePermission)"))
        assertTrue(main.contains("if (!forceViews)"))
        val window = app.resolve("NativeRecoveryUi.kt").readText()
        assertTrue(window.contains("onClick = dialog::cancel"))
        assertTrue(window.contains("DisposeOnViewTreeLifecycleDestroyed"))
        assertFalse(window.contains("requestPermissions(") || window.contains("startFromUserGesture("))
        val shared = root.resolve("kotlin/ShizukuPermissionActivity.kt").readText()
        assertFalse(shared.contains("androidx.compose"))
        assertTrue(shared.contains("dialog.setOnCancelListener { complete(false) }"))
        assertTrue(shared.contains("if (openManager) OpenLessShizukuBridge.openShizukuApp(this)"))
        assertTrue(shared.contains("explanation?.dismiss()"))
    }
}
