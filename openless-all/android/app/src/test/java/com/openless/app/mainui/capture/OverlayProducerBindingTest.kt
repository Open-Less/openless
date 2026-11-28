package com.openless.app

import android.app.Application
import android.os.Looper
import android.widget.FrameLayout
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config

class OverlayProducerBindingTest {
    private val sid = "00000000-0000-0000-0000-000000000001"
    private val other = "00000000-0000-0000-0000-000000000002"
    private fun binding(): OverlayProducerBinding {
        var id = 10L
        return OverlayProducerBinding(CaptureProducerOwner(CaptureProducerSource.OVERLAY, 7, 1)) { ++id }
    }
    @Test fun queuedStartIsNotAnOwnedSession() {
        val b=binding();val start=b.start()!!
        assertEquals("start",start.action);assertTrue(b.active);assertNull(b.sessionId)
        assertEquals(OverlayProducerBinding.Frame.IGNORE,b.classify(other))
    }
    @Test fun repeatedStartCannotStealThePendingRequest() {
        val b=binding();val first=b.start()!!;assertNull(b.start());assertEquals(first.requestId,b.requestId)
    }
    @Test fun earlyStopWaitsForActualMatchingCoreAckAndFlushesOnce() {
        val b=binding();val start=b.start()!!;assertNull(b.end(translation=true))
        assertNull(b.started(start.requestId+1,sid));assertNull(b.sessionId)
        val stop=b.started(start.requestId,sid)!!
        assertEquals("stop",stop.action);assertEquals(sid,stop.sessionId);assertTrue(stop.translation)
        assertNull(b.started(start.requestId,sid));assertNull(b.end());assertTrue(b.ending);assertNull(stop.raw)
    }
    @Test fun earlyQuickNotePreservesStopOptions() {
        val b=binding();val start=b.start()!!;b.end(quickNote=true,raw=true)
        val stop=b.started(start.requestId,sid)!!;assertTrue(stop.quickNote);assertEquals(true,stop.raw)
    }
    @Test fun preboundCancelDoesNotGuessSessionOrFlushLateStop() {
        val b=binding();val start=b.start()!!;b.end(translation=true)
        val cancel=b.end(cancel=true)!!;assertEquals("cancel",cancel.action);assertNull(cancel.sessionId)
        assertNull(b.started(start.requestId,sid));assertTrue(b.ending);assertNull(b.end(cancel=true))
    }
    @Test fun boundStopCanUpgradeToOneCancellation() {
        val b=binding();val start=b.start()!!;b.started(start.requestId,sid)
        assertEquals(sid,b.end()!!.sessionId);assertEquals("cancel",b.end(cancel=true)!!.action)
        assertNull(b.end(cancel=true));assertNull(b.end())
    }
    @Test fun externalMirrorHasNoControlCommands() {
        val b=binding();assertEquals(OverlayProducerBinding.Frame.MIRROR,b.classify(other))
        assertNull(b.end(cancel=true));assertNull(b.auxiliary("style"))
    }
    @Test fun externalFramesNeverShadowOwnedOrPendingRequests() {
        val b=binding();val start=b.start()!!
        assertEquals(OverlayProducerBinding.Frame.IGNORE,b.classify(other))
        b.started(start.requestId,sid)
        assertEquals(OverlayProducerBinding.Frame.OWN,b.classify(sid))
        assertEquals(OverlayProducerBinding.Frame.IGNORE,b.classify(other))
    }
    @Test fun unscopedMalformedOrNoncanonicalSessionNeverGrantsControl() {
        val b=binding();val start=b.start()!!
        for(value in listOf("", "not-a-session", "00000000-0000-0000-0000-00000000000A")) {
            assertNull(b.started(start.requestId,value));assertNull(b.sessionId)
            assertEquals(OverlayProducerBinding.Frame.IGNORE,b.classify(value))
        }
        assertEquals(OverlayProducerBinding.Frame.IGNORE,b.classify(null))
    }
    @Test fun oneRequestCannotRebindToAnotherSession() {
        val b=binding();val start=b.start()!!;b.started(start.requestId,sid);b.started(start.requestId,other)
        assertTrue(b.owns(start.requestId,sid));assertFalse(b.owns(start.requestId,other))
    }
    @Test fun staleRequestOrForeignTerminalCannotClearLiveOwner() {
        val b=binding();val start=b.start()!!;b.started(start.requestId,sid)
        assertFalse(b.terminal(start.requestId+1,sid));assertFalse(b.terminal(start.requestId,other));assertTrue(b.active)
    }
    @Test fun completedRequestAndLateFramesCannotReviveIt() {
        val b=binding();val start=b.start()!!;b.started(start.requestId,sid)
        assertTrue(b.terminal(start.requestId,sid));assertFalse(b.active)
        assertEquals(OverlayProducerBinding.Frame.IGNORE,b.classify(sid));assertNull(b.started(start.requestId,sid))
        val next=b.start()!!;assertTrue(next.requestId>start.requestId);assertNull(b.started(next.requestId,sid))
    }
    @Test fun rootRevocationDropsPendingAndCannotAffectReplacementBinding() {
        val old=binding();val start=old.start()!!;old.end(quickNote=true);old.revoke()
        assertNull(old.started(start.requestId,sid));assertNull(old.start());assertNull(old.end(cancel=true))
        val next=binding();assertNotNull(next.start());assertTrue(next.active)
    }
    @Test fun unsupportedAuxiliaryActionDoesNotReleaseOrEndTheSession() {
        val b=binding();val start=b.start()!!;b.started(start.requestId,sid)
        assertEquals("style",b.auxiliary("style")!!.action);assertEquals("voice_edit",b.auxiliary("voice_edit")!!.action)
        assertTrue(b.active);assertFalse(b.ending);assertEquals("cancel",b.end(cancel=true)!!.action)
    }
    @Test fun enqueueRejectionOnlyRetiresAnUnboundRequest() {
        val b=binding();val start=b.start()!!;assertTrue(b.rejected(start.requestId));assertFalse(b.active)
        val next=b.start()!!;b.started(next.requestId,sid);assertFalse(b.rejected(next.requestId));assertTrue(b.active)
    }
}

