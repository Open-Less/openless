package com.openless.app.mainui.capture

import android.Manifest
import android.app.Application
import android.app.NotificationManager
import android.app.Service
import android.content.ComponentName
import android.content.Intent
import android.os.Looper
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.android.controller.ServiceController

class CaptureFixtureApplication : Application(), CaptureGatewayOwner {
    override val captureGateway = RecordingCaptureGateway()
    var rejectForegroundLaunch = false
    override fun startForegroundService(service: Intent): ComponentName? {
        if (rejectForegroundLaunch) throw SecurityException("fixture background restriction")
        return super.startForegroundService(service)
    }
}

class RecordingCaptureGateway : CaptureGateway {
    var allow = true
    var claim = true
    var acceptPromotion = true
    var throwAfterPromotion = false
    var throwObserver = false
    val claimed = mutableListOf<CaptureServiceLease>()
    val promoted = mutableListOf<CaptureServiceLease>()
    val revoked = mutableListOf<CaptureServiceLease>()
    val launchFailures = mutableListOf<CapturePromotionFailure>()
    val failures = mutableListOf<CapturePromotionFailure>()
    val ends = mutableListOf<Triple<CaptureServiceLease, String, CaptureEndAction>>()
    val observers = mutableMapOf<CaptureServiceLease, (CaptureServiceEvent) -> Unit>()
    var onPromoted: ((CaptureServiceLease) -> Unit)? = null
    var onClaim: (() -> Unit)? = null
    override fun validateLaunch(request: CapturePromotionRequest) = allow
    override fun claimService(lease: CaptureServiceLease): Boolean { onClaim?.invoke(); claimed += lease; return claim }
    override fun promoted(lease: CaptureServiceLease): Boolean {
        promoted += lease
        onPromoted?.invoke(lease)
        if (throwAfterPromotion) throw IllegalStateException("uncertain after receipt")
        return acceptPromotion
    }
    override fun launchFailed(request: CapturePromotionRequest, failure: CapturePromotionFailure) { launchFailures += failure }
    override fun promotionFailed(lease: CaptureServiceLease, failure: CapturePromotionFailure) { failures += failure }
    override fun observe(lease: CaptureServiceLease, observer: (CaptureServiceEvent) -> Unit): AutoCloseable {
        if (throwObserver) throw IllegalStateException("fixture observer unavailable")
        observers[lease] = observer
        return AutoCloseable { observers.remove(lease) }
    }
    override fun requestEnd(lease: CaptureServiceLease, sessionId: String, action: CaptureEndAction): Boolean {
        ends += Triple(lease, sessionId, action); return true
    }
    override fun revokeService(lease: CaptureServiceLease) { revoked += lease }
    fun emit(event: CaptureServiceEvent) { observers[event.lease]?.invoke(event) }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = CaptureFixtureApplication::class, manifest = Config.NONE)
class MicrophoneCaptureServiceTest {
    private lateinit var app: CaptureFixtureApplication
    private lateinit var gateway: RecordingCaptureGateway
    private val request = CapturePromotionRequest(11, CaptureOrigin.MAIN, 22, 33, 44, 55)
    @Before fun setup() {
        app = RuntimeEnvironment.getApplication() as CaptureFixtureApplication
        gateway = app.captureGateway
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
    }
    private fun service(): ServiceController<MicrophoneCaptureService> =
        Robolectric.buildService(MicrophoneCaptureService::class.java).create()
    private fun start(controller: ServiceController<MicrophoneCaptureService>, id: Int = 1) =
        controller.get().onStartCommand(CaptureServiceIntents.promotion(app, request), 0, id)
    private fun pump() { shadowOf(Looper.getMainLooper()).idle() }
    private fun latestNotification() = shadowOf(app.getSystemService(NotificationManager::class.java)).allNotifications.last()
    private fun action(lease: CaptureServiceLease, session: String, end: CaptureEndAction): Intent =
        CaptureServiceIntents.putRequest(Intent(app, MicrophoneCaptureService::class.java), lease.request)
            .setAction(if (end == CaptureEndAction.STOP) CaptureServiceIntents.STOP else CaptureServiceIntents.CANCEL)
            .putExtra(CaptureServiceIntents.SERVICE_GENERATION, lease.serviceGeneration)
            .putExtra(CaptureServiceIntents.SESSION, session)

