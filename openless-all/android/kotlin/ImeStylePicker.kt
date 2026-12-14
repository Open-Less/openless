package com.openless.app

import android.view.View
import android.widget.PopupMenu
import android.widget.Toast
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CompletableFuture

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
            val menu = PopupMenu(anchor.context, anchor)
            rows.forEachIndexed { index, row ->
                menu.menu.add(0, index, index, (if (row.optBoolean("active")) "✓ " else "") + row.getString("name"))
            }
            menu.setOnMenuItemClickListener { item ->
                if (valid()) selected(rows[item.itemId].getString("id"))
                true
            }
            menu.show()
        } }
    }
}
