package com.openless.app

import android.app.Application
import android.app.Activity
import android.view.View
import android.view.MotionEvent
import android.view.WindowManager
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

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],manifest=Config.NONE,application=OverlayProducerServiceRoutingTest.TestApplication::class)
class OverlayProducerServiceRoutingTest {
    class FakeBridge : OpenLessProducerCaptureBridge {
        val commands=mutableListOf<JSONObject>()
        val commandOwners=mutableListOf<CaptureProducerOwner>()
        val revoked=mutableListOf<CaptureProducerOwner>()
        var observer:((String)->Unit)?=null
        var owner:CaptureProducerOwner?=null
        override fun updateOwner(owner:CaptureProducerOwner,active:Boolean,attached:Boolean,sensitive:Boolean) { this.owner=owner }
        override fun observe(owner:CaptureProducerOwner,callback:(String)->Unit):AutoCloseable { observer=callback;return AutoCloseable { observer=null } }
        override fun command(owner:CaptureProducerOwner,json:String):String {
            val command=JSONObject(json);commands+=command;commandOwners+=owner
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
    private fun field(service:OpenLessOverlayService,name:String):Any? =
        OpenLessOverlayService::class.java.getDeclaredField(name).apply { isAccessible=true }.get(service)
    private fun setField(service:OpenLessOverlayService,name:String,value:Any?) {
        OpenLessOverlayService::class.java.getDeclaredField(name).apply { isAccessible=true }.set(service,value)
    }
    @Test fun imeOwnedCaptureHidesOverlayControlAndRestoresItWithoutSendingStopToForeignSession() {
        val (controller,service,fake)=bound()
        try {
            val root=field(service,"nativeRoot") as View
            setField(service,"rootView",root)
            service.onCapsuleStateChangedWithSession("recording",null,0f,external)
            assertEquals(View.GONE,root.visibility)
            call(service,"handleIconClick")
            assertTrue(fake.commands.isEmpty())
            service.onCapsuleStateChangedWithSession("done",null,0f,external)
            assertEquals(View.VISIBLE,root.visibility)
            assertTrue(fake.commands.isEmpty())
        } finally { controller.destroy() }
    }
    private fun retainedRootCannotControlReplacement(nextState:String) {
        val controller=Robolectric.buildService(OpenLessOverlayService::class.java).create()
        val service=controller.get();val fake=(service.application as TestApplication).fake
        val activity=Robolectric.buildActivity(Activity::class.java).setup().visible()
        try {
            val a=FrameLayout(service)
            activity.get().setContentView(a);Shadows.shadowOf(Looper.getMainLooper()).idle()
            assertTrue("Root A really attached in shadow window",a.isAttachedToWindow)
            val paramsA=WindowManager.LayoutParams().apply {x=10;y=20}
            setField(service,"rootView",a);setField(service,"layoutParams",paramsA)
            call(service,"bindNativeRoot",a);call(service,"attachDragHandler",a,paramsA)
            val oldClick=Shadows.shadowOf(a).onClickListener!!
            val oldTouch=Shadows.shadowOf(a).onTouchListener!!
            MotionEvent.obtain(1L,1L,MotionEvent.ACTION_DOWN,0f,0f,0).also {
                oldTouch.onTouch(a,it);it.recycle()
            }
            val oldOwner=fake.owner!!
            val b=FrameLayout(service)
            activity.get().setContentView(b);Shadows.shadowOf(Looper.getMainLooper()).idle()
            assertFalse(a.isAttachedToWindow);assertTrue("Root B really attached",b.isAttachedToWindow)
            val paramsB=WindowManager.LayoutParams().apply {x=30;y=40}
            setField(service,"rootView",b);setField(service,"layoutParams",paramsB)
            call(service,"bindNativeRoot",b);call(service,"attachDragHandler",b,paramsB)
            val newOwner=fake.owner!!;assertNotEquals(oldOwner,newOwner)
            if(nextState!="idle") {
                assertTrue(b.performClick())
                assertEquals("start",fake.commands.last().getString("action"))
                if(nextState=="bound") fake.event("started",fake.commands.last().getLong("requestId"),sid)
            }
            val before=fake.commands.map{it.toString()}
            val currentBinding=field(service,"nativeBinding") as OverlayProducerBinding
            val requestBefore=currentBinding.requestId
            val sessionBefore=currentBinding.sessionId
            oldClick.onClick(a)
            a.performClick()
            for(action in listOf(MotionEvent.ACTION_UP,MotionEvent.ACTION_CANCEL,MotionEvent.ACTION_MOVE)) {
                MotionEvent.obtain(1L,2L,action,200f,200f,0).also {
                    assertTrue(oldTouch.onTouch(a,it));it.recycle()
                }
            }
            assertEquals(before,fake.commands.map{it.toString()})
            assertEquals(requestBefore,currentBinding.requestId);assertEquals(sessionBefore,currentBinding.sessionId)
            assertEquals(10,paramsA.x);assertEquals(20,paramsA.y)
            assertEquals(30,paramsB.x);assertEquals(40,paramsB.y)
            assertFalse(field(service,"dragging") as Boolean)
            if(nextState=="idle") {
                assertTrue(b.performClick());assertEquals(before.size+1,fake.commands.size)
            } else {
                call(service,"endNative",true,false,false)
                assertEquals(before.size+1,fake.commands.size)
                assertEquals("cancel",fake.commands.last().getString("action"))
                if(nextState=="bound") assertEquals(sid,fake.commands.last().getString("sessionId"))
                else assertFalse(fake.commands.last().has("sessionId"))
            }
            assertEquals(newOwner,fake.commandOwners.last())
        } finally {
            controller.destroy();activity.pause().stop().destroy()
        }
    }
    @Test fun oldRootHandlersCannotStartOrMoveReplacementIdleRoot() = retainedRootCannotControlReplacement("idle")
    @Test fun oldRootHandlersCannotStopCancelOrMoveReplacementPendingRequest() = retainedRootCannotControlReplacement("pending")
    @Test fun oldRootHandlersCannotStopCancelOrMoveReplacementBoundRequest() = retainedRootCannotControlReplacement("bound")

    @Test fun reservationAckStaysWarmingUntilSameSessionRecordingFrame() {
        val(controller,service,fake)=bound()
        try {
            call(service,"beginDictationFromOverlay",false)
            val request=fake.commands.single().getLong("requestId")
            fake.event("started",request,sid)
            assertFalse("Core reserved is not PCM ready",field(service,"recording") as Boolean)
            assertTrue("Warming stays visible",field(service,"armed") as Boolean)
            service.onCapsuleStateChangedWithSession("starting",null,0f,sid)
            assertFalse(field(service,"recording") as Boolean)
            service.onCapsuleStateChangedWithSession("recording",null,0.5f,external)
            assertFalse("Foreign ready cannot redden owned warming",field(service,"recording") as Boolean)
            service.onCapsuleStateChangedWithSession("recording",null,0.5f,sid)
            assertTrue(field(service,"recording") as Boolean)
            fake.event("started",request,sid)
            assertTrue("Duplicate reservation ack cannot regress ready recording",field(service,"recording") as Boolean)
            call(service,"endNative",true,false,false)
            assertEquals("cancel",fake.commands.last().getString("action"))
            assertEquals(sid,fake.commands.last().getString("sessionId"))
        } finally {controller.destroy()}
    }

    @Test fun repeatedShowReconciliationRetainsRegisteredRootBeforeFirstAttachment() {
        val(controller,service,fake)=bound()
        val root=field(service,"nativeRoot") as FrameLayout
        val pendingParent=FrameLayout(service)
        try {
            pendingParent.addView(root)
            root.layoutParams=WindowManager.LayoutParams()
            setField(service,"rootView",root)
            assertFalse("First traversal has not attached the registered root",root.isAttachedToWindow)
            assertNotNull(root.parent)
            val owner=fake.owner
            repeat(4) { call(service,"reconcileOverlayRoots") }
            assertSame("Do not orphan an accepted but not yet attached window",root,field(service,"rootView"))
            assertSame(root,field(service,"nativeRoot"))
            assertEquals(owner,fake.owner)
            assertTrue(root.isEnabled)
            assertTrue(fake.revoked.isEmpty())
        } finally { controller.destroy();pendingParent.removeAllViews() }
    }

    @Test fun repeatedTapWhileFinishingDoesNotCancelRecognitionOrPendingStop() {
        for (acknowledged in listOf(false,true)) {
            val(controller,service,fake)=bound()
            fake.commands.clear()
            try {
                call(service,"handleIconClick")
                val request=fake.commands.single().getLong("requestId")
                if(acknowledged) fake.event("started",request,sid)
                call(service,"handleIconClick") // stop, possibly queued before reservation
                repeat(3) { call(service,"handleIconClick") }
                if(!acknowledged) fake.event("started",request,sid)
                assertEquals(listOf("start","stop"),fake.commands.map{it.getString("action")})
                assertTrue((field(service,"nativeBinding") as OverlayProducerBinding).ending)
                fake.event("completed",request,sid)
                assertFalse((field(service,"nativeBinding") as OverlayProducerBinding).active)
            } finally { controller.destroy() }
        }
    }

    private fun touchCancellation(hold:Boolean,finish:Boolean=false) {
        val(controller,service,fake)=bound()
        val activity=Robolectric.buildActivity(Activity::class.java).setup().visible()
        try {
            val root=field(service,"nativeRoot") as FrameLayout
            activity.get().setContentView(root);Shadows.shadowOf(Looper.getMainLooper()).idle()
            setField(service,"rootView",root)
            call(service,"attachDragHandler",root,WindowManager.LayoutParams())
            assertTrue(root.isAttachedToWindow)
            val touch=Shadows.shadowOf(root).onTouchListener!!
            fun dispatch(action:Int) {
                MotionEvent.obtain(1,2,action,0f,0f,0).also{touch.onTouch(root,it);it.recycle()}
            }
            call(service,"beginDictationFromOverlay",false)
            dispatch(MotionEvent.ACTION_DOWN)
            // Model a hold-owned stream, without creating a second overlay window
            // in Robolectric's Activity attachment fixture.
            setField(service,"longPressRecording",hold)
            val request=fake.commands.single().getLong("requestId")
            fake.event("started",request,sid)
            if(finish) call(service,"stopRecordingFromOverlay",false)
            dispatch(MotionEvent.ACTION_CANCEL)
            val expected=if(finish) listOf("start","stop") else if(hold) listOf("start","cancel") else listOf("start")
            assertEquals(expected,fake.commands.map{it.getString("action")})
        } finally { controller.destroy();activity.pause().stop().destroy() }
    }
    @Test fun cancelledTapStreamDoesNotDiscardActiveTapRecording() = touchCancellation(false)
    @Test fun cancelledHoldStreamCancelsOnlyItsOwnRecording() = touchCancellation(true)
    @Test fun cancelledTouchCannotDiscardRecognitionAfterHoldRelease() = touchCancellation(true,true)

    @Test fun matchingNonterminalStyleNoticeShowsFailureWithoutReleasingCapture() {
        val(controller,service,fake)=bound()
        try {
            call(service,"beginDictationFromOverlay",false)
            val request=fake.commands.single().getLong("requestId")
            fake.event("started",request,sid)
            service.onCapsuleStateChangedWithSession("recording",null,0.3f,sid)
            val binding=field(service,"nativeBinding") as OverlayProducerBinding
            org.robolectric.shadows.ShadowToast.reset()
            fun notice(id:Long,session:String,error:String="StyleChangeFailed",terminal:Boolean=false) {
                fake.observer?.invoke(JSONObject().put("kind","notice").put("requestId",id)
                    .put("sessionId",session).put("error",error).put("terminal",terminal).toString())
                Shadows.shadowOf(Looper.getMainLooper()).idle()
            }
            val before=fake.commands.size
            notice(request+1,sid);notice(request,external);notice(request,sid,"UnknownNotice");notice(request,sid,terminal=true)
            assertEquals(0,org.robolectric.shadows.ShadowToast.shownToastCount())
            notice(request,sid)
            assertEquals("风格切换失败；当前录音仍可继续或取消",org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
            assertTrue(binding.owns(request,sid));assertFalse(binding.ending)
            assertTrue(field(service,"recording") as Boolean)
            assertEquals(before,fake.commands.size)
            call(service,"endNative",true,false,false)
            assertEquals("cancel",fake.commands.last().getString("action"))
            assertEquals(sid,fake.commands.last().getString("sessionId"))
        } finally {controller.destroy()}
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
