package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.widget.LinearLayout
import com.openless.app.*
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONArray
import org.json.JSONObject

/** Main-App surface for the same preferences consumed by the IME. No editor writes or engine starts. */
internal class NativeImeSettingsView(private val activity: Activity, private val theme: MainUiTheme,
    private val page: Page, private val open: (Page) -> Unit = {}
) : LinearLayout(activity) {
    private val prefs = activity.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private var dialog: NativeSheetDialog? = null
    private fun config() = runCatching { JSONObject(prefs.getString("ime_actor_pro", "{}") ?: "{}") }.getOrElse { JSONObject() }
    private fun save(write: () -> Unit): Boolean = OpenLessMigrationState.settings(write).also {
        if (!it) NativeToast.show(activity, t("正在恢复配置，未更改设置", "Restore in progress; settings unchanged"), theme)
    }
    private fun pro(key: String, value: Any) = save {
        // Read at mutation time: a delayed picker must not overwrite other settings or phrase edits.
        val current = config().put(key, value)
        prefs.edit().putString("ime_actor_pro", current.toString()).apply()
    }
    private fun group(zh: String, en: String) = MainSettingsGroup(activity, t(zh, en), theme).also {
        addView(it, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
    }
    private fun row(group: MainSettingsGroup, title: String, value: String = "", action: (() -> Unit)? = null) =
        MainSettingsRow(activity, title, value, theme = theme, onClick = action).also(group::addRow)
    private fun show(builder: NativeSheetDialog.Builder) {
        dialog?.dismiss(); dialog = builder.create().also { it.show() }
    }
    override fun onDetachedFromWindow() { dialog?.dismiss(); dialog = null; super.onDetachedFromWindow() }
    private fun toggle(group: MainSettingsGroup, key: String, zh: String, en: String, default: Boolean = false,
        professional: Boolean = false, onSaved: (Boolean) -> Unit = {}) =
        NativeSwitch(activity, theme).apply {
            text = t(zh, en); tag = key
            // Keep NativeSwitch's reserved space for the thumb when a shortcut label wraps.
            setPaddingRelative(paddingStart, activity.dp(10), paddingEnd, activity.dp(10))
            fun read() = if (professional) config().optBoolean(key, default) else prefs.getBoolean(key, default)
            isChecked = read()
            var binding = false
            setOnCheckedChangeListener { _, value ->
                if (!binding) {
                    val accepted = if (professional) pro(key, value) else save { prefs.edit().putBoolean(key, value).apply() }
                    if (accepted) onSaved(value) else { binding = true; isChecked = read(); binding = false }
                }
            }
        }.also(group::addControl)
    private fun choice(group: MainSettingsGroup, title: String, values: List<String>, labels: List<String>, read: () -> String, write: (String) -> Boolean) {
        lateinit var control: MainSettingsRow
        fun label() = labels.getOrNull(values.indexOf(read())) ?: t("未识别；请选择", "Unknown; choose a value")
        control = row(group, title, label()) {
            show(NativeSheetDialog.Builder(activity, theme).asSettingsPicker().setTitle(title)
                .setSingleChoiceItems(labels.toTypedArray(), values.indexOf(read())) { d, index ->
                    if (write(values[index])) control.bindValue(label())
                    d.dismiss()
                }.setNegativeButton(t("取消", "Cancel"), null))
        }
    }
    private fun intChoice(group: MainSettingsGroup, key: String, zh: String, en: String, values: List<Int>, default: Int, labels: List<String> = values.map(Int::toString)) =
        choice(group, t(zh, en), values.map(Int::toString), labels, { prefs.getInt(key, default).toString() }) {
            save { prefs.edit().putInt(key, it.toInt()).apply() }
        }
    init {
        orientation = VERTICAL
        when (page) {
            Page.KEYBOARD, Page.TYPING -> directory()
            Page.IME_SCHEMES -> schemes()
            Page.IME_APPEARANCE -> appearance()
            Page.IME_FEEDBACK -> feedback()
            Page.IME_SMART -> smart()
            Page.IME_EXPERIMENTS -> experiments()
            Page.IME_FUZZY -> fuzzy()
            else -> Unit
        }
    }
    private fun directory() {
        val current = config()
        fun entry(target: Page, zh: String, en: String, summary: String) {
            row(group("", ""), t(zh, en), summary) { open(target) }
        }
        val scheme = current.optString("scheme", "full")
        val schemeLabel = mapOf("full" to "全拼", "flypy" to "小鹤双拼", "natural" to "自然码双拼", "microsoft" to "微软双拼", "sogou" to "搜狗双拼", "abc" to "智能 ABC", "pyjj" to "拼音加加", "ziguang" to "紫光双拼", "wubi86" to "五笔 86", "wubi98" to "五笔 98")
        entry(Page.IME_SCHEMES, "输入方案与词库", "Input schemes and dictionaries",
            t(schemeLabel[scheme] ?: "未知方案", scheme) + t(if (current.optBoolean("traditional")) " · 繁体" else " · 简体", if (current.optBoolean("traditional")) " · Traditional" else " · Simplified"))
        val hardware = if (ImeHardwarePreferences.enabled(prefs)) t("外接键盘已开启", "External keyboard on")
            else t("外接键盘已关闭", "External keyboard off")
        entry(Page.IME_APPEARANCE, "外观与布局", "Appearance and layout",
            (ImeKeyboardForm.entries.firstOrNull { it.name == prefs.getString("ime_keyboard_form", "Normal") } ?: ImeKeyboardForm.Normal).let { t(it.title, it.name) } + " · ${prefs.getInt("keyboard_height_dp", 300) / 3}% · $hardware")
        entry(Page.IME_FEEDBACK, "按键反馈与手势", "Key feedback and gestures",
            t(if (prefs.getBoolean("key_haptic_enabled", true)) "震动开启" else "震动关闭", if (prefs.getBoolean("key_haptic_enabled", true)) "Haptics on" else "Haptics off") + " · " + ImeLetterGestureMode.read(prefs).let { mode -> t(when(mode) {
                ImeLetterGestureMode.NormalTap -> "普通点按"
                ImeLetterGestureMode.Glide -> "滑行输入"
                ImeLetterGestureMode.OverlayHandwriting -> "叠加手写"
                ImeLetterGestureMode.SwipeCursor -> "滑动光标"
            }, mode.name) })

        modelCard()
    }
    private fun modelCard() {
        addView(WanxiangModelCard(activity, theme), LayoutParams(-1, -2).apply { bottomMargin = activity.dp(24) })
    }
    private fun appearance() {
        val feedback = group("显示与排版", "Display and typography")
        toggle(feedback, "ime_secondary_preview", "显示按键副字符", "Secondary key labels", com.openless.app.OpenLessAndroidPreferences.DEFAULT_SECONDARY_KEY_LABELS)
        toggle(feedback, "ime_number_row", "顶部独立数字行", "Dedicated number row")
        intChoice(feedback, "ime_candidate_size", "候选字号", "Candidate size", listOf(0, 1, 2), 1,
            listOf(t("小", "Small"), t("中", "Medium"), t("大", "Large")))
        intChoice(feedback,"keyboard_height_dp","键盘高度","Keyboard height",listOf(220,260,300,340,380,420),300)
        intChoice(feedback,"keyboard_raise_dp","底部抬高","Bottom offset",listOf(0,20,40,60,80,100,120),0)
        hardwareKeyboard()
        val form = group("键盘形态与字体", "Keyboard form and font")
        presentation(form)
        val key = ImeFloatingPolicy.OPACITY
        val title = t("悬浮键盘不透明度", "Floating keyboard opacity")
        fun readOpacity() = ImeFloatingPolicy.opacity(prefs.getInt(key, 100))
        val label = row(form, title, "${readOpacity()}%")
        form.addControl(android.widget.SeekBar(activity).apply {
            tag = key; contentDescription = title; min = 45; max = 100; progress = readOpacity()
            minimumHeight = activity.dp(48)
            setOnSeekBarChangeListener(object : android.widget.SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(bar: android.widget.SeekBar, value: Int, user: Boolean) {
                    if (user && !save { prefs.edit().putInt(key, value).apply() }) bar.progress = readOpacity()
                    label.bindValue("${bar.progress}%")
                }
                override fun onStartTrackingTouch(bar: android.widget.SeekBar) = Unit
                override fun onStopTrackingTouch(bar: android.widget.SeekBar) = Unit
            })
        })
    }
    private fun hardwareKeyboard() {
        val keyboard = group("外接键盘", "External keyboard")
        val shortcuts = mutableListOf<NativeSwitch>()
        fun update(enabled: Boolean) = shortcuts.forEach {
            it.isEnabled = enabled
            it.setTextColor(if (enabled) theme.text else theme.secondaryText)
        }
        val master = toggle(keyboard, ImeHardwarePreferences.ENABLED, "用 OpenLess 处理外接键盘输入",
            "Use OpenLess for external keyboard input", onSaved = ::update)
        with(ImeHardwarePreferences) {
            shortcuts += toggle(keyboard, SHIFT, "单按 Shift 切换中英文", "Tap Shift to switch Chinese / English")
            shortcuts += toggle(keyboard, CTRL_SPACE, "Ctrl + 空格切换中英文", "Ctrl + Space to switch Chinese / English")
            shortcuts += toggle(keyboard, VOICE, "语音快捷键（F4、Ctrl+Shift+V 或语音键）", "Voice shortcuts (F4, Ctrl+Shift+V or Voice key)")
            shortcuts += toggle(keyboard, NUMPAD, "数字小键盘选词", "Select candidates with the number pad")
        }
        update(master.isChecked)
        keyboard.footer(t("关闭后，按键交给系统和应用处理。下次开启时保留以上选择。",
            "When off, the system and apps handle key presses. Your shortcut choices are saved."))
    }
    private fun feedback() {
        val feedback = group("按键反馈", "Key feedback")
        toggle(feedback, "ime_key_popup", "按键气泡", "Key popups", true)
        toggle(feedback, "ime_key_sound", "按键提示音（遵循系统声音）", "Key sounds (respects system sound)")
        toggle(feedback, "key_haptic_enabled", "按键震动", "Key vibration", true)
        intChoice(feedback, "key_haptic_amplitude", "震动强度", "Vibration intensity", listOf(25, 55, 120, 255), 55,
            listOf(t("轻", "Light"), t("中", "Medium"), t("强", "Strong"), t("最大", "Maximum")))
        choice(feedback, t("震动时长（毫秒）", "Vibration duration (ms)"), listOf("6", "12", "20", "35", "50"), listOf("6", "12", "20", "35", "50"),
            { prefs.getLong("key_haptic_duration_ms", 12L).toString() }) { save { prefs.edit().putLong("key_haptic_duration_ms", it.toLong()).apply() } }
        val gestures = group("手势与触发", "Gestures and triggers")
        choice(gestures, t("字母区主手势（互斥）", "Primary letter gesture (exclusive)"), ImeLetterGestureMode.entries.filter { it != ImeLetterGestureMode.SwipeCursor }.map { it.name },
            listOf(t("普通点按（Key-Lock）", "Tap (Key-Lock)"), t("滑行输入", "Glide"), t("叠加手写", "Overlay handwriting")),
            { ImeLetterGestureMode.read(prefs).name }) { mode -> save {
                val editor = prefs.edit().putString("ime_letter_gesture_mode", mode)
                if (mode == ImeLetterGestureMode.OverlayHandwriting.name) editor.putString("ime_actor_pro", config().put("handwriting", true).toString())
                editor.apply()
            } }
        toggle(gestures, "ime_letter_cursor", "左右滑移光标（与点按 / 上滑 / 长按共存）", "Swipe sideways for cursor", true)
        toggle(gestures, "ime_swipe_symbols", "上滑输入数字 / 符号", "Swipe up for numbers / symbols", true)
        toggle(gestures, "ime_long_press_symbols", "长按横滑气泡选字", "Long-press and slide alternatives", true)
        intChoice(gestures, "ime_hold_delay", "长按延迟（毫秒）", "Long-press delay (ms)", listOf(250, 350, 500, 650, 800), 500)
        intChoice(gestures, "ime_swipe_delay", "上滑最短延迟（毫秒）", "Minimum swipe-up delay (ms)", listOf(0, 50, 100, 150, 200, 300), 0)
        intChoice(gestures, "ime_swipe_distance", "上滑触发位移（dp）", "Swipe-up distance (dp)", listOf(18, 26, 36, 48, 64), 26)
        gestures.footer(t("普通点按始终锁定按下键。左右光标、上滑符号、长按气泡独立开关，可同时开启；仅滑行与叠加手写替换点按手势。空格光标与退格手势独立。", "Tap locks the down key. Cursor, swipe-up and long-press switches coexist independently; only Glide and overlay ink replace tap gestures. Space-cursor and delete gestures remain independent."))
        ink()
    }
    private fun presentation(form: MainSettingsGroup) {
        choice(form, t("键盘形态", "Keyboard form"), ImeKeyboardForm.entries.map { it.name },
            listOf(t("普通", "Normal"), t("左单手", "Left-handed"), t("右单手", "Right-handed"), t("悬浮", "Floating"), t("拇指分体", "Split")),
            { prefs.getString("ime_keyboard_form", "Normal") ?: "Normal" }) { save { prefs.edit().putString("ime_keyboard_form", it).apply() } }
        choice(form, t("本地字体", "Local font"), ImeLocalFont.entries.map { it.name },
            listOf(t("系统默认", "System"), t("无衬线", "Sans"), t("衬线", "Serif"), t("等宽", "Mono")),
            { prefs.getString("ime_local_font", "System") ?: "System" }) { save { prefs.edit().putString("ime_local_font", it).apply() } }
        form.footer(t("形态与字体在事务键盘重新聚焦后应用；隐私或不可验证编辑器仍使用安全的普通键盘。", "Form and font apply when refocusing the transactional keyboard; private or unverifiable editors retain the safe normal keyboard."))
        row(form, t("自定义工具栏", "Customize toolbar"), t("显隐与顺序", "Visibility and order")) { toolbar() }
    }
    private fun ink() {
        val ink = group("手写笔迹", "Handwriting ink")
        toggle(ink, "handwriting", "启用本地汉字手写识别", "Offline Chinese handwriting", professional = true)
        toggle(ink, ImeInkOptions.STACK, "多字叠写", "Stack characters")
        toggle(ink, ImeInkOptions.HORIZONTAL, "横着连写", "Write left to right")
        toggle(ink, ImeInkOptions.PINYIN, "生僻字显示拼音", "Show Pinyin for rare characters")
        ink.footer(t("叠写时字间停顿 0.7 秒，横写时字间留出画板宽度的 10% 以上。最多 6 字，前字取首选。", "Pause 0.7 s between stacked characters or leave over 10% of the canvas width between horizontal characters. Up to six; earlier characters use the top match."))
        ink.footer(t("本地 9573 字形，无需联网。字形数据 Copyright © 1999 Arphic Technology Co., Ltd.，按 Arphic Public License 可自由再分发，不提供担保。", "9573 offline glyphs. Glyph data © 1999 Arphic Technology Co., Ltd., freely redistributable under the Arphic Public License; no warranty."))
        row(ink, t("手写字库许可与来源", "Handwriting data license and source"), "Arphic Public License · Make Me a Hanzi") {
            val license = activity.assets.open("handwriting/ARPHICPL.TXT").bufferedReader().use { it.readText() }
            show(NativeSheetDialog.Builder(activity, theme).setTitle(t("手写字库许可", "Handwriting data license"))
                .setMessage("https://github.com/skishore/makemeahanzi\nOpenLess Ink Templates: medians only, modified 2026-12-09.\n\n$license").setPositiveButton(t("关闭", "Close")) { _, _ -> })
        }
        toggle(ink, "ime_ink_dynamic", "动态笔锋（压感 / 速度）", "Dynamic ink (pressure / speed)", true)
        intChoice(ink, "ime_ink_width", "笔锋宽度（dp）", "Stroke width (dp)", listOf(1, 3, 5, 8), 3)
        intChoice(ink, "ime_ink_color", "笔锋颜色", "Stroke color", listOf(0xff2865ba.toInt(), 0xff252525.toInt(), 0xffa33b36.toInt()), 0xff2865ba.toInt(),
            listOf(t("蓝", "Blue"), t("黑", "Black"), t("红", "Red")))
        toggle(ink, "ime_ink_fade", "笔迹柔和淡化（保留识别笔画）", "Fade ink (retain recognition strokes)", true)
    }
    private fun experiments() {
        val experiments = group("事务输入实验", "Transactional IME experiments")
        toggle(experiments, "ime_actor_enabled", "实验灰度总开关（默认关闭）", "Experimental rollout master switch (off by default)")
        toggle(experiments, "ime_rank32_enabled", "Rank32 候选重排（重新聚焦生效）", "Rank32 reranking (refocus to apply)")
        choice(experiments, t("动态热区", "Dynamic hit regions"),
            listOf("OFF", "SHADOW", "GAP_ONLY", "BOUNDED"),
            listOf(t("关", "Off"), "Shadow", "Gap-only", "Bounded Voronoi"),
            { prefs.getString("ime_dynamic_hit_mode", "SHADOW") ?: "SHADOW" }) {
            save { prefs.edit().putString("ime_dynamic_hit_mode", it).apply() }
        }
        toggle(experiments, "ime_speech_draft", "语音实时草稿（一次最终润色）", "Streaming speech draft (one final polish)")
        toggle(experiments, "ime_actor_learning", "会话个性化（仅普通字段）", "Session personalization (normal fields only)")
        toggle(experiments, "ime_actor_calibration", "原文确认时校准触控", "Calibrate touch on raw confirmation")
        experiments.footer(t("要让原生全拼在重启后记住选词，请开启实验灰度总开关，并分别开启「会话个性化」和「Rank32 候选重排」，再重新聚焦普通输入框。",
            "To keep your full Pinyin choices after restart, turn on the experimental master switch, Session personalization and Rank32 reranking separately, then refocus a normal text field."))
        experiments.footer(t("下面专业方案、智能候选与手势仅在总开关开启并重新聚焦普通短文本框后生效。密码 / 隐私字段禁用；无法验证的编辑器保持旧路径。空格 / 候选 / 回车确认上屏，AI 结果不会自动写入。", "Professional schemes and smart gestures require the master switch and refocusing a normal short text field. Disabled in private/password fields; unverifiable editors retain the legacy path. Space/candidate/Enter confirms; AI results never insert automatically."))
        val remote = group("跨端连接", "Cross-device connection")
        row(remote, t("LAN 远程麦克风配对", "Pair LAN remote microphone"), t("扫码配对电脑，配对页确认后采集", "Scan computer pairing code; confirm before capture")) { launch(RemoteMicrophoneActivity::class.java) }
        clearData()
    }
    private fun editTerms(key: String, title: String) {
        val input = android.widget.EditText(activity).apply {
            hint = "shujuku 数据库\nyunjisuan 云计算"
            minLines = 4
            maxLines = 10
            setTextColor(theme.text)
            setText(prefs.getStringSet(key, emptySet()).orEmpty().sorted().joinToString("\n"))
        }
        show(NativeSheetDialog.Builder(activity, theme).setTitle(title)
            .setMessage(t("每行：小写全拼 空格 汉字。最多 500 条，保存替换当前列表，留空清除。", "One lowercase Pinyin code and Chinese term per line, separated by a space. Up to 500. Save replaces this list; empty clears it."))
            .setView(input).setNegativeButton(t("取消", "Cancel"), null)
            .setPositiveButton(t("保存到本机", "Save locally")) { _, _ ->
                val rows = runCatching { ImeLocalTerms.parse(input.text.toString()) }.getOrNull()
                if (rows == null) android.widget.Toast.makeText(activity, t("格式或数量有误，原词表未修改", "Invalid list; previous terms unchanged"), android.widget.Toast.LENGTH_LONG).show()
                else save { prefs.edit().putStringSet(key, rows).apply() }
            })
    }

    private fun schemes() {
        val layers = group("键盘语言模型", "Keyboard language models")
        toggle(layers, ImeModelLayers.LIGHT, "L2 轻量异步语言模型", "L2 Lightweight asynchronous language model", true)
        toggle(layers, ImeModelLayers.GENERATE, "L3 端侧生成模型", "L3 On-device generative model")
        layers.footer(t("L2 默认开启，预测下一词。L3 默认关闭，使用本机词预测连续生成两步，仅显示候选，不自动上屏。", "L2 predicts the next word (on by default). L3 generates two steps locally (off by default). Suggestions only; never auto-inserted."))
        val defaults = group("默认输入", "Default input")
        toggle(defaults, "traditional", "繁体输出（关：简体）", "Traditional output (off: simplified)", professional = true)
        toggle(defaults, "t9", "九宫格 T9", "T9", professional = true)
        row(defaults, t("模糊音 · 10 组", "Fuzzy Pinyin · 10 groups"), t("已开启", "Enabled") + " ${Integer.bitCount(config().optInt("fuzzy", 0) and 1023)} / 10") { open(Page.IME_FUZZY) }
        row(defaults, t("联系人本地词库管理", "Local contact dictionary"), t("授权导入 · 不上传", "Explicit import · local only")) { launch(ImeContactsActivity::class.java) }
        val english = group("英文输入", "English input")
        toggle(english, "english_suggestions_enabled", "英文单词提示", "English word suggestions", true)
        toggle(english, "ime_english_auto_capitalize", "英文句首自动大写", "Capitalize the first letter of English sentences")
        val schemes = group("输入方案与词库资产", "Input schemes and dictionary assets")
        choice(schemes, t("中文方案", "Chinese scheme"), listOf("full", "flypy", "natural", "microsoft", "sogou", "abc", "pyjj", "ziguang", "wubi86", "wubi98"),
            listOf(t("全拼", "Full Pinyin"), t("小鹤双拼", "Flypy"), t("自然码双拼", "Natural"), t("微软双拼", "Microsoft"), t("搜狗双拼", "Sogou"), t("智能 ABC 双拼", "ABC"), t("拼音加加双拼", "Pinyin Jiajia"), t("紫光双拼", "Ziguang"), t("五笔 86", "Wubi 86"), t("五笔 98", "Wubi 98")),
            { config().optString("scheme", "full") }) { pro("scheme", it) }
        val assets = runCatching { activity.assets.list("rime").orEmpty().toSet() }.getOrDefault(emptySet())
        fun asset(label: String, file: String) = row(schemes, label,
            if (file in assets) t("已随 APK 提供", "Bundled in APK") else t("未打包", "Not packaged"))
        asset(t("五笔 86 词库", "Wubi 86 dictionary"), "wubi86.dict.yaml")
        asset(t("五笔 98 词库", "Wubi 98 dictionary"), "wubi98.dict.yaml")
        schemes.footer(t("资产状态只表示 APK 是否携带，不表示已部署。五笔四码后须显式选择。", "Asset presence is not deployment readiness. Wubi requires explicit selection after four codes."))
        modelCard()
        val terms = group("专业词库与热词", "Specialized dictionaries and hot words")
        ImeLocalTerms.packs.forEach { toggle(terms, it.key, it.zh + "词库", it.en + " dictionary") }
        row(terms, t("导入本地词表", "Import local terms"), t("粘贴或编辑", "Paste or edit")) {
            editTerms(ImeLocalTerms.CUSTOM, t("导入本地词表", "Import local terms"))
        }
        row(terms, t("更新热词", "Update hot words"), t("本地热词表", "Local hot list")) {
            editTerms(ImeLocalTerms.HOT, t("更新热词", "Update hot words"))
        }
        terms.footer(t("勾选启用内置小词表，仅用于全拼候选。热词手动更新，不上传。", "Select built-in mini dictionaries for full Pinyin. Hot words are updated manually and stay local."))
        val public = group("基础拼音词库", "Base Pinyin dictionaries")
        toggle(public, "public_dictionary_updates", "每周更新公共词库（学习词留在本机）", "Weekly public dictionary updates (learning stays local)", true)
        toggle(public, "cloud_pinyin_enabled", "Google 云候选（发送当前拼音）", "Google cloud candidates (sends current Pinyin)")
        public.footer(t("云候选默认为关，密码和隐私输入禁用；不上传本机学习词。实验专业方案与基础 Rime 词库设置相互独立。", "Cloud candidates default off and are disabled in private/password fields; learned terms are not uploaded. Experimental professional schemes are independent of base Rime settings."))
    }
    private fun fuzzy() {
        val fuzzy = group("模糊音 · 10 组", "Fuzzy Pinyin · 10 groups")
        listOf("z / zh", "c / ch", "s / sh", "l / n", "f / h", "an / ang", "en / eng", "in / ing", "ian / iang", "uan / uang").forEachIndexed { bit, name ->
            fuzzy.addControl(NativeSwitch(activity, theme).apply {
                text = name; tag = "ime_fuzzy_$bit"; isChecked = config().optInt("fuzzy", 0) and (1 shl bit) != 0
                setPadding(activity.dp(16), activity.dp(10), activity.dp(16), activity.dp(10))
                var binding = false
                setOnCheckedChangeListener { _, enabled -> if (!binding) {
                    val mask = config().optInt("fuzzy", 0)
                    if (!pro("fuzzy", if (enabled) mask or (1 shl bit) else mask and (1 shl bit).inv())) {
                        binding = true; isChecked = !enabled; binding = false
                    }
                } }
            })
        }
        choice(fuzzy, t("模糊惩罚（越高越保守）", "Fuzzy penalty (higher is conservative)"), listOf("100", "400", "800", "1600", "3200", "5000"), listOf("100", "400", "800", "1600", "3200", "5000"),
            { config().optInt("penalty", 800).toString() }) { pro("penalty", it.toInt()) }
    }
    private fun smart() {
        val smart = group("候选与打字体验", "Candidates and typing")
        toggle(smart, "ime_double_space", "双击空格插入句号", "Double-space period")
        toggle(smart, "ime_shift_lock", "Shift 单击锁定大写", "Single-tap Shift locks capitals")
        toggle(smart, "ime_auto_space_letters", "中英自动空格", "Chinese/English auto-spacing")
        toggle(smart, "ime_auto_space_digits", "中数自动空格", "Chinese/digit auto-spacing")
        toggle(smart, "emoji", "Emoji 联想（不抢首位）", "Emoji suggestions (not first)", professional = true)
        toggle(smart, "templates", "rq 日期 / sj 时间模板", "rq date / sj time templates", professional = true)
        row(smart, t("公式计算器", "Formula calculator"), t("事务模式内置：如 12*(3+4)=，点击候选确认", "Built into transactional mode: 12*(3+4)=; tap result to confirm"))
        val clipboard = group("统一剪贴板推荐", "Unified clipboard suggestions")
        toggle(clipboard, "clipboard", "启用本机会话剪贴板历史", "Local session clipboard history", professional = true)
        toggle(clipboard, "clipboard_auto", "自动推荐已显式导入的历史", "Suggest explicitly imported history", professional = true)
        clipboard.footer(t("两项需同时开启。不会自动读取系统剪贴板；最多 20 条，非置顶 1 小时过期。隐私字段不推荐。", "Both switches are required. No automatic system clipboard reads; up to 20 entries, unpinned entries expire after 1 hour. No private-field suggestions."))
        val ai = group("AI 与翻译", "AI and translation")
        toggle(ai, "ai_panel", "统一 AI 面板（逐次确认发送）", "Unified AI panel (confirm each send)", professional = true)
        toggle(ai, "translation", "翻译输入（默认离线短语）", "Translation input (offline phrases by default)", professional = true)
        toggle(ai, "translation_cloud", "翻译使用已配置 LLM（发送源文）", "Translate via configured LLM (sends source)", professional = true)
        ai.footer(t("AI / 云翻译仅发送已确认选区或草稿，不发送字段全文；结果只预览，需再确认插入或替换。远程麦克风由独立配对页管理。", "AI/cloud translation sends confirmed selection or draft, not the full field. Results are previews requiring explicit insertion/replacement. Remote capture is managed by its pairing page."))
    }
    private fun clearData() {
        row(group("实验数据", "Experimental data"), t("清除实验学习、拒绝、校准与符号频率", "Clear learning, rejection, calibration and symbol frequency")) {
            show(NativeSheetDialog.Builder(activity, theme).asSettingsPicker().setTitle(t("清除实验数据？", "Clear experimental data?"))
                .setMessage(t("返回键盘后执行，不影响旧词库或个人词典。", "Clears on return to keyboard; legacy and personal dictionaries stay intact."))
                .setNegativeButton(t("取消", "Cancel"), null).setPositiveButton(t("确认清除", "Clear")) { _, _ ->
                    if (save { prefs.edit().putBoolean("ime_actor_clear_requested", true).apply() }) NativeToast.show(activity, t("已请求，返回键盘后清除", "Requested; clears on return to keyboard"), theme)
                })
        }
    }
    private fun toolbar() {
        val content = MainUiViews.column(activity)
        val labels = mapOf("system" to t("系统输入法", "System keyboard"), "kaomoji" to t("颜文字", "Kaomoji"),
            "settings" to t("键盘设置", "Keyboard settings"),
            "numbers" to t("数字", "Numbers"), "language" to t("中 / EN", "Chinese / English"))
        val order = ImeToolbarConfig.order(prefs).toMutableList()
        val visible = ImeToolbarConfig.visible(prefs).toMutableSet()
        fun render() {
            content.removeAllViews()
            content.addView(MainUiViews.text(activity, "${visible.size} / ${ImeToolbarConfig.MAX_VISIBLE}", 13f, theme.secondaryText))
            order.forEachIndexed { index, id ->
                val line = LinearLayout(activity).apply { gravity = android.view.Gravity.CENTER_VERTICAL }
                line.addView(object : android.view.View(activity) {
                    private val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply { color = theme.text }
                    override fun onDraw(canvas: android.graphics.Canvas) {
                        ImeIcons.toolbar(canvas, paint, id, width, height)
                    }
                }.apply { tag = "ime-toolbar-icon-$id" }, LayoutParams(activity.dp(36), activity.dp(36)))
                line.addView(NativeSwitch(activity, theme).apply {
                    text = labels[id] ?: ImeToolbarConfig.labels.getValue(id); isChecked = id in visible
                    isEnabled = isChecked || visible.size < ImeToolbarConfig.MAX_VISIBLE
                    alpha = if(isEnabled) 1f else .45f
                    setPadding(activity.dp(12), activity.dp(8), activity.dp(8), activity.dp(8))
                    setOnCheckedChangeListener { _, enabled ->
                        if (enabled) {
                            if (visible.size >= ImeToolbarConfig.MAX_VISIBLE) return@setOnCheckedChangeListener
                            visible.add(id)
                        } else visible.remove(id)
                        render()
                    }
                }, LayoutParams(0, -2, 1f))
                for ((delta, symbol) in listOf(-1 to "↑", 1 to "↓")) {
                    line.addView(MainUiViews.action(activity, symbol, theme, false) {
                        if (index + delta in order.indices) {
                            java.util.Collections.swap(order, index, index + delta)
                            render()
                        }
                    }.apply {
                        contentDescription = (labels[id] ?: ImeToolbarConfig.labels.getValue(id)) + if (delta < 0) t("上移", " move up") else t("下移", " move down")
                        isEnabled = index + delta in order.indices; minimumWidth = activity.dp(48); minWidth = minimumWidth
                    }, LayoutParams(activity.dp(48), -2))
                }
                content.addView(line)
            }
        }
        render()
        show(NativeSheetDialog.Builder(activity, theme).asSettingsForm().setTitle(t("自定义工具栏", "Customize toolbar"))
            .setView(content).setNegativeButton(t("取消", "Cancel"), null)
            .setPositiveButton(t("确认", "Confirm")) { _, _ ->
                save {
                    prefs.edit().putString("ime_toolbar_order", order.joinToString(","))
                        .putString("ime_toolbar_hidden", (order - visible).joinToString(",")).apply()
                }
            })
    }
    private fun launch(type: Class<*>) {
        runCatching { activity.startActivity(Intent(activity, type)) }.onFailure {
            NativeToast.show(activity, t("无法打开此页面", "Could not open page"), theme)
        }
    }
}
