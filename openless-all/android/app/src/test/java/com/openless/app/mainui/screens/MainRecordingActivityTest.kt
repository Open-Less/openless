package com.openless.app.mainui.screens

import android.Manifest
import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Rect
import android.os.Bundle
import android.os.Looper
import android.os.Parcel
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.content.ContextCompat
import com.openless.app.MainActivity
import com.openless.app.mainui.capture.*
import com.openless.app.mainui.components.FloatingMainDock
import com.openless.app.mainui.compose.host.HostModeResolver
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import com.openless.app.mainui.core.NativeUiGatewayOwner
import com.openless.app.mainui.navigation.NativeEntryPoints
import org.json.JSONObject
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
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.annotation.LooperMode
import java.util.Locale
import java.util.concurrent.TimeUnit

class RecordingTestApplication : Application(), NativeUiGatewayOwner, MainRecordingOwner {
    val data = UiFixtureGateway()
    val capture = FakeMainRecordingPort()
    var failNextCount = false
    override val nativeUiGateway: NativeUiGateway = object : NativeUiGateway by data {
        override fun <T> invoke(scope: NativeCommandQueue.Scope, command: String, args: JSONObject,
                                decode: (Any) -> T, onResult: (Result<T>) -> Unit): NativeCommandQueue.Call {
            if (command == "get_history_count" && failNextCount) {
                failNextCount = false
                return data.invoke<T>(scope, command, args, { error("overview count unavailable") }, onResult)
            }
            return data.invoke(scope, command, args, decode, onResult)
        }
    }
    override val mainRecording: MainRecordingPort get() = capture
}

