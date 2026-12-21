package com.openless.app.mainui.capture

import com.openless.app.CaptureProducerOwner
import com.openless.app.CaptureProducerSource
import com.openless.app.OpenLessProducerCaptureBridge

/** Routes capture commands and revocations separately for IME and overlay producers. */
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
