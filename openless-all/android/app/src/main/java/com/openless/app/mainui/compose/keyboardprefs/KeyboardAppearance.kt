package com.openless.app.mainui.compose.keyboardprefs

import android.content.Context
import android.content.SharedPreferences
import android.widget.Toast
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import com.openless.app.*
import com.openless.app.mainui.compose.designsystem.*
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject
import kotlin.math.roundToInt

private const val PRO = "ime_actor_pro"
private const val INK = "handwriting"
private const val MODE = "ime_letter_gesture_mode"
private const val DURATION = "key_haptic_duration_ms"

private fun SharedPreferences.professional() = runCatching { JSONObject(getString(PRO, "{}") ?: "{}") }
    .getOrElse { JSONObject() }

internal fun SharedPreferences.saveAppearance(key: String, value: Any): Boolean = OpenLessMigrationState.settings {
    val editor = edit()
    // Merge at selection time: another editor may have changed phrases while the picker was open.
    if (key == INK || (key == MODE && value == ImeLetterGestureMode.OverlayHandwriting.name)) {
        editor.putString(PRO, professional().put(INK, if (key == INK) value as Boolean else true).toString())
    }
    when {
        key == INK -> Unit
        key == DURATION -> editor.putLong(key, (value as Number).toLong())
        key == ImeFloatingPolicy.OPACITY -> editor.putInt(key, ImeFloatingPolicy.opacity(value as Int))
        value is Boolean -> editor.putBoolean(key, value)
        value is Int -> editor.putInt(key, value)
        value is String -> editor.putString(key, value)
        else -> error("Unsupported preference: $key")
    }
    editor.apply()
}

