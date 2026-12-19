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

/** Shares application translation targets read-only; no main-app settings are mutated. */
internal object ImeTranslationTargets {
    private const val ROW_DP = 40
    private const val MAX_VISIBLE_ROWS = 4
    private var menu: android.widget.PopupWindow? = null
    private var request = 0

    /** Dismiss the language overlay without touching the translation strip. */
    fun dismiss() {
        ++request
        menu?.let { if (it.isShowing) it.dismiss() }
        menu = null
    }

    private fun load(anchor: View): CompletableFuture<List<Pair<String,String>>> {
        val saved=anchor.context.getSharedPreferences("native-translation-page",0).getString("targets",null)
        return CompletableFuture.supplyAsync {
            val response=JSONObject(OpenLessNative.nativeInvoke("get_native_translation_config","{}"))
            check(response.optBoolean("ok"))
            val config=response.getJSONObject("value")
            val targets=if(saved!=null) JSONArray(saved) else JSONArray().put(config.getString("targetLanguage"))
            val catalog=config.getJSONArray("catalog")
            (0 until targets.length()).mapNotNull { i ->
                val name=targets.getString(i)
                (0 until catalog.length()).map { catalog.getJSONObject(it) }.firstOrNull {
                    it.getString("nativeName")==name || it.getString("code")==name
                }?.let { name to it.getString("code").substringBefore('-') }
            }.distinct()
        }
    }
    fun initialize(anchor: View, valid: () -> Boolean, select: (String) -> Unit) {
        load(anchor).whenComplete { targets,error -> anchor.post {
            if(error==null && valid()) targets.firstOrNull { it.second in listOf("zh","en","ja","ko") }?.let { select(it.second) }
        } }
    }
    fun show(anchor: View, valid: () -> Boolean, select: (String) -> Unit) {
        if (menu?.isShowing == true) { dismiss(); return }
        val token = ++request
        load(anchor).whenComplete { targets,error -> anchor.post {
            if(token != request || !valid()) return@post
            if(error!=null || targets.isNullOrEmpty()) {
                Toast.makeText(anchor.context,"请先在翻译设置中选择目标语言",Toast.LENGTH_SHORT).show()
                return@post
            }
            val context = anchor.context
            val target = anchor.findViewWithTag<View>("ime-tool-target-language") ?: anchor
            val rowHeight = context.dp(ROW_DP)
            val visibleRows = minOf(targets.size, MAX_VISIBLE_ROWS)
            val popupHeight = visibleRows * rowHeight + context.dp(12)
            val list = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                tag = "ime-tool-target-menu"
                setPadding(context.dp(8), context.dp(6), context.dp(8), context.dp(6))
                // Rounded white sheet lives on the scroll container below so
                // the corners stay put while the rows scroll underneath.
            }
            var popup: android.widget.PopupWindow? = null
            targets.forEach { item ->
                list.addView(TextView(context).apply {
                    // Row label in the IME's interface locale.
                    text = imeLocalizedLanguageName(context.resources, item.second)
                    textSize = 14f
                    gravity = Gravity.CENTER_VERTICAL or Gravity.START
                    isSingleLine = true
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    setTextColor(ImePalette.resolve(false).text)
                    setPadding(context.dp(10), 0, context.dp(10), 0)
                    setOnClickListener {
                        // Close the overlay only; the translation strip stays mounted.
                        popup?.dismiss()
                        val code = item.second
                        if (code in listOf("zh","en","ja","ko")) {
                            if (valid()) select(code)
                        } else Toast.makeText(context,"当前输入法翻译后端暂不支持此语言",Toast.LENGTH_SHORT).show()
                    }
                }, LinearLayout.LayoutParams(-1, rowHeight))
            }
            val scroll = ScrollView(context).apply {
                tag = "ime-tool-target-scroll"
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
            // Width hugs the widest row instead of a fixed column.
            list.measure(
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
            )
            val menuWidth = minOf(
                list.measuredWidth,
                context.resources.displayMetrics.widthPixels - context.dp(16),
            )
            // Non-focusable overlay: focusable popups steal focus from the IME
            // window and make it finish input, which destroys the translation strip.
            val overlay = android.widget.PopupWindow(scroll, menuWidth, popupHeight, false).apply {
                elevation = context.dp(8).toFloat()
                isOutsideTouchable = true
                setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            }
            popup = overlay
            overlay.setOnDismissListener { if (menu === overlay) menu = null }
            menu = overlay
            val anchorHeight = target.height.takeIf { it > 0 } ?: context.dp(38)
            val onScreen = IntArray(2).also(target::getLocationOnScreen)
            val gap = context.dp(4)
            // 选语言框限键盘内下移：以锚点窗口内底边为键盘下界（而非整屏高度），
            // 键盘下方空间不足时翻到锚点上方，始终不越出 IME 窗口。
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
