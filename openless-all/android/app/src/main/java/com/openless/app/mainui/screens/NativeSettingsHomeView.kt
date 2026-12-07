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
            items += Item(row, group, "$zh $en $subtitle $keywords")
            return row
        }
        accountRow = link(group("账户", "Account"), Page.ACCOUNT, "账户与云同步", "Account and cloud sync",
            t("GitHub 登录与加密同步状态", "GitHub sign-in and encrypted sync status"), SettingsGlyph.PERSON,
            keywords = "github account sync e2ee 登录 账户 加密 同步", featured = true)
        val voice = group("输入与语音", "Input and speech")
        link(voice, Page.CHANNELS, "语音设置", "Speech settings",
            t("识别引擎、模型与采集权限", "Recognition engine, models and microphone access"), SettingsGlyph.WAVE,
            keywords = "asr llm omni provider api 语音 识别 模型 提供商")
        link(voice, Page.KEYBOARD, "键盘设置", "Keyboard settings", "", SettingsGlyph.SLIDERS,
            color = 0xffff9500.toInt(), keywords = "keyboard height haptic sound popup gesture glide ink handwriting toolbar candidate font floating split 键盘 高度 按键震动 按键声音 语音按钮位置 气泡 字号 拼音显示 上滑 长按 延迟 手势 手写 笔锋 工具栏 单手 悬浮 分体")
        link(voice, Page.TYPING, "打字设置", "Typing settings", "", SettingsGlyph.KEYBOARD,
            color = 0xff34c759.toInt(), keywords = "typing layout sync shuangpin wubi wanxiang fuzzy clipboard phrases contacts calculator LAN microphone experimental AI translation 打字 全拼 英文 自动学习 词库同步 双拼 小鹤 自然码 微软 搜狗 智能ABC 拼音加加 紫光 五笔 万象 模糊音 简繁 繁体 常用语 剪贴板 公式 计算器 联系人 远程麦克风 配对 实验 灰度 翻译")
        val general = group("通用", "General")
        link(general, Page.INSTALLATION, "添加 OpenLess 键盘", "Add OpenLess keyboard", "", SettingsGlyph.KEYBOARD,
            keywords = "installation enable 添加 安装 启用")
        link(general, Page.APPEARANCE, "界面语言与外观", "Language and appearance",
            t("浅色、深色或跟随系统", "Light, dark or follow system"), SettingsGlyph.APPEARANCE, 0xff5757d6.toInt(),
            keywords = "theme dark light 主题 外观 深色 浅色")
        val about = group("帮助与关于", "Help and about")
        link(about, Page.HELP, "帮助中心", "Help center", "", SettingsGlyph.INFO, 0xff30b0c7.toInt(), keywords = "help 帮助 文档")
        link(about, Page.RELEASE_NOTES, "版本说明", "Release notes", "", SettingsGlyph.INFO, 0xffff9500.toInt(), keywords = "version release 版本 更新日志")
        link(about, Page.PRIVACY, "隐私与数据", "Privacy and data", "", SettingsGlyph.SHIELD, 0xff34c759.toInt(), keywords = "privacy 隐私 数据")
        link(about, Page.LICENSE, "开源许可", "Open-source licenses", "", SettingsGlyph.SHIELD, 0xff8e8e93.toInt(), keywords = "license 开源 许可")
        link(about, Page.DEVELOPER, "开发者模式", "Developer mode", "", SettingsGlyph.SLIDERS, 0xff5856d6.toInt(),
            keywords = "developer advanced api model 开发者 高级 模型 提供商")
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