    @Test fun nullAndShowNeverPromoteAndServiceIsNotSticky() {
        val c = service()
        assertEquals(Service.START_NOT_STICKY, c.get().onStartCommand(null, 0, 1))
        assertEquals(Service.START_NOT_STICKY, c.get().onStartCommand(Intent().setAction("SHOW"), 0, 2))
        assertTrue(gateway.promoted.isEmpty())
        assertTrue(gateway.claimed.isEmpty())
        c.destroy()
    }
    @Test fun launcherPermissionBitAloneDoesNotAuthorize() {
        gateway.allow = false
        val result = CapturePromotionLauncher.request(app, request)
        assertEquals(CapturePromotionLauncher.Result.Rejected(CapturePromotionFailure.ADMISSION_REJECTED), result)
        assertTrue(shadowOf(app).allStartedServices.isEmpty())
    }
    @Test fun launcherCatchesPlatformBackgroundRejectionAndDoesNotReportPromotion() {
        app.rejectForegroundLaunch = true
        assertEquals(CapturePromotionLauncher.Result.Rejected(CapturePromotionFailure.BACKGROUND_START_REJECTED),
            CapturePromotionLauncher.request(app, request))
        assertTrue(gateway.promoted.isEmpty())
        assertEquals(listOf(CapturePromotionFailure.BACKGROUND_START_REJECTED), gateway.launchFailures)
    }
    @Test fun scheduledLauncherIsNotAServicePromotion() {
        assertSame(CapturePromotionLauncher.Result.Scheduled, CapturePromotionLauncher.request(app, request))
        assertTrue(gateway.promoted.isEmpty())
        assertEquals(CaptureServiceIntents.PROMOTE, shadowOf(app).nextStartedService.action)
    }
    @Test fun missingPermissionDoesNotClaimOrAcknowledge() {
        shadowOf(app).denyPermissions(Manifest.permission.RECORD_AUDIO)
        val c = service(); start(c)
        assertTrue(gateway.claimed.isEmpty()); assertTrue(gateway.promoted.isEmpty())
        assertEquals(listOf(CapturePromotionFailure.PERMISSION_MISSING), gateway.failures)
        c.destroy()
    }
    @Test fun retiredAdmissionStillMeetsAndroidForegroundDeadlineBeforeGatewayCheck() {
        gateway.claim = false
        val c = service()
        gateway.onClaim = { assertNotNull(shadowOf(c.get()).lastForegroundNotification) }
        start(c)
        assertTrue(gateway.promoted.isEmpty()) // platform notification is not capture admission
        assertNull(shadowOf(c.get()).lastForegroundNotification)
        assertTrue(shadowOf(c.get()).isForegroundStopped)
        assertTrue(shadowOf(c.get()).isStoppedBySelf)
        c.destroy()
    }
    @Test fun platformPromotionFailureNeverAcknowledgesToGateway() {
        val c = service()
        shadowOf(c.get()).setThrowInStartForeground(SecurityException("fixture mic FGS rejection"))
        start(c)
        assertTrue(gateway.promoted.isEmpty())
        assertEquals(listOf(CapturePromotionFailure.PLATFORM_PROMOTION_REJECTED), gateway.failures)
        assertEquals(gateway.claimed, gateway.revoked)
        c.destroy()
    }
    @Test fun acknowledgementOccursAfterActualMicrophonePromotion() {
        val c = service()
        gateway.onPromoted = {
            assertNotNull(shadowOf(c.get()).lastForegroundNotification)
            assertEquals(0, c.get().foregroundServiceType)
        }
        assertEquals(Service.START_NOT_STICKY, start(c))
        assertEquals(1, gateway.promoted.size)
        start(c, 2)
        assertEquals(1, gateway.promoted.size)
        assertFalse(shadowOf(c.get()).isForegroundStopped)
        c.destroy()
    }
    @Test @Config(sdk = [30])
    fun api30UsesMicrophoneTypeBeforeAcknowledgingTheSameProductionService() {
        val c = service()
        gateway.onPromoted = {
            assertNotNull(shadowOf(c.get()).lastForegroundNotification)
            assertEquals(android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE, c.get().foregroundServiceType)
        }
        assertEquals(Service.START_NOT_STICKY, start(c))
        assertEquals(1, gateway.promoted.size)
        c.destroy()
    }
    @Test fun serviceGenerationsStrictlyIncreaseAcrossActualServiceInstances() {
        val first = service(); start(first)
        val a = gateway.promoted.last()
        first.destroy()
        val second = service(); start(second)
        val b = gateway.promoted.last()
        assertTrue(a.serviceGeneration > 0)
        assertTrue(b.serviceGeneration > a.serviceGeneration)
        assertTrue(gateway.revoked.contains(a))
        second.destroy()
    }
    @Test fun stopAndDuplicateNotificationActionsDoNotDemoteUntilTypedRelease() {
        val c = service(); start(c)
        val lease = gateway.promoted.single()
        gateway.emit(CaptureServiceEvent.SessionBound(lease, "session")); pump()
        val notification = latestNotification()
        assertEquals(2, notification.actions.size)
        assertTrue(shadowOf(notification.actions[0].actionIntent).isImmutable)
        c.get().onStartCommand(action(lease.copy(serviceGeneration = lease.serviceGeneration + 1), "session", CaptureEndAction.STOP), 0, 2)
        c.get().onStartCommand(action(lease, "other-session", CaptureEndAction.STOP), 0, 3)
        assertTrue(gateway.ends.isEmpty())
        c.get().onStartCommand(action(lease, "session", CaptureEndAction.STOP), 0, 4)
        c.get().onStartCommand(action(lease, "session", CaptureEndAction.CANCEL), 0, 5)
        assertEquals(1, gateway.ends.size)
        assertFalse(shadowOf(c.get()).isForegroundStopped)
        gateway.emit(CaptureServiceEvent.ReleaseConfirmed(lease.copy(serviceGeneration = lease.serviceGeneration + 1), "session")); pump()
        assertFalse(shadowOf(c.get()).isForegroundStopped)
        gateway.emit(CaptureServiceEvent.ReleaseConfirmed(lease, "session")); pump()
        assertTrue(shadowOf(c.get()).isForegroundStopped)
        assertTrue(gateway.revoked.contains(lease))
        c.destroy()
    }
    @Test fun quarantineKeepsNotificationDespiteLateRelease() {
        val c = service(); start(c)
        val lease = gateway.promoted.single()
        gateway.emit(CaptureServiceEvent.Quarantined(lease, "session")); pump()
        gateway.emit(CaptureServiceEvent.ReleaseConfirmed(lease, "session")); pump()
        assertFalse(shadowOf(c.get()).isForegroundStopped)
        assertFalse(shadowOf(c.get()).isStoppedBySelf)
        assertTrue(gateway.ends.isEmpty())
        assertTrue(latestNotification().actions.isNullOrEmpty())
        c.destroy()
    }
    @Test fun provenUnboundRetirementReleasesPreparingService() {
        val c = service(); start(c)
        val lease = gateway.promoted.single()
        gateway.emit(CaptureServiceEvent.UnboundAdmissionRetired(lease)); pump()
        assertTrue(shadowOf(c.get()).isForegroundStopped)
        c.destroy()
    }
    @Test fun lateUnboundRetirementCannotClearBoundSession() {
        val c = service(); start(c)
        val lease = gateway.promoted.single()
        gateway.emit(CaptureServiceEvent.SessionBound(lease, "session")); pump()
        gateway.emit(CaptureServiceEvent.UnboundAdmissionRetired(lease)); pump()
        assertFalse(shadowOf(c.get()).isForegroundStopped)
        c.destroy()
    }
    @Test fun gatewayThrowAfterPossibleAdmissionQuarantinesInsteadOfDemoting() {
        gateway.throwAfterPromotion = true
        val c = service(); start(c)
        assertFalse(shadowOf(c.get()).isForegroundStopped)
        assertFalse(shadowOf(c.get()).isStoppedBySelf)
        c.destroy()
    }
    @Test fun destroyRevokesOnlyOwnServiceAndLateCallbacksCannotNotify() {
        val c = service(); start(c)
        val lease = gateway.promoted.single()
        val oldObserver = checkNotNull(gateway.observers[lease])
        c.destroy()
        assertTrue(gateway.revoked.contains(lease))
        oldObserver(CaptureServiceEvent.SessionBound(lease, "late")); pump()
        assertTrue(gateway.observers.isEmpty())
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class CaptureGatewayMissingTest {
    @Test fun noApplicationGatewayFailsClosed() {
        val app = RuntimeEnvironment.getApplication() as Application
        shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
        val request = CapturePromotionRequest(1, CaptureOrigin.MAIN, 2, 3, 0, 0)
        assertEquals(CapturePromotionLauncher.Result.Rejected(CapturePromotionFailure.GATEWAY_UNAVAILABLE),
            CapturePromotionLauncher.request(app, request))
        val c = Robolectric.buildService(MicrophoneCaptureService::class.java).create()
        c.get().onStartCommand(CaptureServiceIntents.promotion(app, request), 0, 1)
        assertNull(shadowOf(c.get()).lastForegroundNotification)
        assertTrue(shadowOf(c.get()).isForegroundStopped)
        assertTrue(shadowOf(c.get()).isStoppedBySelf)
        c.destroy()
    }
}
