package com.openless.app

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF

/** Density-independent outline glyphs; no font-dependent microphone or chevron fallback. */
internal object ImeIcons {
    fun microphone(canvas: Canvas, paint: Paint, cx: Float, cy: Float, size: Float) {
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = size * .085f
        paint.strokeCap = Paint.Cap.ROUND
        paint.strokeJoin = Paint.Join.ROUND
        canvas.drawRoundRect(RectF(cx-size*.16f, cy-size*.43f, cx+size*.16f, cy+size*.12f), size*.16f, size*.16f, paint)
        canvas.drawArc(RectF(cx-size*.30f, cy-size*.25f, cx+size*.30f, cy+size*.28f), 0f, 180f, false, paint)
        canvas.drawLine(cx-size*.30f, cy-size*.06f, cx-size*.30f, cy, paint)
        canvas.drawLine(cx+size*.30f, cy-size*.06f, cx+size*.30f, cy, paint)
        canvas.drawLine(cx, cy+size*.28f, cx, cy+size*.46f, paint)
        paint.style = Paint.Style.FILL
    }
    fun smile(canvas: Canvas, paint: Paint, cx: Float, cy: Float, size: Float) {
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = size * .075f
        paint.strokeCap = Paint.Cap.ROUND
        canvas.drawCircle(cx, cy, size * .42f, paint)
        canvas.drawArc(RectF(cx-size*.24f,cy-size*.16f,cx+size*.24f,cy+size*.25f), 10f, 160f, false, paint)
        paint.style = Paint.Style.FILL
        canvas.drawCircle(cx-size*.15f, cy-size*.14f, size*.045f, paint)
        canvas.drawCircle(cx+size*.15f, cy-size*.14f, size*.045f, paint)
    }
    /** Shared 24-unit outline grid for both expanded tools and compact shortcuts. */
    /** Shared glyph and inset for the live header, slots and both settings catalogues. */
    fun toolbar(canvas: Canvas, paint: Paint, id: String, width: Int, height: Int) {
        // Preview and runtime both draw on transparent ink bitmaps. The editor's
        // selected pill uses the opaque accent, the header uses semi-transparent
        // text; normalize to the text alpha so coverage matches at either size.
        val savedAlpha = paint.alpha
        paint.alpha = 0xE6
        tool(canvas, paint, id, width / 2f, height / 2f, minOf(width, height) * .58f)
        paint.alpha = savedAlpha
    }

