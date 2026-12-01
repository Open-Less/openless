package com.openless.app.mainui.capture

import com.openless.app.CaptureProducerOwner
import com.openless.app.CaptureProducerSource
import com.openless.app.OpenLessProducerCaptureBridge

/** Separate producer state machines; an overlay command can never address an
 * IME request, and either producer's lifecycle cannot revoke the other. */
class NativeProducerCaptureRouter(
    private val ime:OpenLessProducerCaptureBridge,
    private val overlay:OpenLessProducerCaptureBridge,
):OpenLessProducerCaptureBridge {
    private fun bridge(owner:CaptureProducerOwner)=when(owner.source){
        CaptureProducerSource.IME->ime
        CaptureProducerSource.OVERLAY->overlay
    }
    override fun updateOwner(owner:CaptureProducerOwner,active:Boolean,attached:Boolean,sensitive:Boolean)=bridge(owner).updateOwner(owner,active,attached,sensitive)
    override fun command(owner:CaptureProducerOwner,json:String)=bridge(owner).command(owner,json)
    override fun revokeOwner(owner:CaptureProducerOwner)=bridge(owner).revokeOwner(owner)
    override fun observe(owner:CaptureProducerOwner,callback:(String)->Unit)=bridge(owner).observe(owner,callback)
}
