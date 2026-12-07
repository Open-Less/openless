package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.SeekBar
import com.openless.app.OpenLessMigrationState
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page

/** The prototype's non-modal settings pages. No invented nested dialogs or simulated backend success. */
internal class NativePrototypeSettingsView(private val activity: Activity, private val theme: MainUiTheme,
    page: Page, private val open: (Page) -> Unit, private val vocabulary: () -> Unit
) : LinearLayout(activity) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val prefs = activity.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private fun group(title: String = "") = MainSettingsGroup(activity, title, theme).also {
        addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
    }
    private fun row(group: MainSettingsGroup, title: String, value: String = "", tap: (() -> Unit)? = null) =
        MainSettingsRow(activity, title, value, theme = theme, plain = true, onClick = tap).also(group::addRow)
    private fun unsupported() { NativeToast.show(activity, t("当前 Android 宿主尚未开放此操作，未更改设置", "This Android host does not support this operation. Settings unchanged."), theme) }
    private fun save(write: () -> Unit): Boolean = OpenLessMigrationState.settings(write).also {
        if (!it) NativeToast.show(activity, t("正在恢复配置，请稍后重试", "Configuration restore in progress; retry shortly"), theme)
    }
    private fun toggle(group: MainSettingsGroup, title: String, checked: Boolean, supported: Boolean = false, change: (Boolean) -> Unit = {}) {
        group.addControl(NativeSwitch(activity, theme).apply {
            text = title; isChecked = checked; isEnabled = supported
            setPadding(activity.dp(16), activity.dp(10), activity.dp(16), activity.dp(10))
            if (supported) setOnCheckedChangeListener { _, value -> change(value) }
        })
    }
    init {
        orientation = VERTICAL
        when (page) {
            Page.AUDIO_ENHANCEMENT -> {
                val audio = group()
                toggle(audio, t("语音增强", "Voice enhancement"), false)
                toggle(audio, t("背景降噪", "Background noise reduction"), false)
                row(audio, t("音量均衡", "Volume leveling"), t("未开放", "Unavailable"))
                row(audio, t("去混响", "Dereverb"), t("未开放", "Unavailable"))
                audio.footer(t("原型中的处理开关在当前 Android 宿主尚无配置接口；未模拟保存或改变实际音频处理。", "Audio processing controls have no configuration API on this host. No simulated saves or audio changes."))
                row(group(), t("恢复默认", "Restore defaults"), tap = ::unsupported)
            }
            Page.KEYBOARD, Page.TYPING -> addView(NativeImeSettingsView(activity, theme, page, open))
            Page.IME_APPEARANCE -> {
                keyboardPreview()
                addView(NativeImeSettingsView(activity, theme, page, open))
            }
            Page.IME_SCHEMES -> {
                addView(NativeImeSettingsView(activity, theme, page, open))
                row(group(), t("管理个人词典", "Manage personal dictionary"), tap = vocabulary)
            }
            Page.IME_FEEDBACK, Page.IME_SMART, Page.IME_EXPERIMENTS, Page.IME_FUZZY ->
                addView(NativeImeSettingsView(activity, theme, page, open))
            Page.INSTALLATION -> installation()
            Page.PRIVACY -> {
                val privacy = group()
                row(privacy, t("仅主动录音时采集", "Capture only when recording is started"))
                row(privacy, t("不主动读取剪贴板", "No unsolicited clipboard reads"))
                row(privacy, t("不上传日常打字内容", "Daily typing is not uploaded"))
            }
            Page.HELP -> listOf(
                t("开启键盘", "Enable keyboard") to t("在 Android 系统设置中启用 OpenLess 并切换输入法。", "Enable OpenLess and select it in Android keyboard settings."),
                t("风格与翻译", "Styles and translation") to t("在风格页切换润色或目标语言。", "Change polishing styles or target languages on the Styles page."),
                t("历史与词典", "History and dictionary") to t("自动保留转写记录与常用词条。", "Keep transcription records and frequently used terms.")
            ).forEach { (title, body) ->
                addView(MainUiViews.card(activity, theme).apply {
                    addView(MainUiViews.text(activity, title, 16f, theme.text, true))
                    addView(MainUiViews.text(activity, body, 15f, theme.secondaryText))
                }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(14) })
            }
            Page.RELEASE_NOTES -> {
                val release = group("OpenLess · ${com.openless.app.BuildConfig.VERSION_NAME}")
                row(release, t("离线语音与全拼键盘", "Offline speech and Pinyin keyboard"))
                row(release, t("风格润色与实时翻译", "Style polishing and live translation"))
                row(release, t("个人词典与加密同步", "Personal dictionary and encrypted sync"))
            }
            Page.LICENSE -> {
                val thanks = group(t("特别鸣谢", "Acknowledgements"))
                row(thanks, "Dictus iOS", "MIT"); row(thanks, "ios-keyboard-dictation", "MIT")
                val libs = group(t("第三方组件", "Third-party components"))
                listOf("sherpa-onnx", "onnxruntime", "librime", "rime-ice", "SymSpell", "pinyin-simp", "marisa-trie", "yaml-cpp", "leveldb", "opencc", "rapidjson").forEach { row(libs, it) }
                libs.footer(t("应用采用 AGPL-3.0-only。组件许可随应用资源提供；原型中的组件行没有点击处理器。", "The app is AGPL-3.0-only. Component licenses ship with resources; prototype component rows have no click handler."))
            }
            else -> Unit
        }
    }
    private fun keyboardPreview() {
        val preview = group(t("键盘预览", "Keyboard preview"))
        val keys = com.openless.app.ImeKeyboardPreview(activity,
            com.openless.app.ImePalette.resolve(theme.text == MainUiTheme.dark().text), t("中", "en") == "en")
        val previewFrame = android.widget.FrameLayout(activity)
        previewFrame.addView(keys, android.widget.FrameLayout.LayoutParams(-1, activity.dp(prefs.getInt("keyboard_height_dp", 300))))
        preview.addControl(previewFrame)
        val layout = group(t("布局与尺寸", "Layout and size"))
        val height = MainUiViews.text(activity, "", 15f, theme.secondaryText)
        val reset = MainUiViews.action(activity, t("重置", "Reset"), theme, false) {}
        val bar = NativeSlider(activity, theme).apply {
            max = 6; progress = ((prefs.getInt("keyboard_height_dp", 300) / 3 - 90) / 5).coerceIn(0, 6)
            contentDescription = t("键盘高度", "Keyboard height")
        }
        fun bind() {
            val percent = 90 + bar.progress * 5
            height.text = t("键盘高度", "Keyboard height") + "   $percent%"
            reset.visibility = if (percent == 100) View.GONE else View.VISIBLE
            keys.layoutParams = keys.layoutParams.apply { this.height = activity.dp(percent * 3) }
        }
        bar.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(b: SeekBar?, p: Int, user: Boolean) { bind() }
            override fun onStartTrackingTouch(b: SeekBar?) = Unit
            override fun onStopTrackingTouch(b: SeekBar?) { save { prefs.edit().putInt("keyboard_height_dp", (90 + bar.progress * 5) * 3).apply() } }
        })
        reset.setOnClickListener { if (save { prefs.edit().putInt("keyboard_height_dp", 300).apply() }) { bar.progress = 2; bind() } }
        layout.addControl(height); layout.addControl(reset); layout.addControl(bar)
        layout.addControl(MainUiViews.text(activity, "90%                         100%                         120%", 12f, theme.secondaryText))
        bind()
    }
    private fun installation() {
        addView(MainUiViews.text(activity, t("启用 OpenLess 键盘", "Enable OpenLess keyboard"), 24f, theme.text, true).apply { gravity = Gravity.CENTER }, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
        val steps = group()
        val enabled = Settings.Secure.getString(activity.contentResolver, Settings.Secure.ENABLED_INPUT_METHODS).orEmpty().contains(activity.packageName)
        val selected = Settings.Secure.getString(activity.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD).orEmpty().contains(activity.packageName)
        row(steps, t("1. 添加键盘", "1. Add keyboard"), if (enabled) t("已添加", "Added") else t("待添加", "Not added"))
        row(steps, t("2. 切换至 OpenLess", "2. Switch to OpenLess"), if (selected) t("已切换", "Selected") else t("待切换", "Not selected"))
        // Android has no iOS 'Allow Full Access' permission. Never fabricate a granted permission.
        addView(MainUiViews.action(activity, t("打开系统设置", "Open system settings"), theme, true) {
            runCatching { activity.startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }.onFailure { unsupported() }
        }, LayoutParams(-1, -2))
        row(group(t("Android 系统与权限", "Android system and permissions")), t("输入法与悬浮球", "Keyboard and floating overlay"), tap = { open(Page.INPUT) })
    }
}
