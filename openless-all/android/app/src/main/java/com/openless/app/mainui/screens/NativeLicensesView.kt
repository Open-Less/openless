package com.openless.app.mainui.screens

import android.app.Activity
import android.widget.LinearLayout
import com.openless.app.mainui.components.*
import org.json.JSONObject

/** Offline Android runtime inventory, not the iOS acknowledgements or build/test toolchain. */
internal class NativeLicensesView(private val activity: Activity, private val theme: MainUiTheme) : LinearLayout(activity) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private var sheet: NativeSheetDialog? = null
    init {
        orientation = VERTICAL
        val catalog = activity.assets.open("android-licenses.json").bufferedReader().use { JSONObject(it.readText()) }
        check(catalog.getInt("schemaVersion") == 1)
        val entries = catalog.getJSONArray("entries")
        val notices = catalog.getJSONObject("notices")
        addView(MainUiViews.text(activity, t("按 Android 实际运行依赖整理。点击项目可离线查看许可、来源与声明；协议原文保持不变。", "Based on actual Android runtime dependencies. Tap a project for its offline license, source and notices; original license texts are unchanged."), 14f, theme.secondaryText), LayoutParams(-1, -2).apply { bottomMargin = activity.dp(20) })
        for ((section, title) in listOf(
            "app" to t("应用许可", "Application license"),
            "android" to t("Android 开源依赖", "Android open-source dependencies"),
            "native" to t("原生引擎与词库", "Native engines and dictionaries"),
            "rust" to t("Rust 核心与 JNI 依赖", "Rust core and JNI dependencies"),
            "sdk" to t("非开源 SDK 条款", "Proprietary SDK terms")
        )) {
            val group = MainSettingsGroup(activity, title, theme)
            addView(group, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
            if (section == "sdk") group.footer(t("Google Play services 与 ML Kit 并非开源项目，其使用受 Google 条款约束。", "Google Play services and ML Kit are not open-source projects; Google terms apply."))
            for (index in 0 until entries.length()) {
                val entry = entries.getJSONObject(index)
                if (entry.getString("section") != section) continue
                val name = entry.getString("name")
                val version = entry.getString("version")
                val license = entry.getString("license")
                group.addRow(MainSettingsRow(activity, name, license, version, theme = theme, onClick = {
                    val ids = entry.getJSONArray("notices")
                    val body = buildString {
                        append(name); if (version.isNotEmpty()) append(" · $version")
                        append("\n$license\n\n"); append(entry.getString("source"))
                        for (i in 0 until ids.length()) append("\n\n" + notices.getString(ids.getString(i)))
                        if (section == "sdk") append("\n\n" + t("此 SDK 不以开源协议授权。请参阅上述 Google 条款。", "This SDK is not licensed as open source. Refer to the Google terms above."))
                    }
                    val text = MainUiViews.text(activity, body, 14f, theme.text).apply { setTextIsSelectable(true) }
                    sheet?.dismiss()
                    sheet = NativeSheetDialog.Builder(activity, theme).setTitle(name).setView(text)
                        .setNegativeButton(t("关闭", "Close"), null).show()
                }))
            }
        }
    }
    override fun onDetachedFromWindow() { sheet?.dismiss(); sheet = null; super.onDetachedFromWindow() }
}
