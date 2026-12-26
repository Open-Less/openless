package com.openless.app.mainui.compose.keyboardprefs

import android.content.Context
import android.content.SharedPreferences
import android.net.Uri
import android.widget.Toast
import androidx.activity.findViewTreeOnBackPressedDispatcherOwner
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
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
import java.io.ByteArrayOutputStream
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.withContext
import org.json.JSONObject

private const val PRO = "ime_actor_pro"
private const val CHOICE = "ime_keyboard_choice"
private const val WEEKLY = "public_dictionary_updates"
// No cloud-pinyin switch: nativeCloudPinyin is an unavailable stub (throws,
// sends nothing), so the former CLOUD option only flipped a dead pref.
private val defaults = mapOf(ImeModelLayers.LIGHT to true, ImeModelLayers.GENERATE to false,
    WEEKLY to true) + ImeLocalTerms.packs.associate { it.key to false }
private val pairs = listOf("z / zh", "c / ch", "s / sh", "l / n", "f / h", "an / ang", "en / eng", "in / ing", "ian / iang", "uan / uang")
private val penalties = listOf(100, 400, 800, 1600, 3200, 5000)
private val pickerChoices = mapOf("full" to "pinyin26", "flypy" to "double", "wubi86" to "wubi", "t9" to "pinyin9")
private val schemes = mapOf(
    "full" to ("全拼" to "Full Pinyin"), "flypy" to ("小鹤双拼" to "Flypy"),
    "wubi86" to ("五笔 86" to "Wubi 86"), "t9" to ("九宫格 T9" to "T9 keypad"),
)
private const val PACK_IMPORT_LIMIT_BYTES = 65536
private val packImportMutex = Mutex()

private data class OptionalPackUiState(val enabled: Boolean, val count: Int)

private fun optionalPackState(prefs: SharedPreferences): Map<String, OptionalPackUiState> =
    ImeLocalTerms.optionalPacks.associate { pack ->
        pack.id to OptionalPackUiState(
            enabled = runCatching { ImeLocalTerms.packEnabled(prefs, pack.id) }.getOrDefault(false),
            count = runCatching { ImeLocalTerms.packCount(prefs, pack.id) }.getOrDefault(0),
        )
    }

// Bounded stream read for a picker-returned content URI only. Never reads a
// private path, never takes a persistent URI permission, and never buffers
// more than PACK_IMPORT_LIMIT_BYTES. Error texts stay internal and generic.
private fun readOptionalPack(context: Context, uri: Uri): ByteArray {
    val stream = context.contentResolver.openInputStream(uri)
        ?: throw IllegalArgumentException("pack file unavailable")
    stream.use { input ->
        val out = ByteArrayOutputStream(PACK_IMPORT_LIMIT_BYTES)
        val buffer = ByteArray(8192)
        var total = 0
        while (true) {
            val read = input.read(buffer)
            if (read < 0) break
            total += read
            if (total > PACK_IMPORT_LIMIT_BYTES) throw IllegalArgumentException("pack file too large")
            out.write(buffer, 0, read)
        }
        return out.toByteArray()
    }
}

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

    // Master switch: turning fuzzy Pinyin off clears only the known pair bits;
    // unknown bits and every other key stay untouched (see KeyboardSchemesTest).
    fun fuzzyAll(enabled: Boolean) = editPro {
        val mask = it.optInt("fuzzy", 0)
        val known = (1 shl pairs.size) - 1
        it.put("fuzzy", if (enabled) mask or known else mask and known.inv())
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
                    // Master switch first; the ten pair rows and penalty only appear
                    // while it is on, so the page opens as a single row. There is no
                    // separate persisted master key: mask != 0 is the on state, and
                    // turning it back on restores all pairs.
                    var lastMask by rememberSaveable { mutableStateOf<Int?>(null) }
                    val fuzzyOn = values.enabledCount > 0
                    SchemeGroup(t("模糊拼音", "Fuzzy Pinyin"), t("关闭后不再匹配易混发音；再次开启恢复上次选择，无记录时恢复全部组合。", "When off, confusable sounds no longer match. Turning it back on restores your last selection, or all pairs if none was saved.")) {
                        option("ime_fuzzy_all", t("模糊拼音", "Fuzzy Pinyin"), fuzzyOn) { next ->
                            val saved = if (next) {
                                val restore = lastMask?.takeIf { it and ((1 shl pairs.size) - 1) != 0 }
                                    ?: ((1 shl pairs.size) - 1)
                                var ok = true
                                for (index in pairs.indices) {
                                    val want = restore and (1 shl index) != 0
                                    val have = values.mask and (1 shl index) != 0
                                    if (want != have) ok = store.fuzzy(index, want) && ok
                                }
                                ok
                            } else {
                                lastMask = values.mask
                                store.fuzzyAll(false)
                            }
                            saved
                        }
                        if (fuzzyOn) {
                            SchemeDivider()
                            pairs.forEachIndexed { index, name ->
                                if (index > 0) SchemeDivider()
                                option("ime_fuzzy_$index", name, values.mask and (1 shl index) != 0) { store.fuzzy(index, it) }
                            }
                            SchemeDivider()
                            SchemeChoice(t("惩罚值（越高越保守）", "Penalty (higher is more conservative)"), values.penalty, penalties.associateWith { it.toString() }) { checkSaved(store.penalty(it)) }
                        }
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
                    SchemeGroup(t("语言模型", "Language models"), t("L2 预测下一词。L3 在本机连续预测两步，仅显示候选，不自动上屏。", "L2 predicts the next word. L3 generates two steps locally. Suggestions are never inserted automatically.")) {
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
                    OptionalPackImportSection(t = ::t)
                    // One dictionary group: weekly updates, the advanced maintenance
                    // page, and the bundled-Wubi status line (previously two groups
                    // with a single row each advertising the same destination).
                    SchemeGroup(t("词库与更新", "Dictionaries and updates"), t("学习词留在本机。基础词库设置与实验专业方案相互独立。五笔输入四码后须手动选词。", "Learned terms stay local. Base dictionary settings are independent of experimental schemes. Wubi requires explicit selection after four codes.")) {
                        option(WEEKLY, t("每周更新公共词库", "Weekly public dictionary updates"))
                        SchemeDivider()
                        destination("keyboard.schemes.advanced", t("高级词库维护", "Advanced dictionary settings"), t("联系人、万象模型、本地词表与热词", "Contacts, Wanxiang model, local terms and hot words"), onAdvanced)
                        SchemeDivider()
                        val assets = remember(context) { runCatching { context.assets.list("rime").orEmpty().toSet() }.getOrDefault(emptySet()) }
                        OpenLessListRow(t("五笔 86 词库", "Wubi 86 dictionary"), subtitle =
                            if ("wubi86.dict.yaml" in assets) t("已随 APK 提供", "Bundled in APK") else t("未打包", "Not packaged"))
                    }
                }
            }
        }
    }
}

