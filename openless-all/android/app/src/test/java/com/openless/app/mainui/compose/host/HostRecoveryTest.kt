package com.openless.app.mainui.compose.host

import android.content.Context
import android.os.Looper
import com.openless.app.mainui.compose.bridge.ConnectionState
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.bridge.Issue14UiError
import com.openless.app.mainui.compose.bridge.Issue14UiState
import com.openless.app.mainui.compose.bridge.LifecycleState
import com.openless.app.mainui.compose.bridge.MutationState
import com.openless.app.mainui.compose.navigation.PrimaryNavigationIntent
import com.openless.app.mainui.compose.overview.OverviewIntent
import com.openless.app.mainui.compose.routes.home.homeStartupRetryIntent
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.screens.UiFixtureGateway
import java.io.File
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode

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

    @Test fun recoveryObservesMotionInsideTheSharedCompositionAboveItsOwnTheme() {
        val root = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
            .first { it.resolve("app/build.gradle.kts").isFile }
        val source = root.resolve("app/src/main/java/com/openless/app/NativeRecoveryUi.kt").readLines()
        assertTrue("import com.openless.app.mainui.compose.designsystem.currentReducedMotion" in source)

        // Bound each check to one top-level function. A read in another window cannot fix this root.
        fun body(signature: String): List<String> {
            val start = source.indices.single { source[it].startsWith(signature) }
            val end = (start + 1 until source.size).first { source[it] == "}" }
            return source.subList(start + 1, end).map { it.trim() }.filter { it.isNotEmpty() }
        }

        // A binding-time snapshot or a read under the theme's true override masks recovery from zero.
        assertEquals(
            listOf(
                "setContent {",
                "val preferences = OpenLessAccessibilityPreferences(reduceMotion = currentReducedMotion())",
                "val appearance = OpenLessAppearance(dark = isSystemInDarkTheme(), accessibility = preferences)",
                "OpenLessTheme(OpenLessMochiAdapter.tokens(appearance), content)",
                "}",
            ),
            body("private fun ComposeView.setRecoveryContent(content: @Composable () -> Unit) {"),
        )
        val mounted = listOf("setRecoveryContent {", "val tokens = OpenLessTheme.tokens")
        assertEquals(mounted, body("internal fun ComposeView.bindStartup(").take(mounted.size))
        val dialog = body("internal fun permissionExplanation(")
        val dialogMount = listOf(
            "val view = ComposeView(dialog.context).apply {",
            "setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)",
        ) + mounted
        assertTrue(dialogMount in dialog.windowed(dialogMount.size))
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

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = android.app.Application::class, manifest = Config.NONE)
@LooperMode(LooperMode.Mode.PAUSED)
class HomeStartupDispatchTest {
    private val fixture = UiFixtureGateway()
    private var starts = 0
    private var failure: Throwable? = LinkageError("binding")
    private var throwOnStart = false
    private val gateway = object : NativeUiGateway by fixture {
        override fun initialize(context: Context, scope: NativeCommandQueue.Scope,
            onResult: (Result<JSONObject>) -> Unit): NativeCommandQueue.Call {
            starts++
            check(!throwOnStart)
            val error = failure
            return fixture.initialize(context, scope) { result ->
                onResult(if (error == null) result else Result.failure(error))
            }
        }
    }

    private fun startHost(): ComposeMainHost {
        val host = ComposeMainHost(RuntimeEnvironment.getApplication(), gateway,
            Issue14Restoration("overview", "my-styles", emptyMap(), emptyList(), false), onReturnToViews = {})
        host.onStart()
        settle()
        return host
    }

    private fun settle() {
        repeat(6) { fixture.drainWorker(); shadowOf(Looper.getMainLooper()).idle() }
    }

    @Test fun onlyOneForegroundRetryAndNoReplayAfterRecoveryOrStop() {
        startHost().use { host ->
            val backend = overviewUiStateForHost(host.state, primary = true).backend
            val retry = ComposeHostIntent.Overview(requireNotNull(homeStartupRetryIntent(backend)))
            host.dispatch(ComposeHostIntent.Overview(OverviewIntent.RetryHistory))
            host.dispatch(ComposeHostIntent.PrimaryNavigation(PrimaryNavigationIntent.ToggleFab))
            assertTrue(host.state.primaryNavigation.fabMenuOpen)
            host.dispatch(retry)
            host.dispatch(ComposeHostIntent.PrimaryNavigation(PrimaryNavigationIntent.CloseFab))
            host.dispatch(ComposeHostIntent.Overview(OverviewIntent.OpenHistory))
            assertTrue(host.state.historySecondary != null)
            host.dispatch(retry)
            host.replaceRoute("vocabulary", "my-styles")
            host.dispatch(retry)
            assertEquals(1, starts)
            host.replaceRoute("overview", "my-styles")
            failure = null
            host.dispatch(retry)
            assertEquals(ConnectionState.CONNECTING, host.state.bridge.connection)
            host.dispatch(retry)
            settle()
            assertEquals(ConnectionState.READY, host.state.bridge.connection)
            host.dispatch(retry)
            host.onStop()
            assertEquals(LifecycleState.STOPPED, host.state.bridge.lifecycle)
            host.dispatch(retry)
            assertEquals(2, starts)
        }
    }

    @Test fun incompatibleFailureCannotRestartFromHome() {
        failure = IllegalStateException("diagnostic-sentinel")
        startHost().use { host ->
            assertEquals(HostConnectionNotice.INCOMPATIBLE, host.state.connectionNotice)
            host.dispatch(ComposeHostIntent.Overview(OverviewIntent.RetryStartup))
            assertEquals(1, starts)
        }
    }

    @Test fun stoppedStartFailureIsRecoverableOnlyByHost() {
        throwOnStart = true
        startHost().use { host ->
            assertTrue(host.state.hostError != null && host.state.canRetryConnection)
            throwOnStart = false
            host.dispatch(ComposeHostIntent.Overview(OverviewIntent.RetryStartup))
            assertEquals(1, starts)
            host.dispatch(ComposeHostIntent.Retry)
            assertEquals(2, starts)
            assertEquals(ConnectionState.CONNECTING, host.state.bridge.connection)
        }
    }
}
