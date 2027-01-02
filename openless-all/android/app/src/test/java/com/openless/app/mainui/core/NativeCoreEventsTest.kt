package com.openless.app.mainui.core

import android.os.Looper
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],manifest=Config.NONE)
class NativeCoreEventsTest {
    @Test fun journalRestoreRefreshReachesMainWithoutReplayingAfterRetirement() {
        val received=mutableListOf<String>()
        val token=NativeCoreEvents.observe(object:NativeCoreEvents.Listener {
            override fun onCoreEvent(kind:String,payloadJson:String) {
                assertSame(Looper.getMainLooper(),Looper.myLooper());received+=kind
            }
        })
        val worker=Thread { NativeCoreEvents.onCoreEvent("android:restore-target","{}") }
        worker.start();worker.join();shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("android:restore-target"),received)
        NativeCoreEvents.onCoreEvent("android:restore-target","{}")
        token.close();shadowOf(Looper.getMainLooper()).idle()
        assertEquals(1,received.size)
    }
    @Test fun overlayEventsReachLiveReceiversOnMainButNeverReplayOrDeliverAfterUnsubscribe(){
        val events=mutableListOf<Pair<String,String>>()
        val token=NativeCoreEvents.observe(object:NativeCoreEvents.Listener{
            override fun onCoreEvent(kind:String,payloadJson:String){
                assertSame(Looper.getMainLooper(),Looper.myLooper());events+=kind to payloadJson
            }
        })
        val thread=Thread{NativeCoreEvents.onCoreEvent("android:overlay-state","{\"visible\":true}")}
        thread.start();thread.join()
        assertTrue(events.isEmpty())
        var late=0
        val lateToken=NativeCoreEvents.observe(object:NativeCoreEvents.Listener{
            override fun onCoreEvent(kind:String,payloadJson:String){late++}
        })
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf("android:overlay-state" to "{\"visible\":true}"),events);assertEquals(0,late)
        NativeCoreEvents.onCoreEvent("android:overlay-state","{}")
        token.close();lateToken.close();shadowOf(Looper.getMainLooper()).idle()
        assertEquals(1,events.size);assertEquals(0,late)
    }
    @Test fun unknownAndOversizedEventsStayRejectedAfterAddingTheOverlayType(){
        var calls=0
        val token=NativeCoreEvents.observe(object:NativeCoreEvents.Listener{
            override fun onCoreEvent(kind:String,payloadJson:String){calls++}
        })
        NativeCoreEvents.onCoreEvent("android:unknown-event","{}")
        NativeCoreEvents.onCoreEvent("android:overlay-state","x".repeat(1_048_577))
        shadowOf(Looper.getMainLooper()).idle();assertEquals(0,calls)
        NativeCoreEvents.onCoreEvent("android:overlay-state","{}")
        shadowOf(Looper.getMainLooper()).idle();assertEquals(1,calls)
        token.close()
    }
}
