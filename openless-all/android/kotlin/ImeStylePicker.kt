package com.openless.app

import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CompletableFuture

private fun android.content.Context.dp(value: Int) = (value * resources.displayMetrics.density).toInt()

/** IME-owned chooser; a one-shot choice does not change the active style. */
internal object ImeStylePicker {
    private var menu: android.widget.PopupWindow? = null
    private var request = 0
    private fun invoke(command: String, args: JSONObject = JSONObject()): Any {
        val envelope = JSONObject(OpenLessNative.nativeInvoke(command, args.toString()))
        check(envelope.optBoolean("ok")) { "风格服务不可用" }
        return envelope.get("value")
    }
    fun dismiss() {
        ++request
        menu?.let { if (it.isShowing) it.dismiss() }
        menu = null
    }

    fun show(anchor: ImeToolEditor, valid: () -> Boolean, changed: () -> Unit) {
        anchor.showStyleMenu(valid) { id ->
            changed() // A preview made under the previous style is no longer sendable.
            CompletableFuture.supplyAsync {
                invoke("activate_native_style", JSONObject().put("id", id))
            }.whenComplete { _, failure -> anchor.post {
                if (valid()) Toast.makeText(anchor.context,
                    if (failure == null) "风格已选择" else "风格选择未确认，请重试", Toast.LENGTH_SHORT).show()
            } }
        }
    }

    fun enabledStyles() = CompletableFuture.supplyAsync {
            val rows = invoke("list_style_packs") as JSONArray
            (0 until rows.length()).map { rows.getJSONObject(it) }.filter { it.optBoolean("enabled", true) }
        }

    fun choose(anchor: View, valid: () -> Boolean, selected: (String) -> Unit) {
        if (menu?.isShowing == true) { dismiss(); return }
        val token = ++request
        enabledStyles().whenComplete { rows, error -> anchor.post {
            if (token != request || !valid() || !anchor.isAttachedToWindow) return@post
            if (error != null || rows.isNullOrEmpty()) {
                Toast.makeText(anchor.context, "暂无可用风格包，请先在设置中配置", Toast.LENGTH_SHORT).show()
                return@post
            }
            // PopupMenu uses large platform rows and can cover the IME.  Keep the
            // chooser inside a compact, non-focusable overlay so the IME window
            // keeps focus and the underlying strip stays intact.
            val context = anchor.context
            val rowHeight = context.dp(40)
            val visibleRows = minOf(rows.size, 4)
            val popupHeight = visibleRows * rowHeight + context.dp(12)
            val list = LinearLayout(context).apply {
                tag = "ime-style-menu"
                orientation = LinearLayout.VERTICAL
                setPadding(context.dp(8), context.dp(6), context.dp(8), context.dp(6))
                // Rounded white sheet lives on the scroll container below so
                // the corners stay put while the rows scroll underneath.
            }
            var popup: android.widget.PopupWindow? = null
            rows.forEach { row ->
                list.addView(TextView(context).apply {
                    val name = row.getString("name")
                    text = (if (row.optBoolean("active")) "✓  " else "     ") + name
                    textSize = 14f; gravity = Gravity.CENTER_VERTICAL or Gravity.START
                    isSingleLine = true; maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    setTextColor(ImePalette.resolve(false).text)
                    setPadding(context.dp(10), 0, context.dp(10), 0)
                    setOnClickListener {
                        val id = row.getString("id")
                        popup?.dismiss()
                        if (valid()) selected(id)
                    }
                }, LinearLayout.LayoutParams(-1, rowHeight))
            }
            val scroll = ScrollView(context).apply {
                tag = "ime-style-scroll"
                isVerticalScrollBarEnabled = false
                // Resident rounded corners: the sheet outline belongs to the
                // scroll container and clips scrolled rows to it.
                background = GradientDrawable().apply {
                    setColor(Color.WHITE)
                    cornerRadius = context.dp(12).toFloat()
                }
                clipToOutline = true
                addView(list, ViewGroup.LayoutParams(-1, -2))
            }
            // Width hugs the widest style name instead of a fixed column.
            list.measure(
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
            )
            val menuWidth = minOf(
                list.measuredWidth,
                context.resources.displayMetrics.widthPixels - context.dp(16),
            )
            val overlay = android.widget.PopupWindow(scroll, menuWidth, popupHeight, false).apply {
                elevation = context.dp(8).toFloat()
                isOutsideTouchable = true
                setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            }
            popup = overlay
            overlay.setOnDismissListener { if (menu === overlay) menu = null }
            menu = overlay
            val target = anchor.findViewWithTag<View>("ime-tool-styles") ?: anchor
            val anchorHeight = target.height.takeIf { it > 0 } ?: anchor.height.takeIf { it > 0 } ?: context.dp(38)
            val onScreen = IntArray(2).also(target::getLocationOnScreen)
            val gap = context.dp(4)
            // 选润色包框限键盘内下移：以锚点窗口内底边为键盘下界（而非整屏高度），
            // 键盘下方空间不足时翻到锚点上方，始终不越出 IME 窗口。
            // IME window bottom on screen = anchor screen Y - anchor window Y + window height.
            // target.rootView is the IME decor view here; its height is the keyboard window height.
            val windowLoc = IntArray(2).also(target::getLocationInWindow)
            val keyboardBottomOnScreen = onScreen[1] - windowLoc[1] + target.rootView.height
            val spaceBelow = keyboardBottomOnScreen - (onScreen[1] + anchorHeight)
            val flipYoff = -(anchorHeight + popupHeight + gap)
            val yoff = if (spaceBelow >= popupHeight + gap) 0
                else if (target.rootView.height > 0) maxOf(flipYoff, -(anchorHeight + windowLoc[1]))
                else flipYoff
            overlay.showAsDropDown(target, 0, yoff)
        } }
    }
}
