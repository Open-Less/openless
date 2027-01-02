package com.openless.app

import android.graphics.Rect
import android.graphics.Region
import android.os.Build
import android.view.View
import android.view.WindowInsets

/** No hardcoded Huawei strip size: use navigation + mandatory gesture insets,
 * including hidden navigation bars. All geometry here is in window coordinates. */
internal object ImeGestureInsets {
    fun fourSides(insets: WindowInsets?): ImeWindowGeometry.Insets {
        if(insets == null) return ImeWindowGeometry.Insets()
        if(Build.VERSION.SDK_INT >= 30) {
            val bars=insets.getInsetsIgnoringVisibility(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            val gestures=insets.getInsets(WindowInsets.Type.mandatorySystemGestures())
            return ImeWindowGeometry.Insets(maxOf(bars.left,gestures.left),maxOf(bars.top,gestures.top),
                maxOf(bars.right,gestures.right),maxOf(bars.bottom,gestures.bottom))
        }
        val cutout=if(Build.VERSION.SDK_INT >= 28) insets.displayCutout else null
        val gestures=if(Build.VERSION.SDK_INT >= 29) insets.mandatorySystemGestureInsets else null
        return ImeWindowGeometry.Insets(maxOf(insets.systemWindowInsetLeft,insets.stableInsetLeft,cutout?.safeInsetLeft ?: 0,gestures?.left ?: 0),
            maxOf(insets.systemWindowInsetTop,insets.stableInsetTop,cutout?.safeInsetTop ?: 0,gestures?.top ?: 0),
            maxOf(insets.systemWindowInsetRight,insets.stableInsetRight,cutout?.safeInsetRight ?: 0,gestures?.right ?: 0),
            bottom(insets))
    }

    fun bottom(insets: WindowInsets?): Int {
        if (insets == null) return 0
        return if (Build.VERSION.SDK_INT >= 30) {
            maxOf(insets.getInsetsIgnoringVisibility(WindowInsets.Type.navigationBars()).bottom,
                insets.getInsets(WindowInsets.Type.mandatorySystemGestures()).bottom)
        } else if (Build.VERSION.SDK_INT >= 29) {
            maxOf(insets.stableInsetBottom, insets.systemWindowInsetBottom,
                insets.mandatorySystemGestureInsets.bottom)
        } else maxOf(insets.stableInsetBottom, insets.systemWindowInsetBottom)
    }

    fun bottom(view: View, insets: WindowInsets? = view.rootWindowInsets): Int {
        val reported = bottom(insets)
        // EMUI 10 (including LYA-AL00) can publish ZERO navigation and mandatory
        // insets while its independent GestureNavBottom window is enabled.
        val huaweiGestures = android.os.Build.MANUFACTURER.equals("HUAWEI", true) &&
            android.provider.Settings.Secure.getInt(view.context.contentResolver, "secure_gesture_navigation", 0) == 1
        if (reported > 0 || !huaweiGestures) return reported
        val resources = view.resources
        val id = resources.getIdentifier("gesture_nav_bottom_window_height", "dimen", "android")
            .takeIf { it != 0 } ?: resources.getIdentifier("navigation_bar_height", "dimen", "android")
        return if (id != 0) resources.getDimensionPixelSize(id) else (40 * resources.displayMetrics.density).toInt()
    }

    fun clip(region: Region, windowWidth: Int, safeBottom: Int) {
        region.op(Rect(0, 0, windowWidth.coerceAtLeast(0), safeBottom.coerceAtLeast(0)), Region.Op.INTERSECT)
    }

    /** Use the laid-out input host, NOT decor height or display height. OEM IME
     * decor can resize independently of its content. The host has already
     * reserved the gesture spacer; subtract that exact spacer once, in window
     * coordinates, so clipping can never cut through the last key row. */
    fun clipTouchableRegion(region: Region, host: ImeSurfaceHost) {
        val location = IntArray(2)
        host.getLocationInWindow(location)
        region.op(Rect(location[0], location[1], location[0] + host.width,
            location[1] + host.height - host.paddingBottom), Region.Op.INTERSECT)
    }
}
