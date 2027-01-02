package com.openless.app

/** Physical window coordinates, NOT screen coordinates. Insets are reserved once:
 * a framework-applied offset is subtracted before any local reservation. */
internal object ImeWindowGeometry {
    data class Insets(val left: Int = 0, val top: Int = 0, val right: Int = 0, val bottom: Int = 0)
    data class Frame(val left: Int, val top: Int, val right: Int, val bottom: Int) {
        val width get() = (right-left).coerceAtLeast(0)
        val height get() = (bottom-top).coerceAtLeast(0)
    }
    fun safeLocal(width: Int,height: Int,originX: Int,originY: Int,windowWidth: Int,windowHeight: Int,insets: Insets): Frame {
        val l = (insets.left-originX).coerceIn(0,width.coerceAtLeast(0))
        val t = (insets.top-originY).coerceIn(0,height.coerceAtLeast(0))
        val r = (windowWidth-insets.right-originX).coerceIn(l,width.coerceAtLeast(l))
        val b = (windowHeight-insets.bottom-originY).coerceIn(t,height.coerceAtLeast(t))
        return Frame(l,t,r,b)
    }
    fun popup(anchorX: Float,anchorY: Float,width: Int,height: Int,safe: Frame): Frame {
        val w=width.coerceIn(0,safe.width); val h=height.coerceIn(0,safe.height)
        val x=anchorX.toInt().coerceIn(safe.left,safe.right-w)
        val y=anchorY.toInt().coerceIn(safe.top,safe.bottom-h)
        return Frame(x,y,x+w,y+h)
    }
}