@Implements(ClipboardManager::class)
class RejectRecordingCopy {
    @Implementation fun setPrimaryClip(clip: ClipData) {
        throw SecurityException("Clipboard unavailable")
    }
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
        // The startup spinner continuously schedules frames; idle() must not run
        // every future frame before the fixture has a chance to answer startup.
        android.provider.Settings.Global.putFloat(RuntimeEnvironment.getApplication().contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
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
        // Match a finger-driven phone: keyboard focus must not scroll a newly
        // enabled action back into view while testing a deliberately clipped label.
        androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().setInTouchMode(true)
        settle()
        return controller!!.get()
    }
    private fun settle() {
        repeat(10) { app.data.drainWorker(); shadowOf(Looper.getMainLooper()).idle() }
        controller?.get()?.let { activity ->
            // SDK 29 Robolectric leaves AttachInfo at GONE even after visible() and
            // windowFocusChanged(true). Simulate the window manager's visibility
            // notification for a resumed, focused host; never alter card visibility.
            val decor = activity.window.decorView
            if (activity.lifecycle.currentState == androidx.lifecycle.Lifecycle.State.RESUMED &&
                decor.hasWindowFocus() && decor.isAttachedToWindow && decor.windowVisibility == View.GONE) {
                val info = org.robolectric.util.ReflectionHelpers.getField<Any>(decor, "mAttachInfo")
                org.robolectric.util.ReflectionHelpers.setField(info, "mWindowVisibility", View.VISIBLE)
                decor.dispatchWindowVisibilityChanged(View.VISIBLE)
            }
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
    private fun overview(activity: MainActivity) = all(root(activity)).filterIsInstance<ScrollView>().single()
    private fun retryOverview(activity: MainActivity) {
        val scroll = overview(activity)
        val previous = card(activity)
        assertTrue(button(activity, "Retry").performClick())
        assertSame(scroll, overview(activity))
        assertNotSame(previous, card(activity))
        assertTrue(card(activity).isAttachedToWindow)
        // Deliberately no layout/idle: the new button must already advertise its real action.
    }
    private fun feedback(activity: MainActivity, text: String) = all(card(activity)).filterIsInstance<TextView>()
        .any { it.isShown && it.width > 0 && it.height > 0 && it.text.contains(text) }
    private fun dock(activity: MainActivity) = all(root(activity)).filterIsInstance<FloatingMainDock>().single()
    private fun tapDock(activity: MainActivity, label: String) {
        all(dock(activity)).filterIsInstance<Button>().single { it.text.toString() == label }.performClick()
        settle()
    }
    private fun grantPermissionResult(activity: MainActivity, allowed: Boolean) {
        val request = shadowOf(activity).lastRequestedPermission
        assertNotNull("The Activity must have launched a platform permission request", request)
        assertArrayEquals(arrayOf(Manifest.permission.RECORD_AUDIO), request.requestedPermissions)
        if (allowed) shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
        else shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO)
        dismissSystemPermissionDialog(activity)
        activity.onRequestPermissionsResult(request.requestCode, request.requestedPermissions,
            intArrayOf(if (allowed) PackageManager.PERMISSION_GRANTED else PackageManager.PERMISSION_DENIED))
        settle()
    }

    // Activity.dispatchRequestPermissionsResult normally clears this SDK 29 flag
    // before delivering the callback. Direct simulated callbacks skip that step.
    private fun dismissSystemPermissionDialog(activity: MainActivity) {
        org.robolectric.util.ReflectionHelpers.setField(activity, "mHasCurrentPermissionsRequest", false)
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
    @Test fun sameScreenRetryAfterPresentedGrantRequiresAnExplicitStartTap() {
        app.failNextCount = true
        val activity = start()
        button(activity, "Enable microphone").performClick()
        grantPermissionResult(activity, true)
        assertTrue(feedback(activity, "Tap Start recording again"))
        controller!!.pause().resume(); settle()
        assertFalse(feedback(activity, "Tap Start recording again"))
        retryOverview(activity)
        assertTrue(button(activity, "Start recording").isEnabled)
        settle()
        assertFalse(feedback(activity, "Tap Start recording again"))
        assertEquals(0, app.capture.starts)
        button(activity, "Start recording").performClick()
        assertEquals(1, app.capture.starts)
    }
    @Test fun sameScreenRetryRechecksRevocationAndRetainsThePendingRequest() {
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
        app.failNextCount = true
        val activity = start()
        assertTrue(button(activity, "Start recording").isEnabled)
        controller!!.pause()
        shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO)
        controller!!.resume(); settle()
        app.failNextCount = true
        retryOverview(activity)
        assertTrue(button(activity, "Enable microphone").isEnabled)
        settle()
        button(activity, "Enable microphone").performClick()
        val request = shadowOf(activity).lastRequestedPermission
        retryOverview(activity)
        assertFalse(button(activity, "Enable microphone").isEnabled)
        settle()
        assertTrue(feedback(activity, "Waiting for microphone permission"))
        assertEquals(request.requestCode, shadowOf(activity).lastRequestedPermission.requestCode)
        grantPermissionResult(activity, false)
        assertTrue(button(activity, "Enable microphone").isEnabled)
        assertTrue(feedback(activity, "start manually"))
        assertEquals(0, app.capture.starts)
    }
    @Test fun visibleButtonDoesNotConsumeScrolledOutFeedbackAcrossPause() {
        val activity = start()
        val scroll = overview(activity)
        val action = button(activity, "Enable microphone")
        action.performClick(); settle()
        scroll.layoutParams = scroll.layoutParams.apply { height = action.height * 2 }
        settle()
        val bounds = Rect()
        action.getDrawingRect(bounds)
        scroll.offsetDescendantRectToMyCoords(action, bounds)
        scroll.scrollTo(0, bounds.top)
        grantPermissionResult(activity, true)
        val label = all(card(activity)).filterIsInstance<TextView>().single { it.text.contains("Tap Start recording again") }
        assertTrue(label.height > 0)
        assertFalse(label.getGlobalVisibleRect(Rect()))
        assertTrue(button(activity, "Start recording").getGlobalVisibleRect(Rect()))
        assertFalse(root(activity).viewTreeObserver.dispatchOnPreDraw())
        controller!!.pause().resume(); settle()
        scroll.layoutParams = scroll.layoutParams.apply { height = ViewGroup.LayoutParams.MATCH_PARENT }
        scroll.scrollTo(0, 0); settle()
        assertTrue(label.getGlobalVisibleRect(bounds))
        assertEquals(label.height, bounds.height())
        assertTrue(feedback(activity, "Tap Start recording again"))
        controller!!.pause().resume(); settle()
        assertFalse(feedback(activity, "Tap Start recording again"))
        assertEquals(0, app.capture.starts)
    }
    @Test fun successfulCopyDoesNotReplaceAnUnseenGrant() {
        copyBeforeScrollingBack(true, "Copied to clipboard")
    }
    @Test fun deliveryDoesNotOverwriteCopyMadeWhileWaitingForPermission() {
        app.capture.current = MainRecordingState(MainRecordingPhase.COMPLETED, true, finalText = "Result to copy")
        val activity = start()
        button(activity, "Enable microphone").performClick(); settle()
        assertTrue(button(activity, "Copy result").performClick()); settle()
        assertTrue(feedback(activity, "Copied to clipboard"))
        assertTrue(feedback(activity, "Waiting for microphone permission"))
        grantPermissionResult(activity, true)
        assertTrue(feedback(activity, "Copied to clipboard"))
        assertTrue(feedback(activity, "Tap Start recording again"))
        assertEquals(0, app.capture.starts)
    }
    @Test @Config(shadows = [RejectRecordingCopy::class])
    fun failedCopyDoesNotReplaceAnUnseenDenial() {
        copyBeforeScrollingBack(false, "Copy did not complete")
    }
    private fun copyBeforeScrollingBack(allowed: Boolean, copyNotice: String) {
        app.capture.current = MainRecordingState(MainRecordingPhase.COMPLETED, true, finalText = "Result to copy")
        val activity = start()
        val original = card(activity)
        val scroll = overview(activity)
        val copy = button(activity, "Copy result")
        button(activity, "Enable microphone").performClick(); settle()
        scroll.layoutParams = scroll.layoutParams.apply { height = copy.height * 3 }
        settle()
        val bounds = Rect()
        copy.getDrawingRect(bounds)
        scroll.offsetDescendantRectToMyCoords(copy, bounds)
        scroll.scrollTo(0, bounds.top - copy.height)
        grantPermissionResult(activity, allowed)
        val notice = if (allowed) "Tap Start recording again" else "start manually"
        fun label(text: String) = all(original).filterIsInstance<TextView>().single { it.text.contains(text) }
        assertFalse(label(notice).getGlobalVisibleRect(Rect()))
        assertTrue(copy.isEnabled && copy.getGlobalVisibleRect(Rect()))
        assertTrue(copy.performClick()); settle()
        assertTrue(feedback(activity, copyNotice))
        assertFalse(label(notice).getGlobalVisibleRect(Rect()))
        repeat(3) { assertFalse(root(activity).viewTreeObserver.dispatchOnPreDraw()) }
        scroll.layoutParams = scroll.layoutParams.apply { height = ViewGroup.LayoutParams.MATCH_PARENT }
        scroll.scrollTo(0, 0); settle()
        assertSame(original, card(activity))
        for (text in listOf(notice, copyNotice)) {
            val view = label(text)
            assertTrue(view.getGlobalVisibleRect(bounds))
            assertEquals(view.height, bounds.height())
            val cover = Rect()
            assertTrue(dock(activity).getGlobalVisibleRect(cover) && bounds.bottom <= cover.top)
        }
        controller!!.pause().resume(); settle()
        assertFalse(feedback(activity, notice))
        assertTrue(button(activity, if (allowed) "Start recording" else "Enable microphone").isEnabled)
        assertEquals(0, app.capture.starts)
    }
    @Test fun dockCoveringOnlyTheFeedbackDoesNotAcknowledgeIt() {
        val activity = start()
        button(activity, "Enable microphone").performClick(); settle()
        val label = all(card(activity)).filterIsInstance<TextView>().single { it.text.contains("Waiting for microphone permission") }
        val dock = dock(activity)
        val text = Rect()
        val cover = Rect()
        assertTrue(label.getGlobalVisibleRect(text) && dock.getGlobalVisibleRect(cover))
        val params = dock.layoutParams as FrameLayout.LayoutParams
        val originalMargin = params.bottomMargin
        params.bottomMargin += cover.top - text.top
        dock.layoutParams = params
        settle()
        grantPermissionResult(activity, true)
        assertTrue(label.text.contains("Tap Start recording again"))
        assertTrue(label.getGlobalVisibleRect(text) && dock.getGlobalVisibleRect(cover))
        assertTrue(Rect.intersects(text, cover))
        assertFalse(root(activity).viewTreeObserver.dispatchOnPreDraw())
        controller!!.pause().resume(); settle()
        params.bottomMargin = originalMargin
        dock.layoutParams = params
        settle()
        assertTrue(label.getGlobalVisibleRect(text) && dock.getGlobalVisibleRect(cover))
        assertTrue(text.bottom <= cover.top)
        assertTrue(feedback(activity, "Tap Start recording again"))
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
        dismissSystemPermissionDialog(activity)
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
    private fun registryBytes(activity: MainActivity): Int {
        val saved = Bundle()
        activity.activityResultRegistry.onSaveInstanceState(saved)
        val parcel = Parcel.obtain()
        return try {
            parcel.writeBundle(saved)
            parcel.dataSize()
        } finally { parcel.recycle() }
    }
    @Test fun abandonedAndLateRequestsDoNotGrowTheSharedRegistry() {
        val activity = start()
        val baseline = registryBytes(activity)
        val retired = mutableSetOf<Int>()
        repeat(5) {
            assertTrue(button(activity, "Enable microphone").performClick())
            assertTrue(retired.add(shadowOf(activity).lastRequestedPermission.requestCode))
            dismissSystemPermissionDialog(activity)
            tapDock(activity, "History")
            assertEquals(baseline, registryBytes(activity))
            tapDock(activity, "Home")
            assertTrue(button(activity, "Enable microphone").isEnabled)
        }
        button(activity, "Enable microphone").performClick()
        assertFalse(shadowOf(activity).lastRequestedPermission.requestCode in retired)
        for (code in retired.reversed()) {
            activity.onRequestPermissionsResult(code, arrayOf(Manifest.permission.RECORD_AUDIO),
                intArrayOf(PackageManager.PERMISSION_DENIED))
        }
        settle()
        assertFalse(button(activity, "Enable microphone").isEnabled)
        assertFalse(feedback(activity, "start manually"))
        grantPermissionResult(activity, false)
        assertTrue(feedback(activity, "start manually"))
        assertEquals(baseline, registryBytes(activity))
        assertEquals(0, app.capture.starts)
    }
    @Test fun missingReplyAllowsExplicitRetryButOnlyWhileTheHostHasRegainedFocus() {
        val activity = start()
        button(activity, "Enable microphone").performClick()
        val old = shadowOf(activity).lastRequestedPermission
        controller!!.windowFocusChanged(false).pause()
        shadowOf(Looper.getMainLooper()).idleFor(2, TimeUnit.MINUTES)
        dismissSystemPermissionDialog(activity)
        controller!!.resume().windowFocusChanged(true); settle()
        assertFalse(button(activity, "Enable microphone").isEnabled)
        shadowOf(Looper.getMainLooper()).idleFor(2, TimeUnit.MINUTES); settle()
        assertTrue(button(activity, "Enable microphone").isEnabled)
        assertEquals(old.requestCode, shadowOf(activity).lastRequestedPermission.requestCode)
        assertFalse(feedback(activity, "start manually"))
        button(activity, "Enable microphone").performClick()
        assertNotEquals(old.requestCode, shadowOf(activity).lastRequestedPermission.requestCode)
        activity.onRequestPermissionsResult(old.requestCode, emptyArray(), intArrayOf()); settle()
        assertFalse(button(activity, "Enable microphone").isEnabled)
        grantPermissionResult(activity, true)
        assertTrue(feedback(activity, "Tap Start recording again"))
        assertEquals(0, app.capture.starts)
    }
    @Test fun recreationDoesNotReuseAStillOutstandingCodeForTheNextGesture() {
        val original = start()
        val baseline = registryBytes(original)
        button(original, "Enable microphone").performClick()
        val old = shadowOf(original).lastRequestedPermission
        dismissSystemPermissionDialog(original)
        controller!!.recreate()
        controller!!.windowFocusChanged(true); settle()
        val activity = controller!!.get()
        assertTrue(original.isDestroyed)
        assertNull(shadowOf(activity).lastRequestedPermission)
        assertEquals(baseline, registryBytes(activity))
        button(activity, "Enable microphone").performClick()
        assertNotEquals(old.requestCode, shadowOf(activity).lastRequestedPermission.requestCode)
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
        activity.onRequestPermissionsResult(old.requestCode, old.requestedPermissions, intArrayOf(PackageManager.PERMISSION_GRANTED))
        settle()
        assertTrue(feedback(activity, "Waiting for microphone permission"))
        assertFalse(feedback(activity, "Tap Start recording again"))
        assertFalse(button(activity, "Start recording").isEnabled)
        grantPermissionResult(activity, false)
        assertTrue(feedback(activity, "start manually"))
        assertEquals(baseline, registryBytes(activity))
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
