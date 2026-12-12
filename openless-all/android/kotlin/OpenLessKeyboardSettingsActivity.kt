package com.openless.app

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.graphics.Color
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject

/** Native settings window for keyboard-only preferences. */
class OpenLessKeyboardSettingsActivity : Activity() {
    private val prefs by lazy { getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE) }

    private val englishUi by lazy {
        val locale = prefs.getString("locale", null) ?: resources.configuration.locales[0].toLanguageTag()
        !locale.startsWith("zh", ignoreCase = true)
    }

    private fun ui(zh: String, en: String) = if (englishUi) en else zh
    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    private val isDarkTheme: Boolean
        get() = when (prefs.getString("theme_mode", null)) {
            "light" -> false
            "dark" -> true
            else -> (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) != Configuration.UI_MODE_NIGHT_NO
        }

    private fun tone(dark: Int, light: Int): Int = if (isDarkTheme) dark else light

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Native L2/L3 settings are always available. Keep explicit IME maintenance
        // for import/export/redeployment, not a fallback to another host.
        if (!intent.getBooleanExtra("legacy_keyboard_maintenance", false)) {
            startActivity(android.content.Intent(this, NativeKeyboardSettingsActivity::class.java))
            finish()
            return
        }
        val exportKeys = savedInstanceState?.getStringArrayList(STATE_EXPORT_SECTIONS).orEmpty()
        pendingExport = KeyboardDataFile.Section.entries.filter { it.key in exportKeys }.toSet()
        WindowCompat.setDecorFitsSystemWindows(window, false)
        setContentView(buildContent())
        WindowCompat.getInsetsController(window, window.decorView)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putStringArrayList(STATE_EXPORT_SECTIONS, ArrayList(pendingExport.map { it.key }))
        super.onSaveInstanceState(outState)
    }

    private fun saveMigrationSetting(write: () -> Unit) {
        if (!OpenLessMigrationState.settings(write)) {
            OpenLessNativeNotice.show(this, ui("正在恢复配置，请稍后重试", "Configuration restore is in progress; try again shortly"), Toast.LENGTH_SHORT, isDarkTheme)
            setContentView(buildContent())
        }
    }

    private fun buildContent(): View {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(tone(Color.rgb(30, 30, 30), Color.rgb(245, 245, 247)))
        }
        val header = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(8), dp(16), dp(8))
        }
        header.addView(
            TextView(this).apply {
                text = "←"
                textSize = 22f
                setTextColor(tone(Color.WHITE, Color.rgb(30, 30, 34)))
                gravity = Gravity.CENTER
                setPadding(dp(16), dp(8), dp(16), dp(8))
                isClickable = true
                setOnClickListener { finish() }
            },
        )
        header.addView(
            TextView(this).apply {
                text = ui("键盘设置", "Keyboard settings")
                textSize = 18f
                setTypeface(typeface, android.graphics.Typeface.BOLD)
                setTextColor(tone(Color.WHITE, Color.rgb(30, 30, 34)))
            },
        )
        root.addView(header, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))

        val scroll = ScrollView(this)
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(12), dp(20), dp(20))
        }
        scroll.addView(content, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        root.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        content.addView(sectionLabel(ui("键盘外观", "Keyboard appearance")))
        val sizeSummary = TextView(this).apply {
            text = keyboardSizeSummary()
            textSize = 14f
            setTextColor(tone(Color.rgb(150, 150, 150), Color.rgb(110, 110, 115)))
        }
        val sizeRow = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(6), 0, dp(6))
            isClickable = true
            setOnClickListener { showKeyboardSizeDialog { sizeSummary.text = keyboardSizeSummary() } }
        }
        sizeRow.addView(
            TextView(this).apply {
                text = ui("键盘高度", "Keyboard height")
                textSize = 15f
                setTextColor(tone(Color.rgb(220, 220, 220), Color.rgb(40, 40, 44)))
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        sizeRow.addView(sizeSummary)
        sizeRow.addView(
            TextView(this).apply {
                text = "›"
                textSize = 18f
                setTextColor(tone(Color.rgb(150, 150, 150), Color.rgb(110, 110, 115)))
                setPadding(dp(8), 0, 0, 0)
            },
        )
        content.addView(
            sizeRow,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = dp(14)
            },
        )

        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val systemBars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
            val imeBottom = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
            view.setPadding(systemBars.left, systemBars.top, systemBars.right, maxOf(systemBars.bottom, imeBottom))
            if (imeBottom > 0) {
                val focused = view.findFocus()
                if (focused != null) {
                    scroll.post {
                        val rect = android.graphics.Rect()
                        focused.getDrawingRect(rect)
                        content.offsetDescendantRectToMyCoords(focused, rect)
                        scroll.smoothScrollTo(0, rect.bottom - scroll.height + dp(16))
                    }
                }
            }
            insets
        }

        content.addView(sectionLabel(ui("主设置", "Main settings")))
        val debugFeaturesEnabled = prefs.getBoolean("key_debug_features_enabled", false)
        val debugRow = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        debugRow.addView(
            TextView(this).apply {
                text = ui("调试功能", "Debug features")
                textSize = 15f
                setTextColor(tone(Color.rgb(220, 220, 220), Color.rgb(40, 40, 44)))
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        debugRow.addView(
            Switch(this).apply {
                isChecked = debugFeaturesEnabled
                setOnCheckedChangeListener { _, checked ->
                    saveMigrationSetting { prefs.edit().putBoolean("key_debug_features_enabled", checked).apply() }
                    setContentView(buildContent())
                }
            },
        )
        content.addView(
            debugRow,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = dp(14)
            },
        )

        content.addView(sectionLabel(ui("震动反馈", "Haptic feedback")))

        val enabledRow = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        enabledRow.addView(
            TextView(this).apply {
                text = ui("按键震动", "Key vibration")
                textSize = 15f
                setTextColor(tone(Color.rgb(220, 220, 220), Color.rgb(40, 40, 44)))
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        enabledRow.addView(
            Switch(this).apply {
                isChecked = prefs.getBoolean("key_haptic_enabled", true)
                setOnCheckedChangeListener { _, checked -> saveMigrationSetting { prefs.edit().putBoolean("key_haptic_enabled", checked).apply() } }
            },
        )
        content.addView(
            enabledRow,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = dp(14)
            },
        )

        content.addView(sectionLabel(ui("拼音云候选", "Cloud Pinyin candidates")))
        content.addView(Switch(this).apply {
            text = ui("Google 云候选（发送当前拼音；密码和隐私输入禁用）", "Google cloud candidates (sends Pinyin; disabled in private fields)")
            isChecked = prefs.getBoolean("cloud_pinyin_enabled", false)
            setOnCheckedChangeListener { _, checked -> prefs.edit().putBoolean("cloud_pinyin_enabled", checked).apply() }
        })
        content.addView(Switch(this).apply {
            text = ui("每周更新公共词库（学习词仅保存在本机）", "Weekly public dictionaries (learned words stay on this device)")
            isChecked = prefs.getBoolean("public_dictionary_updates", true)
            setOnCheckedChangeListener { _, checked -> prefs.edit().putBoolean("public_dictionary_updates", checked).apply() }
        })
        content.addView(
            sectionLabel(ui("模糊音", "Fuzzy pinyin")),
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                topMargin = dp(14)
            },
        )
        val fuzzy = RimeFuzzyPinyin.selected(prefs).toMutableSet()
        for (group in RimeFuzzyPinyin.groups) {
            content.addView(Switch(this).apply {
                text = ui(group.labelZh, group.labelEn)
                isChecked = group.id in fuzzy
                setOnCheckedChangeListener { _, checked ->
                    if (checked) fuzzy += group.id else fuzzy -= group.id
                    RimeFuzzyPinyin.save(prefs, fuzzy)
                    scheduleFuzzyRedeploy()
                }
            })
        }
        content.addView(View(this), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(14)))
        content.addView(sectionLabel(ui("输入法实验室与感知（默认关闭）", "IME laboratory and context (opt-in)")))
        listOf("contacts" to "联系人姓名 / 备注联想（只读、本地）", "calendar" to "近期日历标题 / 地点联想（±7 天，只读）").forEach { (source, label) ->
            content.addView(Switch(this).apply {
                text = label; isChecked = prefs.getBoolean("ime_context_$source", false)
                setOnCheckedChangeListener { _, checked ->
                    prefs.edit().putBoolean("ime_context_$source", checked).apply()
                    ImeContextSources.clear(source)
                    if (checked && !ImeContextSources.allowed(this@OpenLessKeyboardSettingsActivity, source)) {
                        requestPermissions(arrayOf(if (source == "contacts") android.Manifest.permission.READ_CONTACTS else android.Manifest.permission.READ_CALENDAR), 86)
                    }
                }
            })
        }
        content.addView(Button(this).apply {
            text = ui("手机说话、电脑上屏（原生 LAN 麦克风）", "Phone microphone → paired LAN computer")
            setOnClickListener {
                startActivity(android.content.Intent(this@OpenLessKeyboardSettingsActivity, RemoteMicrophoneActivity::class.java))
            }
        })
        listOf(
            Triple("ime_actor_enabled", "启用事务候选与智能退格（确认上屏）", "Transactional compose / Undo (confirm to commit)"),
            Triple("ime_speech_draft", "语音实时草稿（原生宿主；仅一次最终润色）", "Streaming speech draft (native host; one final polish)"),
            Triple("ime_actor_learning", "实验会话个性化（仅普通字段）", "Session personalization (normal fields only)"),
            Triple("ime_actor_calibration", "原文确认时校准触控偏移", "Calibrate touches on explicit raw confirmation")
        ).forEach { (key, zh, en) -> content.addView(Switch(this).apply {
            text = ui(zh, en); textSize = 14f; setTextColor(tone(Color.rgb(220,220,220),Color.rgb(40,40,44))); isChecked = prefs.getBoolean(key, false)
            setOnCheckedChangeListener { _, checked -> prefs.edit().putBoolean(key, checked).apply() }
        }) }
        content.addView(TextView(this).apply { textSize = 12f; setTextColor(tone(Color.rgb(180,180,184),Color.rgb(80,80,86))); text = ui("实验模式使用本地草稿：空格/候选/回车确认；空草稿回车才执行编辑器动作。仅普通短文本，为核验写入会临时读回有界全文（不上传/记录）；无法验证时保持旧路径。", "Experimental word composition: Space/candidate/Enter confirms. Normal short documents only; bounded full readback verifies edits (not uploaded/logged). Unverifiable editors stay on legacy.") })
        content.addView(Button(this).apply {
            text = ui("清除实验学习、拒绝、触控校准与两套符号频率", "Clear experimental learning / rejection / calibration / symbol frequency")
            setOnClickListener { prefs.edit().putBoolean("ime_actor_clear_requested", true).apply()
                android.widget.Toast.makeText(this@OpenLessKeyboardSettingsActivity, ui("返回键盘后清除；不影响旧词库", "Clears on return; legacy dictionary unchanged"), android.widget.Toast.LENGTH_SHORT).show() }
        })
        content.addView(sectionLabel(ui("打字体验", "Typing experience")))
        listOf(
            Triple("ime_ink_fade","手写笔迹柔和淡化（保留识别笔画）",true),
            Triple("ime_number_row","顶部独立数字行",false),
            Triple("ime_secondary_preview","显示按键副字符（不影响长按/上滑）",true),
            Triple("ime_double_space","双击空格插入句号（事务模式）",false),
            Triple("ime_shift_lock","Shift 单击锁定大写",false),
            Triple("ime_swipe_symbols","上滑输入数字/符号",true),
            Triple("ime_auto_space_letters","中英自动空格（事务模式）",false),
            Triple("ime_auto_space_digits","中数自动空格（事务模式）",false),
            Triple("ime_key_popup","按键气泡",true),
            Triple("ime_key_sound","按键提示音（遵循系统声音设置）",false),
            Triple("ime_preedit_candidates","拼音显示在候选栏（关闭：输入框）",false)
        ).forEach { (key,label,default) -> content.addView(Switch(this).apply {
            text=label;isChecked=prefs.getBoolean(key,default)
            setOnCheckedChangeListener { _, checked -> prefs.edit().putBoolean(key,checked).apply() }
        }) }
        content.addView(Button(this).apply {
            fun title() = "动态热区：" + when(ImeDynamicHitField.Mode.parse(prefs.getString("ime_dynamic_hit_mode","SHADOW"))) {
                ImeDynamicHitField.Mode.OFF -> "关闭"
                ImeDynamicHitField.Mode.SHADOW -> "Shadow（仅聚合观测，默认）"
                ImeDynamicHitField.Mode.GAP_ONLY -> "Gap-only（仅隙缝，实验）"
                ImeDynamicHitField.Mode.BOUNDED -> "Bounded Voronoi（60% 核心保护，实验）"
            }
            text=title()
            setOnClickListener {
                val modes=ImeDynamicHitField.Mode.entries
                val current=ImeDynamicHitField.Mode.parse(prefs.getString("ime_dynamic_hit_mode","SHADOW"))
                prefs.edit().putString("ime_dynamic_hit_mode",modes[(current.ordinal+1)%modes.size].name).apply()
                text=title()
            }
        })
        content.addView(TextView(this).apply { text="热区不改变键帽；读屏、精确/隐私输入回退静态。无匹配引擎 revision 的先验时使用几何基线，不读取个人模型。" })
        content.addView(Button(this).apply {
            fun title()="候选字大小："+listOf("小","中","大")[prefs.getInt("ime_candidate_size",1).coerceIn(0,2)]
            text=title();setOnClickListener { prefs.edit().putInt("ime_candidate_size",(prefs.getInt("ime_candidate_size",1)+1)%3).apply();text=title() }
        })
        listOf(Triple("ime_hold_delay","长按触发延迟（毫秒）",listOf(250,350,500,650,800)),Triple("ime_swipe_distance","上滑触发位移（dp）",listOf(18,26,36,48,64))).forEach { (key,title,values) ->
            content.addView(Button(this).apply {
                val fallback=if(key=="ime_hold_delay")500 else 26
                fun label()="$title：${prefs.getInt(key,fallback)}"
                text=label();setOnClickListener { val index=values.indexOf(prefs.getInt(key,fallback));prefs.edit().putInt(key,values[(index+1)%values.size]).apply();text=label() }
            })
        }
        content.addView(Button(this).apply {
            fun title()="手写笔宽：${prefs.getInt("ime_ink_width",3)}dp"
            text=title()
            setOnClickListener { val values=listOf(1,3,5,8);prefs.edit().putInt("ime_ink_width",values[(values.indexOf(prefs.getInt("ime_ink_width",3))+1)%values.size]).apply();text=title() }
        })
        content.addView(Button(this).apply {
            val colors=listOf(0xff2865ba.toInt(),0xff252525.toInt(),0xffa33b36.toInt())
            fun title()="手写笔色：${listOf("蓝","黑","红")[colors.indexOf(prefs.getInt("ime_ink_color",colors[0])).coerceAtLeast(0)]}"
            text=title()
            setOnClickListener { prefs.edit().putInt("ime_ink_color",colors[(colors.indexOf(prefs.getInt("ime_ink_color",colors[0]))+1)%colors.size]).apply();text=title() }
        })
        content.addView(Button(this).apply {
            fun title()="字母区主手势：${ImeLetterGestureMode.read(prefs).name}"
            text=title()
            setOnClickListener { val values=ImeLetterGestureMode.entries.filter { it != ImeLetterGestureMode.SwipeCursor };val next=values[(values.indexOf(ImeLetterGestureMode.read(prefs))+1)%values.size];if(next==ImeLetterGestureMode.OverlayHandwriting){val config=runCatching{JSONObject(prefs.getString("ime_actor_pro","{}")?:"{}")}.getOrElse{JSONObject()};config.put("handwriting",true);prefs.edit().putString("ime_actor_pro",config.toString()).apply()};prefs.edit().putString("ime_letter_gesture_mode",next.name).apply();text=title() }
        })
        for ((key, title) in listOf("ime_letter_cursor" to "左右滑移光标", "ime_long_press_symbols" to "长按横滑气泡")) {
            content.addView(Switch(this).apply {
                text = "$title（与普通点按、上滑共存）"; isChecked = prefs.getBoolean(key, true)
                setOnCheckedChangeListener { _, enabled -> prefs.edit().putBoolean(key, enabled).apply() }
            })
        }
        content.addView(TextView(this).apply{text="自定义工具栏（显隐 / 顺序；返回键盘生效）"})
        val toolbarEditor=LinearLayout(this).apply{orientation=LinearLayout.VERTICAL};content.addView(toolbarEditor)
        fun renderToolbar(){
            toolbarEditor.removeAllViews();val order=ImeToolbarConfig.order(prefs);val visible=ImeToolbarConfig.visible(prefs)
            toolbarEditor.addView(TextView(this).apply{text="已添加 ${visible.size} / ${ImeToolbarConfig.MAX_VISIBLE} 项；达到上限后请先移除一项"})
            order.forEachIndexed{index,id->val row=LinearLayout(this)
                row.addView(Switch(this).apply{text=ImeToolbarConfig.labels.getValue(id);isChecked=id in visible;isEnabled=isChecked||visible.size<ImeToolbarConfig.MAX_VISIBLE;setOnCheckedChangeListener{_,on->if(on && id !in ImeToolbarConfig.visible(prefs) && ImeToolbarConfig.visible(prefs).size>=ImeToolbarConfig.MAX_VISIBLE)return@setOnCheckedChangeListener;val hidden=(ImeToolbarConfig.labels.keys-ImeToolbarConfig.visible(prefs).toSet()).toMutableSet();if(on)hidden.remove(id)else hidden.add(id);prefs.edit().putString("ime_toolbar_hidden",hidden.joinToString(",")).apply();renderToolbar()}},LinearLayout.LayoutParams(0,LinearLayout.LayoutParams.WRAP_CONTENT,1f))
                listOf(-1 to "↑",1 to "↓").forEach{(delta,label)->row.addView(Button(this).apply{text=label;isEnabled=index+delta in order.indices;setOnClickListener{val updated=order.toMutableList();java.util.Collections.swap(updated,index,index+delta);prefs.edit().putString("ime_toolbar_order",updated.joinToString(",")).apply();renderToolbar()}})}
                toolbarEditor.addView(row)
            }
        };renderToolbar()
        ImeProSettings.add(this,content,prefs)
        content.addView(sectionLabel(ui("英文键盘", "English keyboard")))
        val englishSuggestionsRow = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        englishSuggestionsRow.addView(
            TextView(this).apply {
                text = ui("英文单词提示", "English word suggestions")
                textSize = 15f
                setTextColor(tone(Color.rgb(220, 220, 220), Color.rgb(40, 40, 44)))
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        englishSuggestionsRow.addView(
            Switch(this).apply {
                isChecked = prefs.getBoolean("english_suggestions_enabled", true)
                setOnCheckedChangeListener { _, checked -> saveMigrationSetting { prefs.edit().putBoolean("english_suggestions_enabled", checked).apply() } }
            },
        )
        content.addView(
            englishSuggestionsRow,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = dp(14)
            },
        )

        var currentAmplitude = prefs.getInt("key_haptic_amplitude", 55).coerceIn(1, 255)
        var currentDurationMs = prefs.getLong("key_haptic_duration_ms", 12L).toInt().coerceIn(1, 125)
        content.addView(
            sliderRow(
                label = ui("震动强度（系统上限）", "Intensity (platform ceiling)"),
                min = 1,
                max = 255,
                current = currentAmplitude,
                onChange = { value ->
                    currentAmplitude = value
                    saveMigrationSetting { prefs.edit().putInt("key_haptic_amplitude", value).apply() }
                },
                onRelease = { fireTestVibration(currentAmplitude, currentDurationMs) },
            ),
        )
        content.addView(
            sliderRow(
                label = ui("震动时长", "Duration"),
                min = 1,
                max = 125,
                current = currentDurationMs,
                onChange = { value ->
                    currentDurationMs = value
                    saveMigrationSetting { prefs.edit().putLong("key_haptic_duration_ms", value.toLong()).apply() }
                },
                onRelease = { fireTestVibration(currentAmplitude, currentDurationMs) },
            ),
        )

        content.addView(sectionLabel(ui("后台运行", "Background")))
        val powerManager = getSystemService(Context.POWER_SERVICE) as android.os.PowerManager
        if (powerManager.isIgnoringBatteryOptimizations(packageName)) {
            content.addView(
                TextView(this).apply {
                    text = ui("已加入电池优化白名单", "Already exempt from battery optimization")
                    textSize = 13f
                    setTextColor(tone(Color.rgb(134, 239, 172), Color.rgb(21, 128, 61)))
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                    bottomMargin = dp(14)
                },
            )
        } else {
            content.addView(
                TextView(this).apply {
                    text = ui(
                        "系统电量管理可能频繁回收键盘的后台进程，导致设置页偶尔黑屏或响应变慢。加入电池优化白名单可以减少这种情况——效果因系统而异。",
                        "The system's battery manager may repeatedly reclaim the keyboard's background process, occasionally causing a black settings screen or slow responses. Exempting it from battery optimization can reduce this — effectiveness varies by device.",
                    )
                    textSize = 13f
                    setTextColor(tone(Color.rgb(200, 200, 200), Color.rgb(70, 70, 75)))
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                    bottomMargin = dp(8)
                },
            )
            content.addView(
                TextView(this).apply {
                    text = ui("去允许后台活动 →", "Allow background activity →")
                    textSize = 15f
                    setTypeface(typeface, android.graphics.Typeface.BOLD)
                    setTextColor(tone(Color.rgb(94, 234, 212), Color.rgb(15, 118, 110)))
                    isClickable = true
                    setOnClickListener {
                        val direct = android.content.Intent(android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                            data = android.net.Uri.parse("package:$packageName")
                        }
                        val fallback = android.content.Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
                            data = android.net.Uri.parse("package:$packageName")
                        }
                        runCatching { startActivity(direct) }
                            .onFailure { runCatching { startActivity(fallback) } }
                    }
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                    bottomMargin = dp(14)
                },
            )
        }

        val monospace = android.graphics.Typeface.MONOSPACE
        if (debugFeaturesEnabled) {
            content.addView(sectionLabel(ui("进程重启统计（今天）", "Process restarts (today)")))
            val restartCategories = listOf(
                Triple(OpenLessProcessRestartStats.MAIN, "main", "主进程"),
                Triple(OpenLessProcessRestartStats.ACCESSIBILITY, "access", "无障碍进程"),
                Triple("sticky", "sticky", "系统杀后恢复"),
                Triple("warmup", "warmup", "后端唤醒"),
                Triple("mictap", "mictap", "点击时未就绪"),
                Triple("actkill", "actkill", "界面被回收(合计)"),
                Triple("actkill_config", "  ├config", "· 配置变化(无害)"),
                Triple("actkill_finishing", "  ├finish", "· isFinishing(异常)"),
                Triple("actkill_os", "  └os", "· 真正被系统回收"),
                Triple("rtexit", "rtexit", "后端异常退出"),
                Triple("unclean", "unclean", "上次异常退出"),
                Triple("heartbeat", "heartbeat", "心跳自愈"),
                Triple("stuckwindow", "stuckwindow", "设置窗口卡死自重启"),
            )
            for ((key, label, gloss) in restartCategories) {
                content.addView(
                    TextView(this).apply {
                        val count = OpenLessProcessRestartStats(this@OpenLessKeyboardSettingsActivity, key).today()
                        text = label.padEnd(10) + count.toString().padEnd(4) + gloss
                        textSize = 13f
                        typeface = monospace
                        setTextColor(tone(Color.rgb(200, 200, 200), Color.rgb(70, 70, 75)))
                    },
                )
            }
            content.addView(View(this), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(14)))
        }

        content.addView(sectionLabel(ui("个人偏好数据", "Personal preference data")))
        val strokePicks = StrokeUserFrequency.strokeCodes(this)
        val associationPicks = StrokeUserFrequency.associations(this)
        for ((labelZh, labelEn, store) in listOf(
            Triple("笔画调频", "Stroke ranking", strokePicks),
            Triple("联想学习", "Association learning", associationPicks),
        )) {
            content.addView(
                TextView(this).apply {
                    text = ui(
                        "$labelZh：已记录 ${store.size()} / ${store.capacity()} 条",
                        "$labelEn: ${store.size()} / ${store.capacity()} entries recorded",
                    )
                    textSize = 14f
                    setTextColor(tone(Color.rgb(200, 200, 200), Color.rgb(70, 70, 75)))
                },
            )
        }
        pinyinDictionaryText = TextView(this).apply {
            text = ui("拼音用户词典：读取中…", "Pinyin user dictionary: loading…")
            textSize = 14f
            setTextColor(tone(Color.rgb(200, 200, 200), Color.rgb(70, 70, 75)))
        }
        content.addView(pinyinDictionaryText)
        refreshPinyinDictionaryCount()
        val dataActions = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        dataActions.addView(dictionaryAction(ui("导出键盘数据 →", "Export keyboard data →")) { showKeyboardDataExportChoices() })
        dataActions.addView(dictionaryAction(ui("导入键盘数据 →", "Import keyboard data →")) { pickKeyboardDataImportSource() })
        content.addView(dataActions)
        content.addView(
            TextView(this).apply {
                text = ui(
                    "可选择导出本页的键盘设置（高度、震动等）、拼音用户词典、笔画调频、联想学习，以及云笔记地址 / Token（明文）。不含 App 设置（设置通过云同步）。文件里有你学过的词，请妥善保管。导入时可选择部分：设置会被覆盖，学习数据与本机合并（同一条取较高的次数），不会删除现有内容。",
                    "Choose what to export: this page's keyboard settings (size, haptics…), the pinyin user dictionary, stroke ranking, association learning, and the cloud notes URL / token (plaintext). App settings are not included; cloud sync carries them. The file holds words you have learned; keep it private. On import, pick the parts: settings are replaced, learning data merges into this device's (the higher count wins) and nothing is removed.",
                )
                textSize = 12f
                setTextColor(tone(Color.rgb(150, 150, 150), Color.rgb(110, 110, 115)))
                setPadding(0, 0, 0, dp(14))
            },
        )

        content.addView(sectionLabel(ui("云笔记提交", "Cloud notes webhook")))
        content.addView(
            TextView(this).apply {
                text = ui(
                    "话筒右划进入「云笔记」模式：录音经过整理后的文字会提交到下面的地址，不插入输入框，也不保存在本机。",
                    "Swipe the mic right to enter Cloud notes mode: the polished transcript is POSTed to the address below instead of being inserted — nothing is kept on this device either.",
                )
                textSize = 12f
                setTextColor(tone(Color.rgb(150, 150, 150), Color.rgb(110, 110, 115)))
                setPadding(0, 0, 0, dp(10))
            },
        )
        content.addView(
            textFieldRow(
                label = ui("提交地址", "Submit URL"),
                hint = "https://example.com/capture_ingest.php",
                initial = prefs.getString("key_cloud_note_webhook_url", "") ?: "",
                onChange = { prefs.edit().putString("key_cloud_note_webhook_url", it).apply() },
            ),
        )
        content.addView(
            textFieldRow(
                label = "Token",
                hint = ui("输入法专用 Token", "IME-only token"),
                initial = prefs.getString("key_cloud_note_webhook_token", "") ?: "",
                isSecret = true,
                onChange = { prefs.edit().putString("key_cloud_note_webhook_token", it).apply() },
            ),
        )

        content.addView(sectionLabel(ui("语音识别来源", "Speech recognition source")))
        val asrUsageText = TextView(this).apply {
            text = ui("读取中…", "Loading…")
            textSize = 14f
            setTextColor(tone(Color.rgb(220, 220, 220), Color.rgb(50, 50, 55)))
        }
        content.addView(asrUsageText)
        Thread {
            val usage = runCatching { OpenLessNative.nativeAsrUsage() }.getOrNull()
            runOnUiThread { asrUsageText.text = asrUsageSummary(usage) }
        }.apply { name = "openless-asr-usage" }.start()

        val buildFirstSeenAt = getSharedPreferences("openless_runtime", Context.MODE_PRIVATE)
            .getLong("build_first_seen_wall_time", 0L)
        val installedAtText = if (buildFirstSeenAt > 0L) {
            android.text.format.DateFormat.format("yyyy-MM-dd HH:mm", buildFirstSeenAt)
        } else {
            "?"
        }
        content.addView(
            TextView(this).apply {
                text = "${ui("构建版本", "Build")} ${OpenLessBuildInfo.VERSION}  ${ui("安装于", "installed")} $installedAtText"
                textSize = 11f
                typeface = monospace
                setTextColor(tone(Color.rgb(120, 120, 120), Color.rgb(150, 150, 155)))
            },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                topMargin = dp(16)
            },
        )

        return root
    }

    private var pinyinDictionaryText: TextView? = null

    private fun dictionaryAction(text: String, onClick: () -> Unit): View = TextView(this).apply {
        this.text = text
        textSize = 15f
        setTypeface(typeface, android.graphics.Typeface.BOLD)
        setTextColor(tone(Color.rgb(94, 234, 212), Color.rgb(15, 118, 110)))
        isClickable = true
        setPadding(0, dp(8), dp(20), dp(8))
        setOnClickListener { onClick() }
    }

    private fun toast(zh: String, en: String) {
        OpenLessNativeNotice.show(this, ui(zh, en), Toast.LENGTH_LONG, isDarkTheme)
    }

    private fun scheduleFuzzyRedeploy() {
        if (!fuzzyRedeployPending.compareAndSet(false, true)) return
        toast("正在更新拼音方案…", "Updating the pinyin schema…")
        val app = applicationContext
        rimeWorker.execute {
            fuzzyRedeployPending.set(false)
            val result = runCatching { OpenLessRime.applyFuzzyPinyin(app, RimeFuzzyPinyin.selected(prefs)) }
            runOnUiThread {
                if (result.isSuccess) toast("模糊音已更新", "Fuzzy pinyin updated")
                else toast("模糊音更新失败：${result.exceptionOrNull()?.message}", "Fuzzy pinyin update failed: ${result.exceptionOrNull()?.message}")
            }
        }
    }

    private fun refreshPinyinDictionaryCount() {
        val app = applicationContext
        rimeWorker.execute {
            val count = runCatching {
                val scratch = java.io.File(app.cacheDir, "count-pinyin_simp.userdb.txt")
                try {
                    if (OpenLessRime.exportUserDictionary(app, scratch)) RimeUserDictionaryFile.entryCount(scratch.readText()) else 0
                } finally { scratch.delete() }
            }.getOrNull()
            runOnUiThread {
                pinyinDictionaryText?.text = if (count == null) ui("拼音用户词典：读取失败", "Pinyin user dictionary: unavailable")
                else ui("拼音用户词典：$count 条", "Pinyin user dictionary: $count entries")
            }
        }
    }

    private var pendingExport: Set<KeyboardDataFile.Section> = emptySet()

    /** A checklist of [sections], [preset] checked; [onConfirm] gets the checked ones (never called with none). */
    private fun chooseSections(
        title: String,
        sections: List<KeyboardDataFile.Section>,
        preset: Set<KeyboardDataFile.Section>,
        label: (KeyboardDataFile.Section) -> String,
        action: String,
        onConfirm: (Set<KeyboardDataFile.Section>) -> Unit,
    ) {
        val checked = BooleanArray(sections.size) { sections[it] in preset }
        android.app.AlertDialog.Builder(this)
            .setTitle(title)
            .setMultiChoiceItems(sections.map(label).toTypedArray(), checked) { _, index, isChecked -> checked[index] = isChecked }
            .setPositiveButton(action) { _, _ ->
                val chosen = sections.filterIndexed { index, _ -> checked[index] }.toSet()
                if (chosen.isNotEmpty()) onConfirm(chosen)
            }
            .setNegativeButton(ui("取消", "Cancel"), null)
            .show()
    }

    private fun showKeyboardDataExportChoices() {
        chooseSections(
            ui("选择要导出的内容", "Choose what to export"),
            KeyboardDataFile.Section.entries,
            KeyboardDataFile.defaultExport,
            { ui(it.labelZh, it.labelEn) },
            ui("下一步", "Next"),
        ) { pendingExport = it; pickKeyboardDataExportTarget() }
    }

    private fun pickKeyboardDataExportTarget() {
        val timestamp = android.text.format.DateFormat.format("yyyyMMdd-HHmm", System.currentTimeMillis())
        val intent = android.content.Intent(android.content.Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(android.content.Intent.CATEGORY_OPENABLE)
            type = "application/json"
            putExtra(android.content.Intent.EXTRA_TITLE, "openless-keyboard-data-$timestamp.json")
        }
        runCatching { startActivityForResult(intent, REQUEST_KEYBOARD_DATA_EXPORT) }
            .onFailure { toast("找不到文件管理器", "No file manager available") }
    }

    private fun pickKeyboardDataImportSource() {
        val intent = android.content.Intent(android.content.Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(android.content.Intent.CATEGORY_OPENABLE)
            type = "*/*"
        }
        runCatching { startActivityForResult(intent, REQUEST_KEYBOARD_DATA_IMPORT) }
            .onFailure { toast("找不到文件管理器", "No file manager available") }
    }

    private fun showKeyboardDataImportChoices(contents: KeyboardDataFile.Contents) {
        val sections = contents.present()
        if (sections.isEmpty()) {
            toast("文件里没有可导入的数据", "The file holds nothing to import")
            return
        }
        chooseSections(
            ui("选择要导入的内容", "Choose what to import"),
            sections,
            KeyboardDataFile.defaultImport,
            { ui("${it.labelZh}（${contents.count(it)} 项）", "${it.labelEn} (${contents.count(it)})") },
            ui("导入", "Import"),
        ) { chosen ->
            val app = applicationContext
            rimeWorker.execute {
                val result = runCatching { KeyboardDataFile.import(app, contents, chosen) }
                runOnUiThread {
                    result.onSuccess { toast("已导入：${chosen.joinToString("、") { it.labelZh }}", "Imported: ${chosen.joinToString(", ") { it.labelEn }}") }
                        .onFailure { toast("导入失败：${it.message}", "Import failed: ${it.message}") }
                    if (!isFinishing && !isDestroyed) setContentView(buildContent())
                }
            }
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: android.content.Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        val uri = data?.data?.toString()
        if (resultCode != RESULT_OK || uri == null) {
            if (requestCode == REQUEST_KEYBOARD_DATA_EXPORT) pendingExport = emptySet()
            return
        }
        val app = applicationContext
        when (requestCode) {
            REQUEST_KEYBOARD_DATA_EXPORT -> {
                val sections = pendingExport
                pendingExport = emptySet()
                if (sections.isEmpty()) {
                    toast("请重新选择要导出的内容", "Choose what to export again")
                    return
                }
                rimeWorker.execute {
                    val result = runCatching {
                        val json = KeyboardDataFile.export(app, sections)
                        check(OpenLessContentWriter.writeBytes(app, uri, json.toByteArray(Charsets.UTF_8))) { "write failed" }
                    }
                    runOnUiThread {
                        result.onSuccess { toast("键盘数据已导出", "Keyboard data exported") }
                            .onFailure { toast("导出失败：${it.message}", "Export failed: ${it.message}") }
                        refreshPinyinDictionaryCount()
                    }
                }
            }
            REQUEST_KEYBOARD_DATA_IMPORT -> rimeWorker.execute {
                val result = runCatching {
                    val bytes = OpenLessContentReader.readBytes(app, uri, KeyboardDataFile.MAX_BYTES)
                        ?: error(ui("读取失败或文件超过 48 MiB", "Read failed or file exceeds 48 MiB"))
                    runCatching { KeyboardDataFile.read(String(bytes, Charsets.UTF_8)) }
                        .getOrElse { error(ui("不是 OpenLess 键盘数据文件", "Not an OpenLess keyboard data file")) }
                }
                runOnUiThread {
                    result.onSuccess { if (!isFinishing && !isDestroyed) showKeyboardDataImportChoices(it) }
                        .onFailure { toast("导入失败：${it.message}", "Import failed: ${it.message}") }
                }
            }
        }
    }

    private companion object {
        const val REQUEST_KEYBOARD_DATA_EXPORT = 7101
        const val REQUEST_KEYBOARD_DATA_IMPORT = 7102
        const val STATE_EXPORT_SECTIONS = "keyboardDataExportSections"
        val rimeWorker: java.util.concurrent.ExecutorService = java.util.concurrent.Executors.newSingleThreadExecutor()
        val fuzzyRedeployPending = java.util.concurrent.atomic.AtomicBoolean(false)
    }

    private fun fireTestVibration(amplitude: Int, durationMs: Int) {
        runCatching {
            val vibrator = if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.S) {
                (getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as android.os.VibratorManager).defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                getSystemService(Context.VIBRATOR_SERVICE) as android.os.Vibrator
            }
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) {
                vibrator.vibrate(android.os.VibrationEffect.createOneShot(durationMs.toLong(), amplitude))
            } else {
                @Suppress("DEPRECATION")
                vibrator.vibrate(durationMs.toLong())
            }
        }
    }

    /** "云 N · 本 M" from nativeAsrUsage()'s "<local>,<cloud>,<latest>", the latest kind bold and colored. */
    private fun asrUsageSummary(usage: String?): CharSequence {
        val parts = usage?.split(',') ?: return ui("后台服务未就绪", "Backend not ready")
        val local = parts.getOrNull(0)?.toIntOrNull() ?: 0
        val cloud = parts.getOrNull(1)?.toIntOrNull() ?: 0
        if (local + cloud == 0) return ui("暂无听写记录", "No dictations yet")
        val cloudText = ui("云 $cloud", "Cloud $cloud")
        val localText = ui("本 $local", "Local $local")
        val text = android.text.SpannableString("$cloudText · $localText")
        val (start, end, color) = when (parts.getOrNull(2)) {
            "cloud" -> Triple(0, cloudText.length, tone(Color.rgb(96, 165, 250), Color.rgb(37, 99, 235)))
            "local" -> Triple(text.length - localText.length, text.length, tone(Color.rgb(74, 222, 128), Color.rgb(21, 128, 61)))
            else -> return text
        }
        text.setSpan(android.text.style.ForegroundColorSpan(color), start, end, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        text.setSpan(android.text.style.StyleSpan(android.graphics.Typeface.BOLD), start, end, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        return text
    }

    private fun sectionLabel(text: String): View = TextView(this).apply {
        this.text = text
        textSize = 12f
        setTextColor(tone(Color.rgb(150, 150, 150), Color.rgb(110, 110, 115)))
        setPadding(0, 0, 0, dp(8))
    }

    private fun keyboardSizeSummary(): String {
        val heightDp = OpenLessImeService.panelHeightDp(this)
        val raiseDp = OpenLessImeService.raiseHeightDp(this)
        return ui("按键区 ${heightDp}dp · 抬高 ${raiseDp}dp", "Keys ${heightDp}dp · raise ${raiseDp}dp")
    }

    /** Bottom sheet for adjusting keyboard height and raise over a 1:1 footprint preview. */
    private fun showKeyboardSizeDialog(onClosed: () -> Unit) {
        var heightDp = OpenLessImeService.panelHeightDp(this)
        var raiseDp = OpenLessImeService.raiseHeightDp(this)
        val footprint = buildKeyboardFootprintPreview()
        fun save() {
            prefs.edit()
                .putInt(OpenLessImeService.PREF_KEYBOARD_HEIGHT_DP, heightDp)
                .putInt(OpenLessImeService.PREF_KEYBOARD_RAISE_DP, raiseDp)
                .apply()
            footprint.setSizes(heightDp, raiseDp)
        }
        val heightSlider = steppedSliderRow(
            label = ui("按键区高度", "Key area height"),
            min = OpenLessImeService.MIN_KEYBOARD_HEIGHT_DP,
            max = OpenLessImeService.MAX_KEYBOARD_HEIGHT_DP,
            current = heightDp,
            onChange = { value ->
                heightDp = value
                save()
            },
        )
        val raiseSlider = steppedSliderRow(
            label = ui("底部抬高", "Raise from bottom"),
            min = OpenLessImeService.MIN_KEYBOARD_RAISE_DP,
            max = OpenLessImeService.MAX_KEYBOARD_RAISE_DP,
            current = raiseDp,
            onChange = { value ->
                raiseDp = value
                save()
            },
        )

        val dialog = android.app.Dialog(this)
        val linkColor = tone(Color.rgb(94, 234, 212), Color.rgb(15, 118, 110))
        val titleRow = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, dp(12))
        }
        titleRow.addView(
            TextView(this).apply {
                text = ui("键盘高度", "Keyboard height")
                textSize = 17f
                setTypeface(typeface, android.graphics.Typeface.BOLD)
                setTextColor(tone(Color.WHITE, Color.rgb(30, 30, 34)))
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        titleRow.addView(
            TextView(this).apply {
                text = ui("恢复默认", "Reset")
                textSize = 14f
                setTextColor(linkColor)
                setPadding(dp(10), dp(6), dp(10), dp(6))
                isClickable = true
                setOnClickListener {
                    heightSlider.set(OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP)
                    raiseSlider.set(OpenLessImeService.DEFAULT_KEYBOARD_RAISE_DP)
                }
            },
        )
        titleRow.addView(
            TextView(this).apply {
                text = ui("完成", "Done")
                textSize = 14f
                setTypeface(typeface, android.graphics.Typeface.BOLD)
                setTextColor(linkColor)
                setPadding(dp(10), dp(6), 0, dp(6))
                isClickable = true
                setOnClickListener { dialog.dismiss() }
            },
        )
        val controls = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(8), dp(20), dp(2))
            background = android.graphics.drawable.GradientDrawable().apply {
                setColor(tone(Color.rgb(30, 30, 30), Color.rgb(245, 245, 247)))
                val radius = dp(16).toFloat()
                cornerRadii = floatArrayOf(radius, radius, radius, radius, 0f, 0f, 0f, 0f)
            }
            addView(
                View(this@OpenLessKeyboardSettingsActivity).apply {
                    background = android.graphics.drawable.GradientDrawable().apply {
                        setColor(tone(Color.rgb(90, 90, 90), Color.rgb(200, 200, 205)))
                        cornerRadius = dp(2).toFloat()
                    }
                },
                LinearLayout.LayoutParams(dp(36), dp(4)).apply {
                    gravity = Gravity.CENTER_HORIZONTAL
                    bottomMargin = dp(10)
                },
            )
            addView(titleRow)
            addView(heightSlider.view)
            addView(raiseSlider.view)
        }
        val sheet = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(controls, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            addView(footprint.root, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        footprint.setSizes(heightDp, raiseDp)

        dialog.requestWindowFeature(android.view.Window.FEATURE_NO_TITLE)
        dialog.setContentView(sheet)
        dialog.setOnDismissListener { onClosed() }
        dialog.window?.let { window ->
            window.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.TRANSPARENT))
            window.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            window.setGravity(Gravity.BOTTOM)
            window.setWindowAnimations(android.R.style.Animation_InputMethod)
        }
        dialog.show()
    }

    private class SteppedSlider(val view: View, val set: (Int) -> Unit)

    /** Slider row with value readout and -/+ single-dp nudge buttons. */
    private fun steppedSliderRow(label: String, min: Int, max: Int, current: Int, onChange: (Int) -> Unit): SteppedSlider {
        var value = current.coerceIn(min, max)
        val textColor = tone(Color.rgb(220, 220, 220), Color.rgb(40, 40, 44))
        val valueView = TextView(this).apply {
            text = "$value dp"
            textSize = 15f
            setTextColor(textColor)
        }
        val seekBar = SeekBar(this)
        seekBar.max = (max - min).coerceAtLeast(1)
        seekBar.progress = value - min
        fun update(next: Int, fromSeekBar: Boolean) {
            val clamped = next.coerceIn(min, max)
            if (clamped == value) return
            value = clamped
            valueView.text = "$value dp"
            if (!fromSeekBar) seekBar.progress = value - min
            onChange(value)
        }
        seekBar.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(seekBar: SeekBar?, progress: Int, fromUser: Boolean) {
                if (fromUser) update(progress + min, fromSeekBar = true)
            }
            override fun onStartTrackingTouch(seekBar: SeekBar?) = Unit
            override fun onStopTrackingTouch(seekBar: SeekBar?) = Unit
        })
        fun stepButton(symbol: String, delta: Int): View = TextView(this).apply {
            text = symbol
            textSize = 18f
            gravity = Gravity.CENTER
            setTextColor(textColor)
            background = android.graphics.drawable.GradientDrawable().apply {
                shape = android.graphics.drawable.GradientDrawable.OVAL
                setColor(tone(Color.rgb(60, 60, 60), Color.rgb(225, 225, 228)))
            }
            isClickable = true
            setOnClickListener { update(value + delta, fromSeekBar = false) }
        }
        val header = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        header.addView(
            TextView(this).apply {
                text = label
                textSize = 14f
                setTextColor(tone(Color.rgb(200, 200, 200), Color.rgb(70, 70, 75)))
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        header.addView(valueView)
        val controls = LinearLayout(this).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(6), 0, 0)
        }
        controls.addView(stepButton("−", -1), LinearLayout.LayoutParams(dp(34), dp(34)))
        controls.addView(seekBar, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        controls.addView(stepButton("+", 1), LinearLayout.LayoutParams(dp(34), dp(34)))
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = dp(14)
            }
            addView(header)
            addView(controls)
        }
        return SteppedSlider(row, set = { update(it, fromSeekBar = false) })
    }

    /** Full-width 1:1 IME footprint preview showing key area and raise strip. */
    private fun buildKeyboardFootprintPreview(): KeyboardFootprintPreview {
        val caption = TextView(this).apply {
            textSize = 11f
            gravity = Gravity.CENTER
            setTextColor(tone(Color.rgb(160, 160, 160), Color.rgb(100, 100, 105)))
            setPadding(0, dp(6), 0, dp(4))
        }
        val keysBlock = ImeKeyboardPreview(this, ImePalette.resolve(isDarkTheme), englishUi)
        val raiseBlock = FrameLayout(this).apply {
            setBackgroundColor(tone(Color.rgb(36, 36, 36), Color.rgb(220, 220, 224)))
            addView(
                TextView(this@OpenLessKeyboardSettingsActivity).apply {
                    text = ui("抬高", "Raise")
                    textSize = 11f
                    gravity = Gravity.CENTER
                    setTextColor(tone(Color.rgb(140, 140, 140), Color.rgb(120, 120, 125)))
                },
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                ),
            )
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(tone(Color.rgb(22, 22, 22), Color.rgb(230, 230, 234)))
            addView(caption, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            addView(keysBlock, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(OpenLessImeService.DEFAULT_KEYBOARD_HEIGHT_DP)))
            addView(raiseBlock, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0))
        }
        return KeyboardFootprintPreview(root, caption, keysBlock, raiseBlock)
    }

    private inner class KeyboardFootprintPreview(
        val root: LinearLayout,
        private val caption: TextView,
        private val keysBlock: View,
        private val raiseBlock: View,
    ) {
        fun setSizes(heightDp: Int, raiseDp: Int) {
            keysBlock.layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(heightDp),
            )
            raiseBlock.layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(raiseDp),
            )
            raiseBlock.visibility = if (raiseDp > 0) View.VISIBLE else View.GONE
            caption.text = ui(
                "1:1 预览 · 键盘共占屏幕底部 ${heightDp + raiseDp}dp",
                "1:1 preview · keyboard takes the bottom ${heightDp + raiseDp}dp",
            )
            root.requestLayout()
        }
    }

    private fun sliderRow(label: String, min: Int, max: Int, current: Int, onChange: (Int) -> Unit, onRelease: (() -> Unit)? = null): View {
        val range = (max - min).coerceAtLeast(1)
        val initialProgress = (current - min).coerceIn(0, range)
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = dp(14)
            }
        }
        val labelView = TextView(this).apply {
            text = "$label · Max $max Set:$current"
            textSize = 14f
            setTextColor(tone(Color.rgb(200, 200, 200), Color.rgb(70, 70, 75)))
        }
        row.addView(labelView)
        row.addView(
            SeekBar(this).apply {
                this.max = range
                this.progress = initialProgress
                setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                    override fun onProgressChanged(seekBar: SeekBar?, progress: Int, fromUser: Boolean) {
                        if (fromUser) {
                            val value = progress + min
                            labelView.text = "$label · Max $max Set:$value"
                            onChange(value)
                        }
                    }
                    override fun onStartTrackingTouch(seekBar: SeekBar?) = Unit
                    override fun onStopTrackingTouch(seekBar: SeekBar?) {
                        onRelease?.invoke()
                    }
                })
            },
        )
        return row
    }

    private fun textFieldRow(label: String, hint: String, initial: String, isSecret: Boolean = false, onChange: (String) -> Unit): View {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = dp(14)
            }
        }
        row.addView(
            TextView(this).apply {
                text = label
                textSize = 14f
                setTextColor(tone(Color.rgb(200, 200, 200), Color.rgb(70, 70, 75)))
                setPadding(0, 0, 0, dp(4))
            },
        )
        row.addView(
            EditText(this).apply {
                setText(initial)
                this.hint = hint
                textSize = 14f
                isSingleLine = true
                if (isSecret) {
                    inputType = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD
                }
                setTextColor(tone(Color.WHITE, Color.rgb(30, 30, 34)))
                setHintTextColor(tone(Color.rgb(110, 110, 115), Color.rgb(170, 170, 175)))
                addTextChangedListener(object : android.text.TextWatcher {
                    override fun afterTextChanged(s: android.text.Editable?) = onChange(s?.toString().orEmpty())
                    override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
                    override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
                })
            },
        )
        return row
    }
}
