package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.view.MotionEvent
import android.view.View

/** Native pen surface: 32 strokes, 256 points/stroke, 4096 total. Never reads an editor. */
internal class ImeHandwritingView(context:Context, private val changed:(List<List<Pair<Float,Float>>>)->Unit):View(context){
    private var strokes=mutableListOf<MutableList<Pair<Float,Float>>>()
    private var drawing=false
    private val pen=Paint(Paint.ANTI_ALIAS_FLAG).apply{color=0xff2865ba.toInt();style=Paint.Style.STROKE;strokeWidth=5f;strokeCap=Paint.Cap.ROUND;strokeJoin=Paint.Join.ROUND}
    private val guide=Paint().apply{color=0xffbbbbbb.toInt();strokeWidth=1f}
    init{contentDescription="手写画板，支持多笔画";setBackgroundColor(0xfffafafa.toInt());isFocusable=true}
    fun setInk(ink:List<List<Pair<Float,Float>>>){if(drawing)return;strokes=ink.map{it.toMutableList()}.toMutableList();invalidate()}
    fun reset(){drawing=false;strokes.clear();invalidate()}
    fun clear(){reset();changed(emptyList())}
    fun backstroke():Boolean{if(strokes.isEmpty())return false;drawing=false;strokes.removeAt(strokes.lastIndex);invalidate();changed(strokes.map{it.toList()});return true}
    override fun onDraw(canvas:Canvas){super.onDraw(canvas);canvas.drawLine(width/2f,0f,width/2f,height.toFloat(),guide);canvas.drawLine(0f,height/2f,width.toFloat(),height/2f,guide)
        for(s in strokes){if(s.isEmpty())continue;val path=Path();path.moveTo(s[0].first*width,s[0].second*height);s.drop(1).forEach{path.lineTo(it.first*width,it.second*height)};if(s.size==1)canvas.drawCircle(s[0].first*width,s[0].second*height,2f,pen)else canvas.drawPath(path,pen)}
    }
    override fun onTouchEvent(event:MotionEvent):Boolean{
        if(!isEnabled||width==0||height==0)return false
        when(event.actionMasked){
            MotionEvent.ACTION_DOWN->{if(strokes.size>=32||strokes.sumOf{it.size}>=4096)return false;drawing=true;strokes.add(mutableListOf());parent?.requestDisallowInterceptTouchEvent(true);point(event)}
            MotionEvent.ACTION_MOVE->{if(drawing)point(event)}
            MotionEvent.ACTION_UP->{if(drawing){point(event);drawing=false;changed(strokes.map{it.toList()});performClick()};parent?.requestDisallowInterceptTouchEvent(false)}
            MotionEvent.ACTION_CANCEL->{if(drawing&&strokes.isNotEmpty())strokes.removeAt(strokes.lastIndex);drawing=false;invalidate();parent?.requestDisallowInterceptTouchEvent(false)}
        };return true
    }
    private fun point(e:MotionEvent){val s=strokes.lastOrNull()?:return;if(s.size<256&&strokes.sumOf{it.size}<4096){s.add((e.x/width).coerceIn(0f,1f) to (e.y/height).coerceIn(0f,1f));invalidate()}}
    override fun performClick():Boolean{super.performClick();return true}
}
