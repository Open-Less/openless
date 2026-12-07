package com.openless.app.mainui.screens

import android.app.Activity
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject

/** Core preferences are the only source of truth; each recording freezes its own DSP config. */
internal class NativeAudioEnhancementView(activity: Activity, private val gateway: NativeUiGateway,
    private val theme: MainUiTheme) : LinearLayout(activity) {
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private var snapshot: JSONObject? = null
    private var closed = false
    var busy = false; private set
    private var uncertain = false
    private val controls = mutableListOf<NativeSwitch>()
    private val status = MainUiViews.text(activity, "", 13f, theme.secondaryText)
    private val group = MainSettingsGroup(activity, "", theme)
    init {
        orientation = VERTICAL
        addView(group, LayoutParams(-1, -2))
        group.footer(t("下一次录音生效。降噪使用 RNNoise；音量均衡使用 AGC；去混响使用轻量梳状滤波，不是需要扬声器参考信号的声学回声消除。", "Applies to the next recording. Uses RNNoise, AGC and lightweight comb-filter dereverb, not acoustic echo cancellation requiring a speaker reference."))
        addView(status)
        read()
    }
    private fun read() {
        gateway.invoke(scope, "get_settings_snapshot", decode = { it as JSONObject }) { result ->
            if (!closed) result.fold({ snapshot = it; render() }, {
                status.text = t("无法读取增强设置，请重新进入", "Could not read enhancement settings. Reopen to retry.")
            })
        }
    }
    private fun render() {
        group.clearRows(); controls.clear()
        val prefs = requireNotNull(snapshot).getJSONObject("preferences")
        val dsp = prefs.getJSONObject("audioDsp")
        fun toggle(title: String, checked: Boolean, key: String, value: (Boolean) -> Any) {
            val control = NativeSwitch(context, theme).apply {
                text = title; isChecked = checked
                setPadding(context.dp(16), context.dp(12), context.dp(16), context.dp(12))
                setOnCheckedChangeListener { _, enabled ->
                    if (!busy && !closed && !uncertain) write(JSONObject().put(key, value(enabled)))
                }
            }
            controls += control; group.addControl(control)
        }
        toggle(t("语音增强", "Voice enhancement"), prefs.getBoolean("audioEnhancementEnabled"), "/audioEnhancementEnabled") { it }
        toggle(t("背景降噪", "Background noise reduction"), dsp.getString("noiseReduction") != "off", "/audioDsp/noiseReduction") { if (it) "rnnoise" else "off" }
        toggle(t("音量均衡", "Volume leveling"), dsp.getBoolean("agcEnabled"), "/audioDsp/agcEnabled") { it }
        toggle(t("去回声/去混响", "Echo / reverb reduction"), dsp.getInt("dereverbLevel") > 0, "/audioDsp/dereverbLevel") { if (it) 35 else 0 }
        group.addRow(MainSettingsRow(context, t("恢复默认", "Restore defaults"), theme = theme, plain = true, onClick = {
            if (!busy && !closed && !uncertain) write(JSONObject().put("/audioEnhancementEnabled", false)
                .put("/audioDsp/noiseReduction", "rnnoise").put("/audioDsp/agcEnabled", true).put("/audioDsp/dereverbLevel", 0))
        }))
        status.text = ""
    }
    private fun write(edits: JSONObject) {
        val before = requireNotNull(snapshot)
        busy = true; controls.forEach { it.isEnabled = false }
        gateway.invoke(scope, "update_setting_fields", JSONObject().put("expectedRevision", before.getLong("revision")).put("edits", edits), { it as JSONObject }) { result ->
            if (!closed) {
                busy = false
                val saved = result.getOrNull()
                if (saved != null && saved.getLong("revision") > before.getLong("revision") && edits.keys().asSequence().all { key ->
                    val path = key.removePrefix("/").split('/')
                    val preferences = saved.getJSONObject("preferences")
                    val actual = if (path.size == 2) preferences.getJSONObject(path[0]).opt(path[1]) else preferences.opt(path[0])
                    actual == edits.get(key)
                }) {
                    snapshot = saved; render()
                } else {
                    // A lost receipt is ambiguous: restore the displayed preimage but never replay a write.
                    uncertain = true
                    render(); controls.forEach { it.isEnabled = false }
                    status.text = t("保存未确认，请重新进入核对，不会自动重试", "Save not confirmed. Reopen to check; no automatic retry.")
                }
            }
        }
    }
    fun close() { closed = true; scope.close() }
    override fun onDetachedFromWindow() { close(); super.onDetachedFromWindow() }
}