@Composable
internal fun KeyboardAppearance(page: Page, onBack: () -> Unit, onAdvanced: () -> Unit = {}) {
    val context = LocalContext.current
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    fun t(zh: String, en: String) = if (chinese) zh else en
    val prefs = remember(context) {
        OpenLessMigrationState.attach(context)
        context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
    }
    var values by remember(prefs) { mutableStateOf(prefs.all) }
    DisposableEffect(prefs) {
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, _ -> values = prefs.all }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        values = prefs.all
        onDispose { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }
    fun save(key: String, value: Any) {
        if (!prefs.saveAppearance(key, value)) {
            values = prefs.all
            Toast.makeText(context, t("正在恢复配置，未更改设置", "Restore in progress; settings unchanged"), Toast.LENGTH_SHORT).show()
        }
    }

    @Composable
    fun toggle(key: String, title: String, default: Boolean = false) {
        val snapshot = values
        val checked = if (key == INK) remember(snapshot[PRO]) { prefs.professional().optBoolean(INK) }
            else snapshot[key] as? Boolean ?: default
        val change: (Boolean) -> Unit = { save(key, it) }
        OpenLessListRow(title, Modifier.fillMaxWidth().testTag(key).toggleable(checked, true, Role.Switch, change),
            trailing = { OpenLessSwitch(checked, true, Modifier.clearAndSetSemantics {}, change) })
    }

    @Composable
    fun choice(key: String, title: String, options: List<Any>, default: Any, labels: List<String> = options.map { it.toString() }) {
        val snapshot = values
        val current = when (key) {
            MODE -> remember(snapshot[MODE], snapshot["ime_actor_glide"]) { ImeLetterGestureMode.read(prefs).name }
            DURATION -> (snapshot[key] as? Long)?.toInt() ?: default
            else -> snapshot[key] ?: default
        }
        val index = options.indexOf(current)
        val label = labels.getOrNull(index) ?: t("未识别；请选择", "Unknown; choose a value")
        var open by remember(key) { mutableStateOf(false) }
        OpenLessNavigationRow(title, "$title; $label", Modifier.fillMaxWidth().testTag(key), label) { open = true }
        if (open) {
            AppearanceDialog(title, t("取消", "Cancel"), { open = false }) {
                labels.forEachIndexed { i, text ->
                    OpenLessListRow(text, Modifier.fillMaxWidth().selectable(i == index, role = Role.RadioButton) {
                        save(key, options[i]); open = false
                    }, trailing = { if (i == index) BasicText("✓", style = OpenLessTheme.tokens.typography.subhead) })
                }
            }
        }
    }

    val appearance = page == Page.IME_APPEARANCE
    require(appearance || page == Page.IME_FEEDBACK)
    OpenLessLargeTitlePage(
        title = if (appearance) t("外观与布局", "Appearance and layout") else t("按键反馈与手势", "Key feedback and gestures"),
        modifier = Modifier.fillMaxSize().testTag("keyboard.${page.name}"),
        navigationIcon = { OpenLessBackButton(onBack) },
    ) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding(), verticalArrangement = Arrangement.spacedBy(OpenLessTheme.tokens.spacing.section)) {
            if (appearance) {
                val floating = (values["ime_keyboard_form"] as? String ?: "Normal") == ImeKeyboardForm.Floating.name
                AppearanceGroup(t("显示与排版", "Display and typography")) {
                    choice("ime_keyboard_form", t("键盘形态", "Keyboard form"), ImeKeyboardForm.entries.map { it.name }, "Normal",
                        ImeKeyboardForm.entries.map { t(it.title, when (it) {
                            ImeKeyboardForm.Left -> "Left-handed"
                            ImeKeyboardForm.Right -> "Right-handed"
                            else -> it.name
                        }) })
                    if (floating) {
                        val key = ImeFloatingPolicy.OPACITY
                        val opacity = ImeFloatingPolicy.opacity(values[key] as? Int ?: 100)
                        OpacityControl(t("悬浮键盘不透明度", "Floating keyboard opacity"), opacity) { save(key, it) }
                    }
                    AppearanceDivider()
                    toggle("ime_secondary_preview", t("显示按键副字符", "Secondary key labels"), OpenLessAndroidPreferences.DEFAULT_SECONDARY_KEY_LABELS)
                    AppearanceDivider()
                    toggle("ime_number_row", t("顶部独立数字行", "Dedicated number row"))
                    AppearanceDivider()
                    choice("ime_candidate_size", t("候选字号", "Candidate size"), listOf(0, 1, 2), 1,
                        listOf(t("小", "Small"), t("中", "Medium"), t("大", "Large")))
                    AppearanceDivider()
                    choice("keyboard_height_dp", t("键盘高度（dp）", "Keyboard height (dp)"), listOf(220, 260, 300, 340, 380, 420), 300)
                    AppearanceDivider()
                    choice("keyboard_raise_dp", t("底部抬高（dp）", "Bottom offset (dp)"), (0..120 step 20).toList(), 0)
                }
                AppearanceGroup(t("字体与工具栏", "Font and toolbar"), t(
                    "重新聚焦输入框后生效。隐私或不可验证的输入框仍使用安全的普通键盘。",
                    "Refocus the editor to apply. Private or unverifiable editors keep the safe normal keyboard.")) {
                    choice("ime_local_font", t("本地字体", "Local font"), ImeLocalFont.entries.map { it.name }, "System",
                        ImeLocalFont.entries.map { t(it.title, it.name) })
                    AppearanceDivider()
                    val title = t("自定义工具栏", "Customize toolbar")
                    OpenLessNavigationRow(title, title, Modifier.fillMaxWidth(), t("显隐与顺序", "Visibility and order"), onAdvanced)
                }
            } else {
                AppearanceGroup(t("按键反馈", "Key feedback")) {
                    toggle("ime_key_popup", t("按键气泡", "Key popups"), true)
                    AppearanceDivider()
                    toggle("ime_key_sound", t("按键提示音（遵循系统声音）", "Key sounds (respects system sound)"))
                    AppearanceDivider()
                    val haptic = values["key_haptic_enabled"] as? Boolean ?: true
                    toggle("key_haptic_enabled", t("按键震动", "Key vibration"), true)
                    if (haptic) {
                        AppearanceDivider()
                        choice("key_haptic_amplitude", t("震动强度", "Vibration intensity"), listOf(25, 55, 120, 255), 55,
                            listOf(t("轻", "Light"), t("中", "Medium"), t("强", "Strong"), t("最大", "Maximum")))
                        AppearanceDivider()
                        choice(DURATION, t("震动时长（毫秒）", "Vibration duration (ms)"), listOf(6, 12, 20, 35, 50), 12)
                    }
                }
                AppearanceGroup(t("手势与触发", "Gestures and triggers"), t(
                    "普通点按锁定按下键，可同时启用左右光标、上滑符号和长按气泡。滑行与叠加手写替换点按手势。空格光标与退格手势独立。",
                    "Tap locks the pressed key. Cursor, swipe-up and long-press can coexist. Glide and overlay handwriting replace tap gestures. Space and delete gestures are independent.")) {
                    choice(MODE, t("字母区主手势（互斥）", "Primary letter gesture (exclusive)"),
                        listOf(ImeLetterGestureMode.NormalTap, ImeLetterGestureMode.Glide, ImeLetterGestureMode.OverlayHandwriting).map { it.name },
                        ImeLetterGestureMode.NormalTap.name, listOf(t("普通点按（Key-Lock）", "Tap (Key-Lock)"), t("滑行输入", "Glide"), t("叠加手写", "Overlay handwriting")))
                    val modeName = remember(values[MODE], values["ime_actor_glide"]) { ImeLetterGestureMode.read(prefs).name }
                    val tap = modeName == ImeLetterGestureMode.NormalTap.name
                    if (tap) {
                        AppearanceDivider()
                        toggle("ime_letter_cursor", t("左右滑移光标", "Swipe sideways for cursor"), true)
                        AppearanceDivider()
                        toggle("ime_swipe_symbols", t("上滑输入数字 / 符号", "Swipe up for numbers / symbols"), true)
                        AppearanceDivider()
                        toggle("ime_long_press_symbols", t("长按横滑气泡选字", "Long-press and slide alternatives"), true)
                        AppearanceDivider()
                        choice("ime_hold_delay", t("长按延迟（毫秒）", "Long-press delay (ms)"), listOf(250, 350, 500, 650, 800), 500)
                        AppearanceDivider()
                        choice("ime_swipe_delay", t("上滑最短延迟（毫秒）", "Minimum swipe-up delay (ms)"), listOf(0, 50, 100, 150, 200, 300), 0)
                        AppearanceDivider()
                        choice("ime_swipe_distance", t("上滑触发位移（dp）", "Swipe-up distance (dp)"), listOf(18, 26, 36, 48, 64), 26)
                    }
                }
                val inkOn = remember(values[PRO]) { prefs.professional().optBoolean(INK) }
                AppearanceGroup(t("手写笔迹", "Handwriting ink"), if (inkOn) t(
                    "叠写时字间停顿 0.7 秒，横写时字间留出画板宽度的 10% 以上。最多 6 字，前字取首选。\n本地 9573 字形，字形数据 © 1999 Arphic Technology Co., Ltd.，按 Arphic Public License 可自由再分发，不提供担保。",
                    "Pause 0.7 s between stacked characters or leave over 10% of the canvas width between horizontal characters. Up to six; earlier characters use the top match.\n9573 offline glyphs © 1999 Arphic Technology Co., Ltd., freely redistributable under the Arphic Public License; no warranty.") else null) {
                    toggle(INK, t("启用本地汉字手写识别", "Offline Chinese handwriting"))
                    if (inkOn) {
                        AppearanceDivider()
                        toggle(ImeInkOptions.STACK, t("多字叠写", "Stack characters"))
                        AppearanceDivider()
                        toggle(ImeInkOptions.HORIZONTAL, t("横着连写", "Write left to right"))
                        AppearanceDivider()
                        toggle(ImeInkOptions.PINYIN, t("生僻字显示拼音", "Show Pinyin for rare characters"))
                        AppearanceDivider()
                        toggle("ime_ink_dynamic", t("动态笔锋（压感 / 速度）", "Dynamic ink (pressure / speed)"), true)
                        AppearanceDivider()
                        choice("ime_ink_width", t("笔锋宽度（dp）", "Stroke width (dp)"), listOf(1, 3, 5, 8), 3)
                        AppearanceDivider()
                        choice("ime_ink_color", t("笔锋颜色", "Stroke color"), listOf(0xff2865ba.toInt(), 0xff252525.toInt(), 0xffa33b36.toInt()),
                            0xff2865ba.toInt(), listOf(t("蓝", "Blue"), t("黑", "Black"), t("红", "Red")))
                        AppearanceDivider()
                        toggle("ime_ink_fade", t("笔迹柔和淡化（保留识别笔画）", "Fade ink (retain recognition strokes)"), true)
                        AppearanceDivider()
                        var license by remember { mutableStateOf(false) }
                        val title = t("手写字库许可与来源", "Handwriting data license and source")
                        OpenLessNavigationRow(title, title, Modifier.fillMaxWidth(), "Arphic Public License · Make Me a Hanzi") { license = true }
                        if (license) AppearanceDialog(title, t("关闭", "Close"), { license = false }) {
                            val text = remember(context) { context.assets.open("handwriting/ARPHICPL.TXT").bufferedReader().use { it.readText() } }
                            BasicText("https://github.com/skishore/makemeahanzi\nOpenLess Ink Templates: medians only, modified 2026-12-09.\n\n$text",
                                Modifier.padding(16.dp), style = OpenLessTheme.tokens.typography.footnote)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun OpacityControl(title: String, value: Int, change: (Int) -> Unit) {
    val colors = OpenLessTheme.tokens.colors
    val currentChange by rememberUpdatedState(change)
    fun update(x: Float, width: Int) {
        currentChange(45 + (55 * (x / width.coerceAtLeast(1)).coerceIn(0f, 1f)).roundToInt())
    }
    OpenLessListRow(title, subtitle = "$value%")
    Canvas(Modifier.fillMaxWidth().height(48.dp).padding(horizontal = 24.dp).testTag(ImeFloatingPolicy.OPACITY)
        .semantics {
            contentDescription = title
            progressBarRangeInfo = ProgressBarRangeInfo(value.toFloat(), 45f..100f, 54)
            setProgress { change(it.roundToInt().coerceIn(45, 100)); true }
        }
        .pointerInput(Unit) { detectTapGestures { update(it.x, size.width) } }
        .pointerInput(Unit) { detectHorizontalDragGestures { event, _ -> update(event.position.x, size.width) } }) {
        val start = Offset(0f, center.y)
        val thumb = Offset(size.width * (value - 45) / 55f, center.y)
        drawLine(colors.divider, start, Offset(size.width, center.y), 4.dp.toPx())
        drawLine(colors.accent, start, thumb, 4.dp.toPx())
        drawCircle(colors.accent, 10.dp.toPx(), thumb)
    }
}

@Composable
private fun AppearanceDivider() {
    // Matches the divider hairline used by the other keyboard pages.
    Spacer(Modifier.fillMaxWidth().height(1.dp).background(OpenLessTheme.tokens.colors.divider))
}

@Composable
private fun AppearanceGroup(title: String, footer: String? = null, rows: @Composable () -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
        BasicText(title, Modifier.semantics { heading() }, style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) { Column { rows() } }
        if (footer != null) BasicText(footer, style = tokens.typography.footnote.copy(color = tokens.colors.contentSecondary))
    }
}

@Composable
private fun AppearanceDialog(title: String, close: String, dismiss: () -> Unit, content: @Composable () -> Unit) {
    Dialog(onDismissRequest = dismiss) {
        val tokens = OpenLessTheme.tokens
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.background(tokens.colors.surfaceElevated)) {
                BasicText(title, Modifier.padding(16.dp).semantics { heading() }, style = tokens.typography.subhead)
                Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) { content() }
                OpenLessListRow(close, Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = dismiss))
            }
        }
    }
}
