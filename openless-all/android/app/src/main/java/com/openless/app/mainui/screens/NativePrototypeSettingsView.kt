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
    private fun group(title: String = "") = MainSettingsGroup(activity, title, theme, plain = true).also {
        addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(16) })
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
            Page.KEYBOARD -> keyboard()
            Page.TYPING -> typing()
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
    private fun keyboard() {
        val preview = group(t("键盘预览", "Keyboard preview"))
        val keys = MainUiViews.column(activity, 10).apply {
            background = rounded(theme.canvas, activity.dp(16f))
        }
        keys.addView(MainUiViews.text(activity, t("✦ 口语精简 ⌄", "✦ Concise ⌄") + "                 ◉", 14f, theme.text))
        val keyViews = mutableListOf<View>()
        val rows = listOf("q w e r t y u i o p", "a s d f g h j k l", "⇧ z x c v b n m ⌫", "123 ◎ 中 空格 换行")
        rows.forEachIndexed { index, letters ->
            val keyRow = LinearLayout(activity).apply {
                orientation = HORIZONTAL
                if (index == 1) setPadding(activity.dp(14), 0, activity.dp(14), 0)
            }
            letters.split(' ').forEach { letter ->
                val key = MainUiViews.text(activity, if (letter == "空格") t("空格", "space") else if (letter == "换行") t("换行", "return") else letter, if (index == 3) 13f else 18f, theme.text).apply {
                    gravity = Gravity.CENTER; background = rounded(if (letter == "换行") theme.accentSoft else theme.surface, activity.dp(9f))
                    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                }
                val weight = if (index != 3) { if (letter in listOf("⇧", "⌫")) 1.45f else 1f } else when (letter) { "空格" -> 4.45f; "换行" -> 2.2f; "123" -> 1.18f; else -> 1.05f }
                keyRow.addView(key, LayoutParams(0, activity.dp(34), weight).apply { marginEnd = activity.dp(4) })
                keyViews += key
            }
            keys.addView(keyRow, LayoutParams(-1, -2).apply { topMargin = activity.dp(5) })
        }
        preview.addControl(keys)
        val layout = group(t("布局与尺寸", "Layout and size"))
        layout.addControl(MainUiViews.text(activity, t("语音按钮位置", "Voice button position"), 16f, theme.text, true))
        layout.addControl(NativeSegmentedControl(activity, listOf(t("顶栏右侧", "Top right"), t("键盘右下角", "Bottom right")), theme) {}.apply { setControlsEnabled(false) })
        layout.footer(t("语音按钮位置在 Android 键盘中固定，暂不支持调整。", "Voice button position is fixed on Android."))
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
            keyViews.forEach { key -> key.layoutParams = key.layoutParams.apply { this.height = activity.dp(34 * percent / 100) } }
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
        val feedback = group(t("按键反馈", "Key feedback"))
        val levels = listOf(t("关", "Off"), t("轻", "Light"), t("中", "Medium"), t("强", "Strong"))
        val badge = MainUiViews.text(activity, "", 13f, theme.accent, true)
        val caption = LinearLayout(activity).apply { orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
        caption.addView(MainUiViews.text(activity, t("按键震动", "Key vibration"), 16f, theme.text, true), LayoutParams(0, -2, 1f)); caption.addView(badge)
        feedback.addControl(caption)
        val haptic = NativeSlider(activity, theme).apply {
            max = 3; snapSteps = 3; contentDescription = t("按键震动强度", "Key vibration intensity")
            progress = if (!prefs.getBoolean("key_haptic_enabled", true)) 0 else when (prefs.getInt("key_haptic_amplitude", 55)) { in 1..35 -> 1; in 36..85 -> 2; else -> 3 }
        }
        badge.text = levels[haptic.progress]
        fun saveHaptic() { save { prefs.edit().putBoolean("key_haptic_enabled", haptic.progress != 0).putInt("key_haptic_amplitude", listOf(1, 25, 55, 120)[haptic.progress]).apply() } }
        haptic.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(bar: SeekBar?, progress: Int, user: Boolean) { badge.text = levels[progress] }
            override fun onStartTrackingTouch(bar: SeekBar?) = Unit
            override fun onStopTrackingTouch(bar: SeekBar?) { saveHaptic() }
        })
        feedback.addControl(haptic)
        val ticks = LinearLayout(activity).apply { orientation = HORIZONTAL }
        levels.forEachIndexed { index, level -> ticks.addView(MainUiViews.action(activity, level, theme, false) { haptic.progress = index; saveHaptic() }.apply { textSize = 12f; minWidth = 0; minimumWidth = 0; background = null; setPadding(0, 0, 0, 0) }, LayoutParams(0, -2, 1f)) }
        feedback.addControl(ticks)
        toggle(feedback, t("按键声音", "Key sounds"), false)
        feedback.footer(t("当前 Android 键盘未接入按键声音，音量控件不会虚假启用。", "Key sounds are not implemented in this Android keyboard; volume controls are not falsely enabled."))
    }
    private fun typing() {
        val layout = group(t("默认布局", "Default layout"))
        layout.addControl(MainUiViews.text(activity, t("默认打字布局", "Default typing layout"), 16f, theme.text, true))
        layout.addControl(NativeSegmentedControl(activity, listOf(t("中文全拼", "Pinyin"), t("英文", "English")), theme) { index ->
            save { prefs.edit().putString("latin_input_mode", if (index == 0) "pinyin" else "english").apply() }
        }.apply { select(if (prefs.getString("latin_input_mode", "pinyin") == "english") 1 else 0, false) })
        val dictionary = group(t("词典与云同步", "Dictionary and cloud sync"))
        toggle(dictionary, t("自动学习词条", "Learn terms automatically"), false)
        dictionary.footer(t("Android 自动学习受独立隐私策略管理，此开关暂不支持修改。", "Automatic learning is governed by Android's separate privacy policy and is not editable here."))
        row(dictionary, t("同步本机与云端词库", "Sync local and cloud dictionaries"), t("当前宿主未开放", "Unavailable on this host"), ::unsupported)
        row(dictionary, t("管理个人词典", "Manage personal dictionary"), tap = vocabulary)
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
