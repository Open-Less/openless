package com.openless.app

import android.view.MotionEvent
import kotlin.math.hypot

/** Empty-side buttons own only streams that started on that side. Never synthesize from a key's UP. */
internal class ImeSideGesture(private val slop:Float) {
    var active=false; private set
    private var pointer=-1
    private var x=0f
    private var y=0f
    private var button=-1
    private var eligible=false
    fun down(id:Int,x:Float,y:Float,button:Int) {
        active=true;pointer=id;this.x=x;this.y=y;this.button=button;eligible=button>=0
    }
    fun cancel() { active=false;eligible=false;pointer=-1 }
    fun event(action:Int,id:Int,x:Float,y:Float,button:Int):Int? {
        if(!active)return null
        if(id!=pointer || hypot(x-this.x,y-this.y)>slop || button!=this.button)eligible=false
        when(action) {
            MotionEvent.ACTION_POINTER_DOWN,MotionEvent.ACTION_POINTER_UP -> eligible=false
            MotionEvent.ACTION_CANCEL -> cancel()
            MotionEvent.ACTION_UP -> { val result=if(eligible)this.button else null;cancel();return result }
        }
        return null
    }
}
