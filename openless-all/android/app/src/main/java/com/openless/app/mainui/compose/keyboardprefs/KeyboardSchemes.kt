package com.openless.app.mainui.compose.keyboardprefs

import android.content.Context
import android.content.SharedPreferences
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.ImeChineseCodes
import com.openless.app.ImeKeyboardModeConfig
import com.openless.app.ImeLocalTerms
import com.openless.app.ImeModelLayers
import com.openless.app.ImeScriptPreference
import com.openless.app.OpenLessAndroidPreferences
import com.openless.app.OpenLessMigrationState
import com.openless.app.imeOptions
import com.openless.app.mainui.compose.designsystem.*
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.json.JSONObject

private const val PRO = "ime_actor_pro"
private const val CHOICE = "ime_keyboard_choice"
private const val WEEKLY = "public_dictionary_updates"
private const val CLOUD = "cloud_pinyin_enabled"
private val defaults = mapOf(ImeModelLayers.LIGHT to true, ImeModelLayers.GENERATE to false,
    WEEKLY to true, CLOUD to false) + ImeLocalTerms.packs.associate { it.key to false }
private val pairs = listOf("z / zh", "c / ch", "s / sh", "l / n", "f / h", "an / ang", "en / eng", "in / ing", "ian / iang", "uan / uang")
private val penalties = listOf(100, 400, 800, 1600, 3200, 5000)
private val pickerChoices = mapOf("full" to "pinyin26", "flypy" to "double", "wubi86" to "wubi", "t9" to "pinyin9")
private val schemes = mapOf(
    "full" to ("全拼" to "Full Pinyin"), "flypy" to ("小鹤双拼" to "Flypy"),
    "wubi86" to ("五笔 86" to "Wubi 86"), "t9" to ("九宫格 T9" to "T9 keypad"),
)

internal data class SchemeValues(
    val flags: Map<String, Boolean>, val scheme: String, val mask: Int, val penalty: Int,
    val choice: String?, val t9: Boolean,
) {
    val enabledCount get() = Integer.bitCount(mask and ((1 shl pairs.size) - 1))
    // Local modes take precedence over the actor config in OpenLessImeService.localChineseMode().
    val selected: String? get() = when {
        choice in ImeChineseCodes.modes -> pickerChoices.entries.firstOrNull { it.value == choice }?.key
        !t9 && scheme == "full" -> "full"
        else -> null
    }
    val legacy: Boolean get() = selected == null || t9 != (selected == "t9") ||
        scheme != (if (selected == "t9") "full" else selected)
}

internal class SchemePreferences(private val context: Context) {
    private val prefs = context.imeOptions()
    init { OpenLessMigrationState.attach(context) }

    private fun config() = runCatching { JSONObject(prefs.getString(PRO, "{}") ?: "{}") }.getOrNull()

    fun snapshot(): SchemeValues {
        val json = config() ?: JSONObject()
        // ImeScriptPreference.read migrates on read. Mirror its precedence without writing on page open.
        val traditional = when {
            prefs.contains("ime_traditional_output") -> prefs.getBoolean("ime_traditional_output", false)
            prefs.contains("stroke_traditional_output") -> prefs.getBoolean("stroke_traditional_output", false)
            json.has("traditional") -> json.optBoolean("traditional", false)
            else -> OpenLessAndroidPreferences.chineseScriptPreference(context) == "traditional"
        }
        val flags = defaults.mapValues { (key, default) -> prefs.getBoolean(key, default) } +
            mapOf("traditional" to traditional)
        return SchemeValues(flags, json.optString("scheme", "full"), json.optInt("fuzzy", 0), json.optInt("penalty", 800),
            prefs.getString(CHOICE, null), json.optBoolean("t9", false))
    }

