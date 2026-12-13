package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.view.MotionEvent
import android.view.View
import kotlin.math.hypot

/** Display samples never enter the normalized recognition payload. */
internal class ImeHandwritingView(context:Context, private val overlay:Boolean=false, private val changed:(List<List<Pair<Float,Float>>>)->Unit):View(context){
    private data class Ink(val x:Float,val y:Float,val time:Long,val width:Float)
    private var strokes=mutableListOf<MutableList<Pair<Float,Float>>>()
    private val display=mutableListOf<MutableList<Ink>>()
    private var drawing=false
    private var pointer = -1
    private val prefs=context.getSharedPreferences("openless_ime_ui",Context.MODE_PRIVATE)
    private val pen=Paint(Paint.ANTI_ALIAS_FLAG).apply{style=Paint.Style.STROKE;strokeCap=Paint.Cap.ROUND;strokeJoin=Paint.Join.ROUND}
    private val guide=Paint().apply{color=0xffbbbbbb.toInt();strokeWidth=1f}
    private fun baseWidth()=prefs.getInt("ime_ink_width",3).coerceIn(1,8)*resources.displayMetrics.density
    var recognitionDelayMs = 0L
    private var waiting = false
    private val recognize = Runnable { waiting = false; changed(strokes.map { it.toList() }) }
    private fun stopTimer() { removeCallbacks(recognize); waiting = false }
    fun flushRecognition() { if (waiting) { stopTimer(); recognize.run() } }
    private fun penUp() {
        stopTimer()
        if (recognitionDelayMs == 0L) recognize.run() else { waiting = true; postDelayed(recognize, recognitionDelayMs) }
    }
    init {
        contentDescription = "手写画板，支持多笔画"
        if (!overlay) {
            background = android.graphics.drawable.GradientDrawable().apply {
                setColor(0xfff3f4f6.toInt()); setStroke(1, 0xffc8cbd0.toInt())
                cornerRadius = 12f * resources.displayMetrics.density
            }
            guide.pathEffect = android.graphics.DashPathEffect(floatArrayOf(9f, 8f), 0f)
            guide.color = 0xffc9ccd1.toInt()
        }
        isFocusable = !overlay
    }
    fun setInk(ink:List<List<Pair<Float,Float>>>){if(drawing||waiting||ink==strokes)return;
        // An earlier recognition can finish after more pen-up events. Its shorter
        // prefix is an acknowledgement, never permission to erase newer strokes.
        if(ink.isNotEmpty() && ink.size<strokes.size && ink.indices.all{ink[it]==strokes[it]})return;strokes=ink.map{it.toMutableList()}.toMutableList();display.clear();val now=android.os.SystemClock.uptimeMillis();ink.forEach{s->display.add(s.map{Ink(it.first,it.second,now,baseWidth())}.toMutableList())};invalidate()}
    fun reset(){stopTimer();drawing=false;pointer=-1;strokes.clear();display.clear();invalidate()}
    fun clear(){reset();changed(emptyList())}
    fun backstroke():Boolean{if(strokes.isEmpty())return false;stopTimer();drawing=false;pointer=-1;strokes.removeAt(strokes.lastIndex);if(display.isNotEmpty())display.removeAt(display.lastIndex);invalidate();changed(strokes.map{it.toList()});return true}
    override fun onDraw(canvas:Canvas){super.onDraw(canvas);if(!overlay){canvas.drawLine(width/2f,0f,width/2f,height.toFloat(),guide);canvas.drawLine(0f,height/2f,width.toFloat(),height/2f,guide)}
        pen.color=prefs.getInt("ime_ink_color",0xff2865ba.toInt());val now=android.os.SystemClock.uptimeMillis();val fade=prefs.getBoolean("ime_ink_fade",true);var animate=false
        display.forEachIndexed{index,s->
            if(s.isEmpty())return@forEachIndexed
            val age=(now-s.last().time).coerceAtLeast(0);val active=drawing&&index==display.lastIndex
            pen.alpha=if(!fade||active)255 else (255-(age-700).coerceAtLeast(0)*170/600).coerceIn(85,255).toInt()
            if(fade&&!active&&age<1300)animate=true
            if(s.size==1){pen.style=Paint.Style.FILL;canvas.drawCircle(s[0].x*width,s[0].y*height,s[0].width/2,pen);pen.style=Paint.Style.STROKE}
            for (i in 1 until s.size) {
                val a = s[i-1]; val b = s[i]
                pen.strokeWidth=(a.width+b.width)/2
                canvas.drawLine(a.x*width,a.y*height,b.x*width,b.y*height,pen)
            }
        };if(animate)postInvalidateOnAnimation()
    }
    override fun onTouchEvent(event:MotionEvent):Boolean=if(overlay)false else feed(event)
    fun feed(event:MotionEvent):Boolean{
        if(!isEnabled||width==0||height==0)return false
        when(event.actionMasked){
            MotionEvent.ACTION_DOWN->{if(strokes.size>=32||strokes.sumOf{it.size}>=4096)return false;stopTimer();drawing=true;pointer=event.getPointerId(0);strokes.add(mutableListOf());display.add(mutableListOf());parent?.requestDisallowInterceptTouchEvent(true);point(event)}
            MotionEvent.ACTION_POINTER_DOWN,MotionEvent.ACTION_CANCEL->{cancelStroke()}
            MotionEvent.ACTION_MOVE->{if(drawing)point(event)}
            MotionEvent.ACTION_UP->{if(drawing){point(event);drawing=false;pointer=-1;penUp();performClick();invalidate()};parent?.requestDisallowInterceptTouchEvent(false)}
        };return true
    }
    private fun cancelStroke(){
        if(drawing && strokes.isNotEmpty()) {
            strokes.removeAt(strokes.lastIndex); display.removeAt(display.lastIndex)
            if (recognitionDelayMs > 0 && strokes.isNotEmpty()) penUp()
        }
        drawing=false;pointer=-1;invalidate();parent?.requestDisallowInterceptTouchEvent(false)
    }
    private fun point(e:MotionEvent){
        val index=e.findPointerIndex(pointer);if(index<0){cancelStroke();return};val s=strokes.lastOrNull()?:return
        val x=(e.getX(index)/width).coerceIn(0f,1f);val y=(e.getY(index)/height).coerceIn(0f,1f)
        if(!x.isFinite()||!y.isFinite()||s.size>=256||strokes.sumOf{it.size}>=4096)return
        val d=display.last();val last=d.lastOrNull();val dt=if(last==null)0 else e.eventTime-last.time
        val speed=if(last!=null&&dt>0)hypot((x-last.x)*width,(y-last.y)*height)/dt/resources.displayMetrics.density else 0f
        val pressure=e.getPressure(index);val stylus=e.getToolType(index)==MotionEvent.TOOL_TYPE_STYLUS||e.getToolType(index)==MotionEvent.TOOL_TYPE_ERASER
        val range=e.device?.getMotionRange(MotionEvent.AXIS_PRESSURE,e.source)
        val hardware=stylus&&range!=null&&range.range>0f&&pressure.isFinite()&&pressure>range.min&&pressure<=range.max
        val normalized=if(hardware&&range!=null)((pressure-range.min)/range.range).coerceIn(0f,1f)else 0f
        val factor=if(!prefs.getBoolean("ime_ink_dynamic",true))1f else if(hardware)0.45f+normalized*1.1f else (1.2f/(1f+speed*0.55f)).coerceIn(0.45f,1.2f)
        val target=baseWidth()*factor;val w=last?.let{it.width*0.65f+target*0.35f}?:target
        s.add(x to y);d.add(Ink(x,y,e.eventTime,w));invalidate()
    }
    override fun onDetachedFromWindow(){if(drawing)cancelStroke();stopTimer();super.onDetachedFromWindow()}
    override fun performClick():Boolean{super.performClick();return true}
}
