package com.openless.app

import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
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
    private fun invoke(command: String, args: JSONObject = JSONObject()): Any {
        val envelope = JSONObject(OpenLessNative.nativeInvoke(command, args.toString()))
        check(envelope.optBoolean("ok")) { "风格服务不可用" }
        return envelope.get("value")
    }

    fun show(anchor: View, valid: () -> Boolean, changed: () -> Unit) {
        choose(anchor.findViewWithTag<View>("ime-tool-styles") ?: anchor, valid) { id ->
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
        enabledStyles().whenComplete { rows, error -> anchor.post {
            if (!valid() || !anchor.isAttachedToWindow) return@post
            if (error != null || rows.isNullOrEmpty()) {
                Toast.makeText(anchor.context, "暂无可用风格包，请先在设置中配置", Toast.LENGTH_SHORT).show()
                return@post
            }
            // PopupMenu uses large platform rows and can cover the IME.  Keep the
            // chooser inside the IME surface with compact, deterministic rows.
            val list = LinearLayout(anchor.context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(anchor.context.dp(8), anchor.context.dp(6), anchor.context.dp(8), anchor.context.dp(6))
                background = GradientDrawable().apply { setColor((anchor.context as? android.content.Context)?.let { ImePalette.resolve(false).surface } ?: 0xff202124.toInt()); cornerRadius = anchor.context.dp(12).toFloat() }
            }
            rows.forEach { row ->
                list.addView(TextView(anchor.context).apply {
                    text = (if (row.optBoolean("active")) "✓  " else "     ") + row.getString("name")
                    textSize = 14f; gravity = Gravity.CENTER_VERTICAL
                    setTextColor(ImePalette.resolve(false).text); setPadding(anchor.context.dp(10), 0, anchor.context.dp(10), 0)
                    setOnClickListener { if (valid()) { selected(row.getString("id")) } }
                }, LinearLayout.LayoutParams(-1, anchor.context.dp(40)))
            }
            val popup = android.widget.PopupWindow(list, anchor.context.dp(220), android.view.ViewGroup.LayoutParams.WRAP_CONTENT, true).apply { elevation = anchor.context.dp(8).toFloat(); isOutsideTouchable = true }
            popup.showAsDropDown(anchor.findViewWithTag<View>("ime-tool-styles") ?: anchor, 0, -anchor.height)
            list.setOnClickListener { popup.dismiss() }
        } }
    }
}
