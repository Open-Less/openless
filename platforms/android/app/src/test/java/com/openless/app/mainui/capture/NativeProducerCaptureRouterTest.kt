package com.openless.app.mainui.capture

import com.openless.app.*
import org.junit.Assert.*
import org.junit.Test

class NativeProducerCaptureRouterTest {
    private class Bridge:OpenLessProducerCaptureBridge {
        val calls=mutableListOf<CaptureProducerOwner>()
        override fun updateOwner(owner:CaptureProducerOwner,active:Boolean,attached:Boolean,sensitive:Boolean){calls+=owner}
        override fun command(owner:CaptureProducerOwner,json:String):String{calls+=owner;return json}
        override fun revokeOwner(owner:CaptureProducerOwner){calls+=owner}
        override fun observe(owner:CaptureProducerOwner,callback:(String)->Unit):AutoCloseable{calls+=owner;return AutoCloseable{}}
    }
    @Test fun overlayAndImeRequestNumbersNeverShareAnOwnershipDomain(){
        val ime=Bridge();val overlay=Bridge();val router=NativeProducerCaptureRouter(ime,overlay)
        val i=CaptureProducerOwner(CaptureProducerSource.IME,1,1)
        val o=CaptureProducerOwner(CaptureProducerSource.OVERLAY,1,1)
        router.command(i,"ime");router.command(o,"overlay");router.revokeOwner(o)
        assertEquals(listOf(i),ime.calls);assertEquals(listOf(o,o),overlay.calls)
    }
    @Test fun observationAndLifecycleUseTheSameProducerDomain(){
        val ime=Bridge();val overlay=Bridge();val router=NativeProducerCaptureRouter(ime,overlay)
        val o=CaptureProducerOwner(CaptureProducerSource.OVERLAY,5,3)
        router.observe(o){}.close();router.updateOwner(o,true,true,false)
        assertTrue(ime.calls.isEmpty());assertEquals(listOf(o,o),overlay.calls)
    }
}