/**
 * Optional downloaded packs from the shared catalog beside the built-in packs.
 * Import goes through the system file picker (TSV or text, <= 65536 bytes,
 * read on IO); no persistent URI permission is taken, the file is processed
 * locally only, and a failure never overwrites an existing pack. Original file
 * text is never shown in UI or logs. Each pack has its own switch and count,
 * backed by the same SharedPreferences as ImeLocalTerms.packs (imeOptions()).
 */
@Composable
private fun OptionalPackImportSection(
    t: (String, String) -> String,
) {
    val context = LocalContext.current
    val appContext = remember(context) { context.applicationContext }
    val prefs = remember(appContext) { appContext.imeOptions() }
    val scope = rememberCoroutineScope()
    var states by remember(prefs) { mutableStateOf(optionalPackState(prefs)) }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var pendingPack by rememberSaveable { mutableStateOf<String?>(null) }
    val currentPending = rememberUpdatedState(pendingPack)
    val currentBusy = rememberUpdatedState(busy)

    fun refresh() { states = optionalPackState(prefs) }
    DisposableEffect(prefs) {
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (key == null || key.startsWith("ime_pack_")) refresh()
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        onDispose { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }
    fun togglePack(id: String, enabled: Boolean) {
        if (busy) return
        var applied = false
        val ran = OpenLessMigrationState.settings {
            applied = runCatching { ImeLocalTerms.setPackEnabled(prefs, id, enabled) }.isSuccess
        }
        if (!ran || !applied) {
            message = t("暂时无法更改设置，请稍后重试", "Settings unchanged. Try again later.")
        }
        refresh()
    }

    val owner = LocalView.current.findViewTreeOnBackPressedDispatcherOwner() as? ActivityResultRegistryOwner
    val launcherKey = rememberSaveable { "openless.optional_pack.${UUID.randomUUID()}" }
    var pickerLaunch by remember { mutableStateOf<((Array<String>) -> Unit)?>(null) }
    DisposableEffect(owner, launcherKey, prefs) {
        fun reject() {
            pendingPack = null
            message = t("导入失败，未更改现有词包。", "Import failed. Existing pack unchanged.")
            refresh()
        }
        val launcher = owner?.activityResultRegistry?.register(
            launcherKey,
            ActivityResultContracts.OpenDocument(),
        ) { uri ->
            val packId = currentPending.value ?: return@register
            if (uri == null) { pendingPack = null; return@register }
            if (uri.scheme != "content" || currentBusy.value) { reject(); return@register }
            scope.launch {
                if (!packImportMutex.tryLock()) { reject(); return@launch }
                busy = true
                message = null
                try {
                    val bytes = withContext(Dispatchers.IO) { readOptionalPack(appContext, uri) }
                    // The file header must match the pack selected before opening the picker.
                    val headerId = withContext(Dispatchers.IO) {
                        String(bytes, Charsets.UTF_8).lineSequence().firstOrNull()
                            ?.removeSuffix("\r")?.split("\t")?.getOrNull(1)
                    }
                    check(headerId == packId) { "pack file does not match the selected pack" }
                    val count = withContext(Dispatchers.IO) {
                        var installed = -1
                        val ran = OpenLessMigrationState.settings {
                            installed = ImeLocalTerms.installPack(prefs, bytes)
                        }
                        if (!ran) throw IllegalStateException("settings unavailable")
                        installed
                    }
                    if (count <= 0) throw IllegalArgumentException("pack has no entries")
                    message = t("已导入 $count 条。", "Imported $count entries.")
                    refresh()
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                    reject()
                } finally {
                    pendingPack = null
                    busy = false
                    packImportMutex.unlock()
                }
            }
        }
        pickerLaunch = launcher?.let { registered -> { mime: Array<String> -> registered.launch(mime) } }
        onDispose {
            launcher?.unregister()
            pickerLaunch = null
        }
    }

    // Import taps: choose the pack first, then open the system picker.
    fun importPack(id: String) {
        if (busy) return
        pendingPack = id
        message = null
        val launch = pickerLaunch
        if (launch == null) {
            pendingPack = null
            message = t("导入失败，未更改现有词包。", "Import failed. Existing pack unchanged.")
            return
        }
        try {
            launch(arrayOf("text/tab-separated-values", "text/plain"))
        } catch (_: Exception) {
            pendingPack = null
            message = t("导入失败，未更改现有词包。", "Import failed. Existing pack unchanged.")
        }
    }

    SchemeGroup(
        t("可选下载词包", "Optional downloaded packs"),
        t(
            "仅从文件导入 TSV 或 txt（最大 65536 字节），文件仅在本机处理，不上传；不长期保存文件权限，导入失败不会覆盖现有词包。",
            "Import a TSV or text file (max 65536 bytes). Files are processed locally only and are not uploaded. No persistent file permission is kept, and a failed import never overwrites an existing pack.",
        ),
    ) {
        var installedOnly by rememberSaveable { mutableStateOf(false) }
        var expandedCategory by rememberSaveable { mutableStateOf<String?>(null) }
        val installedCount = states.values.count { it.count > 0 }
        OpenLessListRow(
            t("仅看已安装（$installedCount）", "Installed only ($installedCount)"),
            Modifier.fillMaxWidth().testTag("optional_pack.installed")
                .toggleable(installedOnly, role = Role.Switch) { installedOnly = it },
            trailing = {
                OpenLessSwitch(installedOnly, true, Modifier.clearAndSetSemantics {}) { installedOnly = it }
            },
        )
        val visiblePacks = if (installedOnly) {
            ImeLocalTerms.optionalPacks.filter { (states[it.id]?.count ?: 0) > 0 }
        } else {
            ImeLocalTerms.OptionalPackCategory.values().forEach { category ->
                val categoryPacks = ImeLocalTerms.optionalPacks.filter { it.category == category }
                val installed = categoryPacks.count { (states[it.id]?.count ?: 0) > 0 }
                val expanded = expandedCategory == category.name
                SchemeDivider()
                OpenLessListRow(
                    t(category.zh, category.en),
                    Modifier.fillMaxWidth().testTag("optional_pack.category.${category.name}")
                        .clickable(role = Role.Button) {
                            expandedCategory = if (expanded) null else category.name
                        },
                    subtitle = t(
                        "${categoryPacks.size} 个词包 · 已安装 $installed · ${if (expanded) "收起" else "展开"}",
                        "${categoryPacks.size} packs · $installed installed · ${if (expanded) "Collapse" else "Expand"}",
                    ),
                )
            }
            ImeLocalTerms.optionalPacks.filter { it.category.name == expandedCategory }
        }
        if (installedOnly && visiblePacks.isEmpty()) {
            SchemeDivider()
            OpenLessListRow(t("尚未安装词包，请关闭筛选后选择分类导入。", "No installed packs. Turn off the filter and choose a category to import."))
        }
        visiblePacks.forEach { pack ->
            SchemeDivider()
            val id = pack.id
            val state = states[id] ?: OptionalPackUiState(false, 0)
            val title = t(pack.zh + "词包", pack.en + " pack")
            val subtitle = if (state.count > 0)
                t("已导入 ${state.count} 条", "${state.count} entries imported")
            else
                t("尚未导入词条", "No entries imported")
            OpenLessListRow(
                title,
                Modifier.fillMaxWidth().testTag("optional_pack.$id")
                    .toggleable(state.enabled, enabled = !busy, role = Role.Switch) { change ->
                        togglePack(id, change)
                    },
                subtitle = subtitle,
                trailing = {
                    OpenLessSwitch(state.enabled, !busy, Modifier.clearAndSetSemantics {}) { change ->
                        togglePack(id, change)
                    }
                },
            )
            SchemeDivider()
            OpenLessListRow(
                t("从下载文件导入", "Import from downloaded file"),
                Modifier.fillMaxWidth().testTag("optional_pack.$id.import")
                    .clickable(enabled = !busy, role = Role.Button) { importPack(id) },
                subtitle = subtitle,
            )
        }
        if (busy) {
            SchemeDivider()
            OpenLessListRow(t("正在导入…", "Importing…"), Modifier.fillMaxWidth(), enabled = false)
        }
        val current = message
        if (current != null) {
            SchemeDivider()
            OpenLessListRow(current, Modifier.fillMaxWidth(), enabled = false)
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
