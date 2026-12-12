package com.openless.app

import android.graphics.Rect
import android.view.View

/** getGlobalVisibleRect is root-local, NOT screen-local. IME Insets are window-local. */
internal object ImeVisibleGeometry {
    fun inWindow(view: View?): Rect? = visible(view, false)
    fun onScreen(view: View?): Rect? = visible(view, true)

    private fun visible(view: View?, screen: Boolean): Rect? {
        if (view == null || !view.isShown) return null
        val rect = Rect()
        if (!view.getGlobalVisibleRect(rect) || rect.isEmpty) return null
        val rootOrigin = IntArray(2)
        if (screen) view.rootView.getLocationOnScreen(rootOrigin)
        else view.rootView.getLocationInWindow(rootOrigin)
        rect.offset(rootOrigin[0], rootOrigin[1])
        return rect
    }
}