/** Real Service native branch with a fake process owner only. No permission,
 * WindowManager attachment, foreground service, recorder, Core or JNI is started.
 * These tests verify control routing; platform admission has separate tests. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],manifest=Config.NONE,application=OverlayProducerServiceRoutingTest.TestApplication::class)
class OverlayProducerServiceRoutingTest {
    class FakeBridge : OpenLessProducerCaptureBridge {
        val commands=mutableListOf<JSONObject>()
        val revoked=mutableListOf<CaptureProducerOwner>()
        var observer:((String)->Unit)?=null
        var owner:CaptureProducerOwner?=null
        override fun updateOwner(owner:CaptureProducerOwner,active:Boolean,attached:Boolean,sensitive:Boolean) { this.owner=owner }
        override fun observe(owner:CaptureProducerOwner,callback:(String)->Unit):AutoCloseable { observer=callback;return AutoCloseable { observer=null } }
        override fun command(owner:CaptureProducerOwner,json:String):String {
            val command=JSONObject(json);commands+=command
            return if(command.optString("action") in listOf("style","voice_edit")) "{\"ok\":false,\"error\":\"Unsupported\"}" else "{\"ok\":true,\"value\":{\"enqueued\":true}}"
        }
        override fun revokeOwner(owner:CaptureProducerOwner) { revoked+=owner }
        fun event(kind:String,request:Long,session:String?) {
            val event=JSONObject().put("kind",kind).put("requestId",request)
            session?.let { event.put("sessionId",it) };observer?.invoke(event.toString())
            Shadows.shadowOf(Looper.getMainLooper()).idle()
        }
    }
    class TestApplication : Application(),OpenLessProducerCaptureOwner {
        val fake=FakeBridge()
        override val producerCaptureBridge:OpenLessProducerCaptureBridge get()=fake
    }
    private val sid="00000000-0000-0000-0000-000000000001"
    private val external="00000000-0000-0000-0000-000000000002"
    private fun call(service:OpenLessOverlayService,name:String,vararg args:Any?) {
        val types=args.map { when(it) {is Boolean->Boolean::class.javaPrimitiveType!!;is android.view.View->android.view.View::class.java;else->it!!::class.java} }.toTypedArray()
        val method=OpenLessOverlayService::class.java.getDeclaredMethod(name,*types);method.isAccessible=true;method.invoke(service,*args)
    }
    private fun bound():Triple<org.robolectric.android.controller.ServiceController<OpenLessOverlayService>,OpenLessOverlayService,FakeBridge> {
        val controller=Robolectric.buildService(OpenLessOverlayService::class.java).create()
        val service=controller.get();val fake=(service.application as TestApplication).fake
        call(service,"bindNativeRoot",FrameLayout(service))
        return Triple(controller,service,fake)
    }
    @Test fun externalMirrorClickCannotStopCancelOrStartGlobalCapture() {
        val(controller,service,fake)=bound()
        service.onCapsuleStateChangedWithSession("recording",null,0.2f,external)
        call(service,"handleIconClick");call(service,"stopRecordingFromOverlay",false)
        assertTrue(fake.commands.isEmpty())
        controller.destroy();assertEquals(1,fake.revoked.size)
    }
    @Test fun earlyStopIsSentOnlyAfterActualStartedAck() {
        val(controller,service,fake)=bound()
        call(service,"beginDictationFromOverlay",false)
        val start=fake.commands.single();assertEquals("start",start.getString("action"))
        call(service,"stopRecordingFromOverlay",true);assertEquals(1,fake.commands.size)
        fake.event("started",start.getLong("requestId"),sid)
        assertEquals(2,fake.commands.size);val end=fake.commands.last()
        assertEquals("stop",end.getString("action"));assertTrue(end.getBoolean("translation"));assertEquals(sid,end.getString("sessionId"));assertFalse(end.has("raw"))
        fake.event("started",start.getLong("requestId"),sid);assertEquals(2,fake.commands.size)
        controller.destroy()
    }
    @Test fun pendingCancelHasNoGuessedSessionAndLateAckDoesNotSubmitStop() {
        val(controller,service,fake)=bound();call(service,"beginDictationFromOverlay",false)
        val request=fake.commands.first().getLong("requestId")
        call(service,"endNative",true,false,false)
        assertEquals(listOf("start","cancel"),fake.commands.map{it.getString("action")})
        assertFalse(fake.commands.last().has("sessionId"))
        fake.event("started",request,sid)
        assertEquals(listOf("start","cancel"),fake.commands.map{it.getString("action")})
        controller.destroy()
    }
    @Test fun nativeDestroyRevokesOnlyItsOwnerAndDoesNotSendGlobalCancel() {
        val(controller,service,fake)=bound();call(service,"beginDictationFromOverlay",false)
        val owner=fake.owner!!;controller.destroy()
        assertEquals(listOf(owner),fake.revoked);assertEquals(listOf("start"),fake.commands.map{it.getString("action")})
    }
    @Test fun failedStyleGestureKeepsOwnCaptureCancellable() {
        val(controller,service,fake)=bound();call(service,"beginDictationFromOverlay",false)
        fake.event("started",fake.commands.first().getLong("requestId"),sid)
        call(service,"switchStylePackFromOverlay")
        call(service,"endNative",true,false,false)
        assertEquals(listOf("start","style","cancel"),fake.commands.map{it.getString("action")})
        assertEquals(sid,fake.commands.last().getString("sessionId"));controller.destroy()
    }
}
