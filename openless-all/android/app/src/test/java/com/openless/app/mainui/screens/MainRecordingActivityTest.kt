package com.openless.app.mainui.screens

import android.Manifest
import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
import androidx.core.content.ContextCompat
import com.openless.app.MainActivity
import com.openless.app.mainui.capture.*
import com.openless.app.mainui.components.FloatingMainDock
import com.openless.app.mainui.compose.host.HostModeResolver
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.core.NativeUiGatewayOwner
import com.openless.app.mainui.navigation.NativeEntryPoints
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import java.util.Locale
import java.util.concurrent.TimeUnit

class RecordingTestApplication : Application(), NativeUiGatewayOwner, MainRecordingOwner {
    val data = UiFixtureGateway()
    val capture = FakeMainRecordingPort()
    override val nativeUiGateway: NativeUiGateway get() = data
    override val mainRecording: MainRecordingPort get() = capture
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = RecordingTestApplication::class, manifest = Config.NONE,
    qualifiers = "w400dp-h800dp-mdpi")
@LooperMode(LooperMode.Mode.PAUSED)
class MainRecordingActivityTest {
    private lateinit var app: RecordingTestApplication
    private lateinit var oldLocale: Locale
    private var controller: ActivityController<MainActivity>? = null
    @Before fun setup() {
        oldLocale = Locale.getDefault(); Locale.setDefault(Locale.US)
        app = RuntimeEnvironment.getApplication() as RecordingTestApplication
        app.data.voiceSupported = true
        shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO)
    }
    @After fun cleanup() {
        controller?.let { if (!it.get().isDestroyed) it.pause().stop().destroy() }
        shadowOf(Looper.getMainLooper()).idle()
        Locale.setDefault(oldLocale)
    }
    private fun start(forceViews: Boolean = false): MainActivity {
        controller = Robolectric.buildActivity(MainActivity::class.java,
            Intent(app, MainActivity::class.java).putExtra(HostModeResolver.EXTRA_FORCE_VIEWS, forceViews))
            .setup().visible().windowFocusChanged(true)
        settle()
        return controller!!.get()
    }
    private fun settle() {
        repeat(10) { app.data.drainWorker(); shadowOf(Looper.getMainLooper()).idle() }
        controller?.get()?.let { activity ->
            // A permission label can go from GONE to VISIBLE on the first traversal.
            repeat(2) {
                val view = root(activity)
                view.measure(View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY))
                view.layout(0, 0, 400, 800)
                view.viewTreeObserver.dispatchOnPreDraw()
            }
        }
        shadowOf(Looper.getMainLooper()).idle()
    }
    private fun root(activity: MainActivity) = activity.findViewById<ViewGroup>(android.R.id.content).getChildAt(0) as ViewGroup
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun button(activity: MainActivity, label: String) = all(root(activity)).filterIsInstance<Button>().single { it.text.toString() == label }
    private fun card(activity: MainActivity) = all(root(activity)).filterIsInstance<MainRecordingCard>().single()
    private fun feedback(activity: MainActivity, text: String) = all(card(activity)).filterIsInstance<TextView>()
        .any { it.isShown && it.width > 0 && it.height > 0 && it.text.contains(text) }
    private fun dock(activity: MainActivity) = all(root(activity)).filterIsInstance<FloatingMainDock>().single()
    private fun tapDock(activity: MainActivity, label: String) {
        all(dock(activity)).filterIsInstance<Button>().single { it.text.toString() == label }.performClick()
        settle()
    }
    private fun grantPermissionResult(activity: MainActivity, allowed: Boolean) {
        val request = shadowOf(activity).lastRequestedPermission
        assertNotNull("A real Activity Result permission request must have been launched", request)
        assertArrayEquals(arrayOf(Manifest.permission.RECORD_AUDIO), request.requestedPermissions)
        if (allowed) shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
        else shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO)
        activity.onRequestPermissionsResult(request.requestCode, request.requestedPermissions,
            intArrayOf(if (allowed) PackageManager.PERMISSION_GRANTED else PackageManager.PERMISSION_DENIED))
        settle()
    }

    @Test fun grantedPermissionAtStartupDoesNotStartWithoutAnExplicitTap() {
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
        val activity = start()
        assertEquals(0, app.capture.starts)
        assertTrue(button(activity, "Start recording").isEnabled)
        button(activity, "Start recording").performClick()
        button(activity, "Working…").performClick()
        assertEquals(1, app.capture.starts)
        assertEquals(MainRecordingPhase.STARTING, app.capture.current.phase)
    }
    @Test fun firstTapRequestsPermissionAndSuccessDoesNotReplayRecording() {
        val activity = start()
        assertEquals(PackageManager.PERMISSION_DENIED, ContextCompat.checkSelfPermission(activity, Manifest.permission.RECORD_AUDIO))
        button(activity, "Enable microphone").performClick()
        assertEquals(0, app.capture.starts)
        assertFalse(button(activity, "Enable microphone").isEnabled)
        grantPermissionResult(activity, true)
        assertEquals(0, app.capture.starts)
        assertTrue(button(activity, "Start recording").isEnabled)
        assertTrue(all(root(activity)).filterIsInstance<TextView>().any { it.text.contains("Tap Start recording again") })
        button(activity, "Start recording").performClick()
        assertEquals(1, app.capture.starts)
    }
    @Test fun deniedPermissionNeverStartsAndExplainsHowToRetryManually() {
        val activity = start()
        button(activity, "Enable microphone").performClick()
        grantPermissionResult(activity, false)
        assertEquals(0, app.capture.starts)
        assertTrue(all(root(activity)).filterIsInstance<TextView>().any { it.text.contains("start manually") })
        assertTrue(button(activity, "Enable microphone").isEnabled)
    }
    @Test fun pausedGrantSurvivesResumeAndVisibleRefreshButNotRevocation() {
        val activity = start()
        button(activity, "Enable microphone").performClick()
        controller!!.pause()
        grantPermissionResult(activity, true)
        assertFalse(feedback(activity, "Tap Start recording again"))
        controller!!.resume(); settle()
        assertTrue(feedback(activity, "Tap Start recording again"))
        val first = card(activity)
        activity.onCoreEvent("backend:resync", "{}")
        shadowOf(Looper.getMainLooper()).idleFor(250, TimeUnit.MILLISECONDS)
        settle()
        assertNotSame(first, card(activity))
        assertTrue(feedback(activity, "Tap Start recording again"))
        controller!!.pause()
        shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO)
        controller!!.resume(); settle()
        assertFalse(feedback(activity, "Tap Start recording again"))
        assertTrue(button(activity, "Enable microphone").isEnabled)
        assertEquals(0, app.capture.starts)
    }
    @Test fun stoppedDenialWaitsForNewOverviewCardAndAllowsManualRetry() {
        val activity = start()
        val first = card(activity)
        button(activity, "Enable microphone").performClick()
        controller!!.pause().stop()
        grantPermissionResult(activity, false)
        controller!!.restart().start().resume().visible().windowFocusChanged(true)
        // Startup has not drained the fixture gateway: even a resumed host has no receiver yet.
        assertTrue(app.data.hasWork())
        assertTrue(all(root(activity)).none { it is MainRecordingCard })
        settle()
        assertNotSame(first, card(activity))
        assertTrue(feedback(activity, "start manually"))
        assertTrue(button(activity, "Enable microphone").isEnabled)
        button(activity, "Enable microphone").performClick()
        grantPermissionResult(activity, true)
        assertTrue(feedback(activity, "Tap Start recording again"))
        assertEquals(0, app.capture.starts)
    }
    @Test fun anUnseenGrantIsDiscardedIfPermissionChangesBeforeDelivery() {
        val activity = start()
        button(activity, "Enable microphone").performClick()
        controller!!.pause()
        grantPermissionResult(activity, true)
        shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO)
        controller!!.resume(); settle()
        assertTrue(button(activity, "Enable microphone").isEnabled)
        assertFalse(feedback(activity, "Tap Start recording again"))
        assertFalse(feedback(activity, "start manually"))
        assertEquals(0, app.capture.starts)
    }
    @Test fun cancellationWaitsForUncoveredMountedCardAndIsNotPermanentDenial() {
        val activity = start()
        button(activity, "Enable microphone").performClick()
        val request = shadowOf(activity).lastRequestedPermission
        controller!!.windowFocusChanged(false)
        activity.onRequestPermissionsResult(request.requestCode, emptyArray(), intArrayOf())
        settle()
        assertFalse(feedback(activity, "start manually"))
        card(activity).visibility = View.INVISIBLE
        controller!!.windowFocusChanged(true); settle()
        assertFalse(all(card(activity)).filterIsInstance<TextView>().any { it.text.contains("start manually") })
        card(activity).visibility = View.VISIBLE; settle()
        assertTrue(feedback(activity, "start manually"))
        assertTrue(button(activity, "Enable microphone").isEnabled)
        assertEquals(0, app.capture.starts)
    }
    @Test fun oldAndDuplicateResultsCannotCompleteAnotherOverviewRequest() {
        val activity = start()
        button(activity, "Enable microphone").performClick()
        val old = shadowOf(activity).lastRequestedPermission
        tapDock(activity, "History")
        tapDock(activity, "Home")
        assertTrue(button(activity, "Enable microphone").isEnabled)
        button(activity, "Enable microphone").performClick()
        val current = shadowOf(activity).lastRequestedPermission
        assertNotEquals(old.requestCode, current.requestCode)
        activity.onRequestPermissionsResult(old.requestCode, old.requestedPermissions, intArrayOf(PackageManager.PERMISSION_DENIED))
        settle()
        assertFalse(button(activity, "Enable microphone").isEnabled)
        assertFalse(feedback(activity, "start manually"))
        grantPermissionResult(activity, true)
        activity.onRequestPermissionsResult(current.requestCode, current.requestedPermissions, intArrayOf(PackageManager.PERMISSION_DENIED))
        settle()
        assertTrue(feedback(activity, "Tap Start recording again"))
        assertTrue(button(activity, "Start recording").isEnabled)
        assertEquals(0, app.capture.starts)
    }
    @Test fun recreatedHostReadsPermissionWithoutRestoringRequestOrDeliveringOldFeedback() {
        val original = start()
        button(original, "Enable microphone").performClick()
        val old = shadowOf(original).lastRequestedPermission
        controller!!.recreate()
        controller!!.windowFocusChanged(true); settle()
        val activity = controller!!.get()
        assertTrue(button(activity, "Enable microphone").isEnabled)
        assertNull(shadowOf(activity).lastRequestedPermission)
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
        activity.onRequestPermissionsResult(old.requestCode, old.requestedPermissions, intArrayOf(PackageManager.PERMISSION_GRANTED))
        settle()
        assertTrue(button(activity, "Start recording").isEnabled)
        assertFalse(feedback(activity, "Tap Start recording again"))
        assertEquals(0, app.capture.starts)
    }
    @Test fun sameDestinationReplacementRetiresAnUnseenResult() {
        val activity = start()
        button(activity, "Enable microphone").performClick()
        controller!!.pause()
        grantPermissionResult(activity, false)
        controller!!.newIntent(Intent(app, MainActivity::class.java)
            .putExtra(NativeEntryPoints.EXTRA_DESTINATION, "overview"))
        controller!!.resume(); settle()
        assertTrue(button(activity, "Enable microphone").isEnabled)
        assertFalse(feedback(activity, "start manually"))
        assertEquals(0, app.capture.starts)
    }
    @Test fun forceViewsKeepsItsImmediateCallbackAndPlainResumeBinding() {
        val activity = start(forceViews = true)
        button(activity, "Enable microphone").performClick()
        controller!!.pause()
        grantPermissionResult(activity, true)
        assertTrue(feedback(activity, "Tap Start recording again"))
        controller!!.resume(); settle()
        assertFalse(feedback(activity, "Tap Start recording again"))
        assertTrue(button(activity, "Start recording").isEnabled)
        assertEquals(0, app.capture.starts)
    }
    @Test fun unsupportedNativeCapabilityDoesNotLaunchPermissionOrStartCaptureEvenWithOwner() {
        app.data.voiceSupported = false
        val activity = start()
        assertFalse(button(activity, "Enable microphone").isEnabled)
        button(activity, "Enable microphone").performClick()
        assertEquals(0, app.capture.starts)
        assertNull(shadowOf(activity).lastRequestedPermission)
        assertTrue(app.capture.visibility.values.none { it })
    }
    @Test fun unavailableProcessPortRemainsDisabledWithoutPermissionSideEffect() {
        app.capture.current = MainRecordingState(available = false, error = "Capture service unavailable")
        val activity = start()
        assertFalse(button(activity, "Enable microphone").isEnabled)
        assertEquals(0, app.capture.starts)
        assertNull(shadowOf(activity).lastRequestedPermission)
    }
    @Test fun routeChangesBackAndRecreationOnlyRebindObserversNeverCancelGlobalCapture() {
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
        val activity = start()
        app.capture.emit(MainRecordingState(MainRecordingPhase.RECORDING, true, "stable-session", 0.3f))
        assertEquals(1, app.capture.listeners.size)
        tapDock(activity, "History")
        assertEquals(0, app.capture.listeners.size)
        assertTrue(app.capture.visibility.values.none { it })
        assertEquals(0, app.capture.cancels)
        activity.onBackPressedDispatcher.onBackPressed(); settle()
        assertEquals(1, app.capture.listeners.size)
        assertTrue(button(activity, "Stop recording").isEnabled)
        controller!!.recreate(); settle()
        val recreated = controller!!.get()
        assertEquals(1, app.capture.listeners.size)
        assertEquals(1, app.capture.visibility.values.count { it })
        assertTrue(button(recreated, "Stop recording").isEnabled)
        assertEquals(0, app.capture.starts)
        assertEquals(0, app.capture.cancels)
        controller!!.pause().stop()
        assertTrue(app.capture.visibility.values.none { it })
        assertEquals(0, app.capture.listeners.size)
        assertEquals(0, app.capture.cancels)
    }
    @Test fun permissionResultAfterLeavingOverviewDoesNotStartOrWriteElsewhere() {
        val activity = start()
        button(activity, "Enable microphone").performClick()
        tapDock(activity, "History")
        grantPermissionResult(activity, true)
        assertEquals(0, app.capture.starts)
        tapDock(activity, "Home")
        assertTrue(button(activity, "Start recording").isEnabled)
        assertEquals(0, app.capture.starts)
        assertEquals(0, app.capture.cancels)
    }
}
