package com.openless.app.mainui.screens

import android.app.Activity
import android.content.DialogInterface
import android.text.InputType
import android.widget.EditText
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Advanced text processing controls use the same revisioned Core preferences as dictation. */
internal class NativePolishSettingsView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, private val theme: MainUiTheme) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val group = MainSettingsGroup(activity, t("文字处理高级设置", "Advanced text processing"), theme, plain = true)
    private var snapshot: NativeSettingsSnapshot? = null
    private var closed = false
    private var busy = false
    private var dialog: NativeSheetDialog? = null
    val hasModal get() = dialog?.isShowing == true
    init {
        orientation = VERTICAL
        addView(group, LayoutParams(-1, -2))
        reload()
    }
    private fun reload() {
        group.clearRows()
        if ("get_settings_snapshot" !in caps.commands) return
        gateway.invoke(scope, "get_settings_snapshot", decode = NativeScreenData::settingsSnapshot) { reply ->
            if (!closed) reply.fold({ snapshot = it; render() }, {
                group.addRow(MainSettingsRow(activity, t("无法读取，请重试", "Could not load; retry"), theme = theme,
                    onClick = { if (!busy) reload() }))
            })
        }
    }
    private fun render() {
        group.clearRows()
        val prefs = snapshot?.preferences ?: return
        val editable = "update_setting_fields" in caps.commands && !busy
        fun number(title: String, value: Int, key: String, max: Int) {
            group.addRow(MainSettingsRow(activity, title, value.toString(), theme = theme, plain = true, onClick = {
                if (editable && !closed && !hasModal) editNumber(title, value, key, max)
            }))
        }
        number(t("短文本跳过润色阈值（字，0 为关闭）", "Skip polish threshold (characters; 0 disables)"), prefs.polishSkipMaxChars, "/polishSkipMaxChars", 50)
        number(t("润色上下文窗口（分钟，0 为关闭）", "Polish context window (minutes; 0 disables)"), prefs.polishContextWindowMinutes, "/polishContextWindowMinutes", 60)
        val strategy = NativeSwitch(activity, theme).apply {
            text = t("启用润色策略", "Enable polish strategy")
            isChecked = prefs.polishStrategyEnabled; isEnabled = editable
            setPadding(activity.dp(16), activity.dp(12), activity.dp(16), activity.dp(12))
            setOnCheckedChangeListener { _, enabled -> if (!busy && !closed) write("/polishStrategyEnabled", enabled) }
        }
        group.addControl(strategy)
        group.footer(t("高级控制在下一次处理时生效；润色策略使用已保存的策略脚本。", "Advanced controls apply to the next request; polish strategy uses the saved strategy script."))
    }
    private fun editNumber(title: String, current: Int, key: String, max: Int) {
        val input = EditText(activity).apply {
            inputType = InputType.TYPE_CLASS_NUMBER
            setText(current.toString()); selectAll()
            setPadding(activity.dp(20), activity.dp(12), activity.dp(20), activity.dp(12))
        }
        val owner = NativeSheetDialog.Builder(activity, theme).asSettingsForm()
            .setTitle(title).setView(input).setNegativeButton(t("取消", "Cancel"), null)
            .setPositiveButton(t("保存", "Save"), null).create()
        dialog = owner
        owner.setOnDismissListener { if (dialog === owner) dialog = null }
        owner.show()
        owner.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            val value = input.text.toString().toIntOrNull()
            if (value == null || value !in 0..max) input.error = "0–$max"
            else { owner.dismiss(); write(key, value) }
        }
    }
    private fun write(key: String, value: Any) {
        val before = snapshot ?: return
        busy = true; render()
        gateway.invoke(scope, "update_setting_fields", JSONObject().put("expectedRevision", before.revision)
            .put("edits", JSONObject().put(key, value)), NativeScreenData::settingsSnapshot) { reply ->
            if (!closed) {
                busy = false
                val saved = reply.getOrNull()
                val actual = saved?.preferences?.let { when (key) {
                    "/polishSkipMaxChars" -> it.polishSkipMaxChars
                    "/polishContextWindowMinutes" -> it.polishContextWindowMinutes
                    else -> it.polishStrategyEnabled
                } }
                if (saved != null && saved.revision > before.revision && actual == value) { snapshot = saved; render() }
                else {
                    NativeToast.show(activity, t("保存未确认，请核对状态", "Save not confirmed; check status"), theme)
                    reload()
                }
            }
        }
    }
    fun close() { closed = true; dialog?.dismiss(); dialog = null; scope.close() }
}
