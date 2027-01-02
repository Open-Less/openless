package com.openless.app.mainui.screens

import android.content.Context
import android.view.View
import android.widget.LinearLayout
import com.openless.app.BuildConfig
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject

class NativeSettingsHomeState : androidx.lifecycle.ViewModel() {
    var query = ""
    var searchOpen = false
}

/** Stable L1 rows. Search filters existing Views; it never starts a provider or rebuilds the page. */
internal class NativeSettingsHomeView(context: Context, private val theme: MainUiTheme,
    private val open: (NativeSettingsRoute) -> Unit
) : LinearLayout(context) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private data class Item(val row: MainSettingsRow, val group: MainSettingsGroup, val terms: String)
    private val items = mutableListOf<Item>()
    private val groups = mutableListOf<MainSettingsGroup>()
    private val empty = MainUiViews.text(context, t("未找到匹配设置项", "No matching settings"), 17f, theme.secondaryText)
    private val accountRow: MainSettingsRow
    init {
        orientation = VERTICAL
        fun group(zh: String, en: String) = MainSettingsGroup(context, t(zh, en), theme).also {
            groups += it
            addView(it, LayoutParams(-1, -2).apply { bottomMargin = context.dp(MainUiSpace.SECTION) })
        }
        fun link(group: MainSettingsGroup, page: Page, zh: String, en: String, subtitle: String,
                 glyph: SettingsGlyph, color: Int = theme.accent, keywords: String = "", featured: Boolean = false): MainSettingsRow {
            val row = MainSettingsRow(context, t(zh, en), subtitle = subtitle, theme = theme,
                glyph = glyph, glyphColor = color, featured = featured,
                onClick = { open(NativeSettingsRoute(page, ancestors = emptyList())) })
            group.addRow(row)
            items += Item(row, group, "$zh $en ${t(zh, en)} $subtitle $keywords")
            return row
        }
        // High-frequency input, speech and polishing first, made prominent via
        // featured rendering; account next; system and appearance entries
        // grouped together; diagnostics/developer low-frequency entries last.
        // Remote pairing lives under Keyboard settings (IME experiments page:
        // LAN remote microphone pairing row), so only the keyboard row carries
        // remote/pairing keywords; account and permission rows must not.
        // (Group titles are not added to search terms: localized titles would
        // leak substrings into unrelated rows; item keywords cover searching.)
        val primary = group("常用输入与语音", "Keyboard, speech and polishing")
        link(primary, Page.KEYBOARD, "键盘设置", "Keyboard settings", t("输入方案、词库与按键反馈", "Input schemes, dictionaries and key feedback"), SettingsGlyph.SLIDERS,
            color = 0xffff9500.toInt(), keywords = "键盘设置 keyboard settings 输入习惯与键盘功能 键盘 词库 输入方案 拼音 五笔 双拼 模糊音 剪贴板 万象 clipboard phrases typing dictionary schemes layout feedback gestures height haptic sound popup glide handwriting toolbar candidate font floating split 打字习惯 按键反馈 外观与布局 高度 按键震动 按键声音 语音按钮位置 气泡 字号 拼音显示 上滑 长按 延迟 手势 手写 笔锋 工具栏 单手 悬浮 分体 全拼 自动学习 词库同步 公式 联系人 配对 远程 remote LAN 局域网 远程麦克风配对 扫码配对电脑 配对页 LAN远程麦克风 pairing microphone pairing remote microphone scan pairing code 实验 翻译 shuangpin wubi wanxiang fuzzy experimental translation microphone calculator contacts sync",
            featured = true)
        link(primary, Page.CHANNELS, "语音、润色与翻译", "Speech, polishing and translation",
            t("识别引擎、模型与采集权限；润色和翻译共用文本模型", "Recognition engine, models and microphone access; polishing and translation share a text model"), SettingsGlyph.WAVE,
            keywords = "语音设置 speech settings voice asr llm omni provider polishing 润色 翻译 翻译模型 文本模型 识别 模型 提供商 麦克风 microphone sherpa 语音", featured = true)
        accountRow = link(group("账户", "Account"), Page.ACCOUNT, "账户与云同步", "Account and cloud sync",
            t("GitHub 登录与加密同步状态", "GitHub sign-in and encrypted sync status"), SettingsGlyph.PERSON,
            keywords = "github account sync e2ee 登录 账户 加密 同步 设备 跨设备", featured = true)
        val device = group("系统与外观", "System and appearance")
        link(device, Page.INPUT, "检查系统权限", "Check system permissions",
            t("管理输入法、无障碍服务和后台运行权限。", "Manage the keyboard, accessibility and background permissions."), SettingsGlyph.SHIELD,
            keywords = "permissions microphone notification battery background accessibility keyboard external keyboard hardware devices 权限 麦克风 通知 电池 后台 无障碍 输入法 悬浮球 shizuku 外接键盘 设备")
        link(device, Page.APPEARANCE, "界面语言与外观", "Language and appearance",
            t("浅色、深色或跟随系统", "Light, dark or follow system"), SettingsGlyph.APPEARANCE, 0xff5757d6.toInt(),
            keywords = "theme dark light 主题 外观 深色 浅色 语言")
        val about = group("帮助与关于", "Help and about")
        link(about, Page.HELP, "帮助中心", "Help center", "", SettingsGlyph.INFO, 0xff30b0c7.toInt(), keywords = "help 帮助 文档")
        link(about, Page.RELEASE_NOTES, "版本说明", "Release notes", "", SettingsGlyph.INFO, 0xffff9500.toInt(), keywords = "version release 版本 更新日志")
        link(about, Page.PRIVACY, "隐私与数据", "Privacy and data", "", SettingsGlyph.SHIELD, 0xff34c759.toInt(), keywords = "privacy 隐私 数据")
        link(about, Page.LICENSE, "开源许可", "Open-source licenses", "", SettingsGlyph.SHIELD, 0xff8e8e93.toInt(), keywords = "license 开源 许可")
        val diagnostics = group("诊断与高级", "Diagnostics and advanced")
        link(diagnostics, Page.DEVELOPER, "开发者模式", "Developer mode", "", SettingsGlyph.SLIDERS, 0xff5856d6.toInt(),
            keywords = "developer advanced api model diagnostics 开发者 高级 诊断 模型 提供商 debug")
        addView(empty, LayoutParams(-1, -2)); empty.visibility = GONE
        addView(MainUiViews.text(context, "OpenLess ${BuildConfig.VERSION_NAME}", 13f, theme.secondaryText).apply {
            gravity = android.view.Gravity.CENTER
        }, LayoutParams(-1, -2))
    }
    private var account: JSONObject? = null
    private var sync: JSONObject? = null
    fun bindSync(status: JSONObject?) { sync = status; bindAccount(account) }
    fun bindAccount(account: JSONObject?) {
        this.account = account
        val identity = when {
            account == null -> t("状态暂不可用", "Status unavailable")
            account.optBoolean("signedIn") -> account.optString("login").ifBlank { t("已登录", "Signed in") }
            else -> t("未登录", "Signed out")
        }
        val syncLabel = when (sync?.optString("syncState")) {
            "ready" -> t("同步就绪", "Sync ready")
            "pending", "syncing" -> t("同步中", "Syncing")
            "unlock_required" -> t("同步已锁定", "Sync locked")
            "conflict", "failed", "outcome_unknown", "recovery_required" -> t("同步需处理", "Sync needs attention")
            "disabled" -> t("同步未开启", "Sync off")
            else -> ""
        }
        accountRow.bindValue(listOf(identity, syncLabel).filter { it.isNotEmpty() }.joinToString(" · "))
    }
    fun filter(query: String) {
        val tokens = query.trim().split(Regex("\\s+")).filter(String::isNotEmpty)
        items.forEach { item -> item.row.visibility = if (tokens.all { item.terms.contains(it, ignoreCase = true) }) VISIBLE else GONE }
        groups.forEach { group ->
            val visible = items.filter { it.group === group }.filter { it.row.visibility == VISIBLE }
            group.visibility = if (visible.isEmpty()) GONE else VISIBLE
            group.updateDividers()
        }
        empty.visibility = if (items.none { it.row.visibility == VISIBLE }) VISIBLE else GONE
    }
}
