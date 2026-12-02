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
        val voice = group("语音与输入", "Voice and input")
        link(voice, Page.CHANNELS, "语音与大模型", "Speech and language models",
            t("处理方式、语音识别与文字处理", "Pipeline, speech recognition and text processing"), SettingsGlyph.WAVE,
            keywords = "asr llm omni provider api 语音 识别 模型 提供商")
        link(voice, Page.LOCAL_MODELS, "本地语音模型", "Local speech models",
            t("Sherpa · 离线识别与下载管理", "Sherpa · Offline recognition and downloads"), SettingsGlyph.LEAF,
            color = 0xff169fae.toInt(), keywords = "sherpa sensevoice offline download 本地 离线 下载")
        link(voice, Page.TRANSLATION, "翻译", "Translation",
            t("默认输出语言与翻译模型", "Output language and translation model"), SettingsGlyph.TRANSLATE,
            color = 0xff2eb861.toInt(), keywords = "translate language target 翻译 语言")
        link(voice, Page.INPUT, "输入法与悬浮球", "Keyboard and floating overlay",
            t("键盘配置、系统权限与 Shizuku", "Keyboard setup, permissions and Shizuku"), SettingsGlyph.KEYBOARD,
            color = 0xff2eb861.toInt(), keywords = "keyboard ime pinyin haptic shizuku overlay permission 键盘 输入法 拼音 震动 悬浮球 权限")
        val general = group("通用", "General")
        link(general, Page.APPEARANCE, "界面外观", "Appearance",
            t("浅色、深色或跟随系统", "Light, dark or follow system"), SettingsGlyph.APPEARANCE, 0xff5757d6.toInt(),
            keywords = "theme dark light 主题 外观 深色 浅色")
        link(general, Page.PRIVACY, "历史与隐私", "History and privacy",
            t("保留期限与调试录音", "Retention and debug recordings"), SettingsGlyph.SHIELD, 0xff169fae.toInt(),
            keywords = "privacy data history retention 隐私 数据 历史 录音")
        link(group("帮助与关于", "Help and about"), Page.ABOUT, "关于 OpenLess", "About OpenLess",
            t("帮助、版本与开源许可", "Help, version and open-source license"), SettingsGlyph.INFO,
            keywords = "help license version faq 帮助 开源 许可 版本")
        link(group("高级", "Advanced"), Page.DIAGNOSTICS, "高级设置", "Advanced settings",
            t("配置摘要与状态检查", "Configuration summary and status checks"), SettingsGlyph.SLIDERS, 0xff5757d6.toInt(),
            keywords = "diagnostics advanced status 高级 诊断 状态")
        addView(empty, LayoutParams(-1, -2)); empty.visibility = GONE
        addView(MainUiViews.text(context, "OpenLess ${BuildConfig.VERSION_NAME}", 13f, theme.secondaryText).apply {
            gravity = android.view.Gravity.CENTER
        }, LayoutParams(-1, -2))
    }
    fun bindAccount(account: JSONObject?) {
        accountRow.bindValue(when {
            account == null -> t("状态暂不可用", "Status unavailable")
            account.optBoolean("signedIn") -> account.optString("login").ifBlank { t("已登录", "Signed in") }
            else -> t("未登录", "Signed out")
        })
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
