package com.openless.app.mainui.components

import android.app.Activity
import android.graphics.Rect
import android.graphics.drawable.ColorDrawable
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.PopupWindow
import android.widget.ScrollView

/** HTML openFloatingMenu: anchored, viewport-clamped, independently dismissible above a sheet. */
internal class NativeSettingsMenu(private val activity: Activity, private val theme: MainUiTheme) {
    data class Option(val title: String, val detail: String = "", val enabled: Boolean = true)
    private var popup: PopupWindow? = null
    val isShowing get() = popup?.isShowing == true
    fun dismiss() { popup?.dismiss(); popup = null }
    fun show(anchor: View, options: List<Option>, selected: Int, halfScreen: Boolean = false, title: String = "", choose: (Int) -> Unit) {
        dismiss()
        val card = MainUiViews.column(activity, if (halfScreen) 10 else 8).apply {
            background = rounded(theme.surface, activity.dp(if (halfScreen) 22f else 26f), theme.outline)
            clipToOutline = true
        }
        if (title.isNotEmpty()) card.addView(MainUiViews.text(activity, title, 12.5f, theme.secondaryText, true).apply {
            setPadding(activity.dp(10), activity.dp(4), activity.dp(10), activity.dp(8))
        })
        options.forEachIndexed { index, option ->
            card.addView(LinearLayout(activity).apply {
                orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
                minimumHeight = activity.dp(if (halfScreen) 54 else 48)
                setPadding(activity.dp(14), activity.dp(8), activity.dp(14), activity.dp(8))
                val labels = MainUiViews.column(activity)
                labels.addView(MainUiViews.text(activity, option.title, 15.5f, theme.text, selected == index))
                if (option.detail.isNotEmpty()) labels.addView(MainUiViews.text(activity, option.detail, 12f, theme.secondaryText))
                addView(labels, LinearLayout.LayoutParams(0, -2, 1f))
                addView(android.widget.ImageView(activity).apply {
                    setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.CHECK, theme.accent))
                    visibility = if (selected == index) View.VISIBLE else View.INVISIBLE
                }, LinearLayout.LayoutParams(activity.dp(18), activity.dp(18)))
                isEnabled = option.enabled; alpha = if (option.enabled) 1f else .45f
                isSelected = selected == index
                contentDescription = option.title + if (option.enabled) "" else " · 当前 Android 宿主不支持"
                background = ripple(if (selected == index) theme.accentSoft else android.graphics.Color.TRANSPARENT, activity.dp(14f), null, theme.accent)
                setOnClickListener { dismiss(); choose(index) }
            }, LinearLayout.LayoutParams(-1, -2))
        }
        val visible = Rect(); anchor.getWindowVisibleDisplayFrame(visible)
        if (visible.width() <= 0) visible.set(0, 0, activity.resources.displayMetrics.widthPixels, activity.resources.displayMetrics.heightPixels)
        val width = if (halfScreen) visible.width() - activity.dp(28) else activity.dp(260).coerceAtMost(visible.width() - activity.dp(28))
        val scroller = ScrollView(activity).apply { addView(card) }
        scroller.measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec((visible.height() * .56f).toInt(), View.MeasureSpec.AT_MOST))
        val height = if (halfScreen) scroller.measuredHeight.coerceAtLeast((visible.height() * .46f).toInt()) else scroller.measuredHeight
        val location = IntArray(2); anchor.getLocationOnScreen(location)
        val x = (location[0] + anchor.width - width).coerceIn(visible.left + activity.dp(14), (visible.right - width - activity.dp(14)).coerceAtLeast(visible.left + activity.dp(14)))
        val below = location[1] + anchor.height + activity.dp(6)
        val y = if (below + height <= visible.bottom - activity.dp(8)) below else (location[1] - height - activity.dp(6)).coerceAtLeast(visible.top + activity.dp(8))
        popup = PopupWindow(scroller, width, height, true).apply {
            setBackgroundDrawable(ColorDrawable(android.graphics.Color.TRANSPARENT))
            isOutsideTouchable = true; elevation = activity.dp(18f)
            inputMethodMode = PopupWindow.INPUT_METHOD_NOT_NEEDED
            showAtLocation(anchor, Gravity.TOP or Gravity.LEFT, x, y)
        }
    }
}