    fun tool(canvas: Canvas, paint: Paint, id: String, cx: Float, cy: Float, size: Float) {
        if(id=="voice" || id=="dictation") { microphone(canvas,paint,cx,cy,size); return }
        if(id=="kaomoji") { smile(canvas,paint,cx,cy,size); return }
        canvas.save(); canvas.translate(cx-size/2,cy-size/2); canvas.scale(size/24,size/24)
        paint.style=Paint.Style.STROKE; paint.strokeWidth=1.7f; paint.strokeCap=Paint.Cap.ROUND; paint.strokeJoin=Paint.Join.ROUND
        fun line(x:Float,y:Float,a:Float,b:Float)=canvas.drawLine(x,y,a,b,paint)
        fun box(l:Float,t:Float,r:Float,b:Float)=canvas.drawRoundRect(RectF(l,t,r,b),2f,2f,paint)
        when(id) {
            "delete" -> {
                line(3f, 6f, 21f, 6f); line(9f, 3f, 15f, 3f)
                canvas.drawPath(Path().apply {
                    moveTo(6f, 6f); lineTo(7f, 21f); lineTo(17f, 21f); lineTo(18f, 6f)
                }, paint)
                line(10f, 10f, 10f, 17f); line(14f, 10f, 14f, 17f)
            }
            "save" -> {
                canvas.drawPath(Path().apply {
                    moveTo(5f, 3f); lineTo(19f, 3f); lineTo(19f, 21f)
                    lineTo(12f, 16f); lineTo(5f, 21f); close()
                }, paint)
                line(9f, 10f, 15f, 10f); line(12f, 7f, 12f, 13f)
            }
            "dock" -> { box(2f,15f,22f,21f); line(12f,2f,12f,11f); line(8f,7f,12f,11f); line(16f,7f,12f,11f) }
            "hide" -> { line(4f,8f,12f,16f); line(12f,16f,20f,8f) }
            "erase" -> {
                canvas.drawPath(Path().apply { moveTo(2f,12f); lineTo(8f,5f); lineTo(22f,5f); lineTo(22f,19f); lineTo(8f,19f); close() }, paint)
                line(11f,9f,17f,15f); line(17f,9f,11f,15f)
            }
            "enter" -> { line(20f,5f,20f,14f); line(20f,14f,4f,14f); line(9f,9f,4f,14f); line(9f,19f,4f,14f) }
            "clipboard" -> { box(5f,5f,19f,22f); box(9f,2f,15f,7f); line(9f,12f,15f,12f); line(9f,16f,15f,16f) }
            "polish" -> { canvas.drawPath(Path().apply{moveTo(12f,2f);lineTo(15f,9f);lineTo(22f,12f);lineTo(15f,15f);lineTo(12f,22f);lineTo(9f,15f);lineTo(2f,12f);lineTo(9f,9f);close()},paint) }
            "modes", "normal", "pinyin26" -> { box(2f,5f,22f,20f); for(y in listOf(9f,13f))for(x in listOf(6f,10f,14f,18f))line(x,y,x+.3f,y); line(8f,17f,16f,17f) }
            "pinyin9" -> {
                box(3f,3f,21f,21f)
                for (p in listOf(9f,15f)) { line(p,3f,p,21f); line(3f,p,21f,p) }
            }
            "wubi" -> {
                line(4f,4f,20f,4f); line(10f,4f,7f,20f); line(5f,10f,17f,10f)
                line(17f,10f,17f,20f); line(2f,20f,22f,20f)
            }
            "double" -> { box(2f,5f,15f,15f); box(9f,10f,22f,20f) }
            "stroke" -> { line(3f,5f,10f,5f); line(16f,2f,16f,9f); line(9f,13f,3f,21f); line(15f,13f,21f,21f) }
            "thumb" -> {
                for (x in listOf(1f,14f)) {
                    box(x,6f,x+9f,19f); line(x+3f,10f,x+6f,10f); line(x+3f,15f,x+6f,15f)
                }
            }
            "system" -> { canvas.drawCircle(12f,12f,9f,paint); canvas.drawOval(RectF(8f,3f,16f,21f),paint); line(3f,12f,21f,12f); line(5f,7f,19f,7f); line(5f,17f,19f,17f) }
            "symbols" -> { line(9f,3f,6f,21f); line(18f,3f,15f,21f); line(3f,9f,22f,9f); line(2f,15f,21f,15f) }
            "numbers" -> { line(5f,7f,8f,4f); line(8f,4f,8f,20f); canvas.drawPath(Path().apply{moveTo(13f,7f);cubicTo(13f,1f,23f,3f,20f,9f);lineTo(13f,20f);lineTo(22f,20f)},paint) }
            "resize" -> { box(6f,6f,18f,18f); line(2f,8f,2f,2f);line(2f,2f,8f,2f);line(16f,22f,22f,22f);line(22f,22f,22f,16f) }
            "settings" -> { canvas.drawCircle(12f,12f,5f,paint); for(i in 0 until 8) { canvas.save();canvas.rotate(i*45f,12f,12f);line(12f,2f,12f,5f);canvas.restore() } }
            "traditional" -> { box(3f,3f,21f,21f);line(7f,8f,17f,8f);line(7f,12f,17f,12f);line(12f,5f,12f,19f);line(7f,16f,17f,16f) }
            "language" -> { canvas.drawCircle(12f,12f,9f,paint);line(7f,15f,10f,7f);line(10f,7f,13f,15f);line(8f,12f,12f,12f);line(16f,8f,16f,16f) }
            "customize" -> { for(y in listOf(6f,12f,18f))line(3f,y,21f,y); canvas.drawCircle(8f,6f,2f,paint);canvas.drawCircle(16f,12f,2f,paint);canvas.drawCircle(9f,18f,2f,paint) }
            "handwriting" -> { line(4f,20f,7f,14f);line(7f,14f,18f,3f);line(18f,3f,21f,6f);line(21f,6f,10f,17f);line(10f,17f,4f,20f);line(4f,22f,21f,22f) }
            "camera" -> {
                box(2f,7f,22f,20f); line(8f,7f,10f,4f); line(10f,4f,14f,4f); line(14f,4f,16f,7f)
                canvas.drawCircle(12f,13.5f,4f,paint); line(5f,10.5f,5f,10.6f)
            }
            "onehand" -> { box(5f,2f,19f,22f);line(10f,18f,14f,18f);line(12f,7f,8f,11f);line(8f,11f,12f,15f);line(8f,11f,16f,11f) }
            "floating" -> { box(2f,7f,22f,21f);line(8f,3f,16f,3f);line(12f,1f,12f,5f);line(6f,12f,18f,12f);line(7f,16f,17f,16f) }
            "translation" -> { line(3f,5f,14f,5f);line(8f,2f,8f,5f);canvas.drawPath(Path().apply{moveTo(12f,5f);quadTo(11f,12f,3f,16f);moveTo(5f,8f);quadTo(8f,13f,13f,15f)},paint);line(14f,21f,18f,10f);line(18f,10f,22f,21f);line(16f,17f,20f,17f) }
            else -> { box(2f,5f,22f,20f);for(y in listOf(9f,13f))for(x in listOf(6f,10f,14f,18f))line(x,y,x+.3f,y);line(8f,17f,16f,17f) }
        }
        paint.style=Paint.Style.FILL; canvas.restore()
    }
    fun chevron(canvas: Canvas, paint: Paint, cx: Float, cy: Float, size: Float) {
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = size * .09f
        paint.strokeCap = Paint.Cap.ROUND
        paint.strokeJoin = Paint.Join.ROUND
        canvas.drawPath(Path().apply { moveTo(cx-size*.3f,cy-size*.12f); lineTo(cx,cy+size*.17f); lineTo(cx+size*.3f,cy-size*.12f) }, paint)
        paint.style = Paint.Style.FILL
    }
}