    fun observe(update: () -> Unit): () -> Unit {
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (key == null || key == PRO || key == CHOICE || key in defaults || key == "ime_traditional_output" || key == "stroke_traditional_output") update()
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        update()
        return { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }

    // Read inside the migration gate, not from the last composition. Never erase malformed data.
    private fun editPro(change: (JSONObject) -> Unit): Boolean {
        var saved = false
        OpenLessMigrationState.settings {
            val json = config() ?: return@settings
            change(json)
            prefs.edit().putString(PRO, json.toString()).apply()
            saved = true
        }
        return saved
    }

    fun toggle(key: String, enabled: Boolean): Boolean = when (key) {
        "traditional" -> config() != null && OpenLessMigrationState.settings { ImeScriptPreference.write(context, enabled) }
        in defaults -> OpenLessMigrationState.settings { prefs.edit().putBoolean(key, enabled).apply() }
        else -> false
    }

    fun scheme(id: String): Boolean {
        val choice = pickerChoices[id] ?: return false
        var saved = false
        OpenLessMigrationState.settings {
            if (config() == null) return@settings
            // The keyboard picker writes layout, scheme and T9 in a single edit.
            ImeKeyboardModeConfig.activate(prefs, choice)
            saved = true
        }
        return saved
    }
    fun penalty(value: Int) = value in penalties && editPro { it.put("penalty", value) }
    fun fuzzy(index: Int, enabled: Boolean) = index in pairs.indices && editPro {
        val mask = it.optInt("fuzzy", 0)
        val bit = 1 shl index
        it.put("fuzzy", if (enabled) mask or bit else mask and bit.inv())
    }
}

@Composable
internal fun KeyboardSchemes(page: Page, onBack: () -> Unit, onFuzzy: () -> Unit, onAdvanced: () -> Unit) {
    val context = LocalContext.current
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    fun t(zh: String, en: String) = if (chinese) zh else en
    val store = remember(context) { SchemePreferences(context) }
    var values by remember(store) { mutableStateOf(store.snapshot()) }
    DisposableEffect(store) {
        val stop = store.observe { values = store.snapshot() }
        onDispose { stop() }
    }
    fun checkSaved(saved: Boolean) {
        if (!saved) {
            values = store.snapshot()
            Toast.makeText(context, t("暂时无法更改设置，请稍后重试", "Settings unchanged. Try again later."), Toast.LENGTH_SHORT).show()
        }
    }
    @Composable
    fun option(key: String, title: String, checked: Boolean = values.flags.getValue(key),
               save: (Boolean) -> Boolean = { store.toggle(key, it) }) {
        val change: (Boolean) -> Unit = { checkSaved(save(it)) }
        OpenLessListRow(title, Modifier.fillMaxWidth().testTag(key).toggleable(checked, role = Role.Switch, onValueChange = change),
            trailing = { OpenLessSwitch(checked, true, Modifier.clearAndSetSemantics {}, change) })
    }
    @Composable
    fun destination(tag: String, title: String, detail: String, action: () -> Unit) {
        OpenLessNavigationRow(title, "$title; $detail", Modifier.fillMaxWidth().testTag(tag), detail, onClick = action)
    }
    val fuzzy = page == Page.IME_FUZZY
    val fuzzyTitle = t("模糊音", "Fuzzy Pinyin")
    val tokens = OpenLessTheme.tokens
    key(page) {
        OpenLessLargeTitlePage(
            title = if (fuzzy) fuzzyTitle else t("输入方案与词库", "Input schemes and dictionaries"),
            modifier = Modifier.fillMaxSize().testTag("keyboard.${page.name}.page"),
            navigationIcon = { OpenLessBackButton(onBack) },
        ) {
            Column(Modifier.fillMaxWidth().navigationBarsPadding(), verticalArrangement = Arrangement.spacedBy(tokens.spacing.section)) {
                if (fuzzy) {
                    SchemeGroup(t("模糊音组", "Sound pairs")) {
                        pairs.forEachIndexed { index, name ->
                            if (index > 0) SchemeDivider()
                            option("ime_fuzzy_$index", name, values.mask and (1 shl index) != 0) { store.fuzzy(index, it) }
                        }
                    }
                    SchemeGroup(t("模糊惩罚", "Fuzzy penalty"), t("数值越高，匹配越保守。", "Higher values make matching more conservative.")) {
                        SchemeChoice(t("惩罚值", "Penalty"), values.penalty, penalties.associateWith { it.toString() }) { checkSaved(store.penalty(it)) }
                    }
                } else {
                    val legacy = if (values.legacy) {
                        val raw = "${values.choice ?: "—"} · ${values.scheme} · T9=${values.t9}"
                        t("旧配置：$raw。当前键盘可能不支持此组合。仅在选择新方案后替换。", "Legacy settings: $raw. This combination may be unsupported. Only choosing a scheme replaces it.")
                    } else null
                    SchemeGroup(t("默认输入", "Default input"), legacy) {
                        SchemeChoice(t("中文方案", "Chinese scheme"), values.selected.orEmpty(), schemes.mapValues { t(it.value.first, it.value.second) }) { checkSaved(store.scheme(it)) }
                        SchemeDivider()
                        option("traditional", t("繁体输出（关：简体）", "Traditional output (off: simplified)"))
                        SchemeDivider()
                        destination("keyboard.IME_FUZZY", fuzzyTitle, t("已开启", "Enabled") + " ${values.enabledCount} / ${pairs.size}", onFuzzy)
                    }
                    SchemeGroup(t("键盘语言模型", "Keyboard language models"), t("L2 预测下一词。L3 在本机连续预测两步，仅显示候选，不自动上屏。", "L2 predicts the next word. L3 generates two steps locally. Suggestions are never inserted automatically.")) {
                        option(ImeModelLayers.LIGHT, t("L2 轻量异步语言模型", "L2 lightweight asynchronous model"))
                        SchemeDivider()
                        option(ImeModelLayers.GENERATE, t("L3 端侧生成模型", "L3 on-device generative model"))
                    }
                    SchemeGroup(t("专业词库", "Specialized dictionaries"), t("内置词表仅用于全拼候选。", "Built-in terms apply only to full Pinyin candidates.")) {
                        ImeLocalTerms.packs.forEachIndexed { index, pack ->
                            if (index > 0) SchemeDivider()
                            option(pack.key, t(pack.zh + "词库", pack.en + " dictionary"))
                        }
                    }
                    SchemeGroup(t("基础拼音词库", "Base Pinyin dictionaries"), t("云候选默认关闭，密码和隐私输入禁用；学习词留在本机。基础词库设置与实验专业方案相互独立。", "Cloud candidates default off and are disabled in password and private fields. Learned terms stay local. Base dictionary settings are independent of experimental schemes.")) {
                        option(WEEKLY, t("每周更新公共词库", "Weekly public dictionary updates"))
                        SchemeDivider()
                        option(CLOUD, t("Google 云候选（发送当前拼音）", "Google cloud candidates (sends current Pinyin)"))
                    }
                    SchemeGroup(t("词库管理", "Dictionary management"), t("随包提供不表示已部署。五笔输入四码后须手动选词。", "Bundled does not mean deployed. Wubi requires explicit selection after four codes.")) {
                        val assets = remember(context) { runCatching { context.assets.list("rime").orEmpty().toSet() }.getOrDefault(emptySet()) }
                        destination("keyboard.schemes.advanced", t("高级词库维护", "Advanced dictionary settings"), t("联系人、万象模型、本地词表与热词", "Contacts, Wanxiang model, local terms and hot words"), onAdvanced)
                        SchemeDivider()
                        OpenLessListRow(t("五笔 86 词库", "Wubi 86 dictionary"), subtitle =
                            if ("wubi86.dict.yaml" in assets) t("已随 APK 提供", "Bundled in APK") else t("未打包", "Not packaged"))
                    }
                }
            }
        }
    }
}

@Composable
private fun <T> SchemeChoice(title: String, current: T, labels: Map<T, String>, choose: (T) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    val label = labels[current] ?: if (LocalConfiguration.current.locales[0].language == "zh") "未识别；请选择" else "Unknown; choose a value"
    OpenLessNavigationRow(title, "$title; $label", Modifier.fillMaxWidth(), label) { expanded = !expanded }
    if (expanded) Column(Modifier.selectableGroup()) {
        labels.forEach { (id, name) ->
            SchemeDivider()
            OpenLessListRow(name, Modifier.fillMaxWidth().selectable(id == current, role = Role.RadioButton) {
                expanded = false
                choose(id)
            }, trailing = {
                if (id == current) BasicText("✓", Modifier.clearAndSetSemantics {}, style = OpenLessTheme.tokens.typography.subhead)
            })
        }
    }
}

@Composable
private fun SchemeGroup(title: String, footer: String? = null, rows: @Composable () -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
        BasicText(title, Modifier.semantics { heading() }, style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) { Column { rows() } }
        if (footer != null) BasicText(footer, style = tokens.typography.footnote.copy(color = tokens.colors.contentSecondary))
    }
}

@Composable
private fun SchemeDivider() {
    Spacer(Modifier.fillMaxWidth().height(1.dp).background(OpenLessTheme.tokens.colors.divider))
}
