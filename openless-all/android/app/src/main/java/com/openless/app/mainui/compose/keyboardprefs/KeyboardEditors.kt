package com.openless.app.mainui.compose.keyboardprefs

import android.content.Intent
import android.widget.Toast
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.openless.app.ImeContactsActivity
import com.openless.app.ImeLocalTerms
import com.openless.app.ImeToolbarConfig
import com.openless.app.OpenLessLocalMigrationActivity
import com.openless.app.OpenLessMigrationState
import com.openless.app.imeOptions
import com.openless.app.mainui.components.MainUiTheme
import com.openless.app.mainui.compose.designsystem.*
import com.openless.app.mainui.screens.WanxiangModelCard

private val englishTools = mapOf(
    "camera" to "Camera input", "symbols" to "Symbols", "polish" to "AI polish",
    "translation" to "Translate", "computer" to "Type on computer", "settings" to "Keyboard settings",
    "kaomoji" to "Kaomoji", "numbers" to "Numbers", "language" to "Chinese / English",
    "clipboard" to "Clipboard", "modes" to "Keyboards", "floating" to "Floating keyboard",
    "onehand" to "One-handed mode", "handwriting" to "Handwriting", "system" to "System keyboard",
    "dictation" to "Voice input",
)

@Composable
internal fun KeyboardEditors(toolbar: Boolean, onBack: () -> Unit) {
    val context = LocalContext.current
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    fun t(zh: String, en: String) = if (chinese) zh else en
    val prefs = remember(context) {
        OpenLessMigrationState.attach(context)
        context.imeOptions()
    }
    fun notifyUser(message: String) = Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
    fun save(write: () -> Unit): Boolean = OpenLessMigrationState.settings(write).also {
        if (!it) notifyUser(t("正在恢复配置，未更改设置", "Restore in progress; settings unchanged"))
    }
    val tokens = OpenLessTheme.tokens
    val custom = t("导入本地词表", "Import local terms")
    val hot = t("更新热词", "Update hot words")
    var editing by remember(toolbar) { mutableStateOf<String?>(null) }
    val termKey = editing
    val title = when {
        toolbar -> t("自定义工具栏", "Customize toolbar")
        termKey == ImeLocalTerms.CUSTOM -> custom
        termKey == ImeLocalTerms.HOT -> hot
        else -> t("高级词库维护", "Advanced dictionary settings")
    }
    fun back() { if (editing != null) editing = null else onBack() }
    key(toolbar, termKey) {
        OpenLessLargeTitlePage(title = title, modifier = Modifier.fillMaxSize().imePadding(),
            navigationIcon = { OpenLessBackButton(::back) }) {
            Column(Modifier.fillMaxWidth().navigationBarsPadding(), verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
                if (toolbar) {
                    var order by remember(prefs) { mutableStateOf(ImeToolbarConfig.order(prefs)) }
                    var slots by remember(prefs) { mutableStateOf(ImeToolbarConfig.slots(prefs)) }
                    val visible = slots.filterNotNull()
                    val max = ImeToolbarConfig.MAX_VISIBLE
                    BasicText(slots.joinToString("  ·  ") { id ->
                        if (id == null) t("空槽", "Empty") else {
                            val zh = ImeToolbarConfig.labels.getValue(id)
                            t(zh, englishTools[id] ?: zh)
                        }
                    }, style = tokens.typography.footnote.copy(color = tokens.colors.contentSecondary))
                    OpenLessSemanticButton(t("保存", "Save") + "  ${visible.size} / $max", modifier = Modifier.fillMaxWidth(), onClick = {
                        if (save {
                            ImeToolbarConfig.saveSlots(prefs, slots, order)
                        }) onBack()
                    })
                    OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
                        Column {
                            order.forEachIndexed { index, id ->
                                key(id) {
                                    val zh = ImeToolbarConfig.labels.getValue(id)
                                    val label = t(zh, englishTools[id] ?: zh)
                                    val checked = id in visible
                                    val enabled = checked || visible.size < max
                                    val toggle: (Boolean) -> Unit = { show ->
                                        slots = ImeToolbarConfig.toggle(slots, id, show)
                                        val pinned = slots.filterNotNull()
                                        order = pinned + order.filterNot { it in pinned }
                                    }
                                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                        OpenLessListRow(label, Modifier.weight(1f).testTag("ime-toolbar-$id")
                                            .toggleable(checked, enabled, Role.Switch, toggle), trailing = {
                                            OpenLessSwitch(checked, enabled, Modifier.clearAndSetSemantics {}, toggle)
                                        })
                                        for (delta in listOf(-1, 1)) {
                                            val action = if (delta < 0) t("上移", "Move up") else t("下移", "Move down")
                                            OpenLessSemanticButton(if (delta < 0) "↑" else "↓",
                                                OpenLessComponentState(enabled = index + delta in order.indices, contentDescription = "$action $label"),
                                                Modifier.width(48.dp), onClick = {
                                                    val from = order.indexOf(id)
                                                    if (from + delta in order.indices) order = order.toMutableList().apply {
                                                        java.util.Collections.swap(this, from, from + delta)
                                                        val pinned = filter { it in slots }.iterator()
                                                        slots = slots.map { if (it == null) null else pinned.next() }
                                                    }
                                                })
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else if (termKey != null) {
                    var draft by remember(prefs) { mutableStateOf(prefs.getStringSet(termKey, emptySet()).orEmpty().sorted().joinToString("\n")) }
                    BasicText(t("每行输入小写全拼、空格和汉字，如 shujuku 数据库。最多 500 条，保存替换当前列表，留空清除。",
                        "One lowercase Pinyin code and Chinese term per line, e.g. shujuku 数据库. Up to 500. Save replaces this list; empty clears it."),
                        style = tokens.typography.footnote.copy(color = tokens.colors.contentSecondary))
                    OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
                        BasicTextField(draft, { draft = it }, Modifier.fillMaxWidth().padding(16.dp).semantics { contentDescription = title },
                            minLines = 4, maxLines = 10, cursorBrush = SolidColor(tokens.colors.contentPrimary),
                            textStyle = tokens.typography.body.copy(color = tokens.colors.contentPrimary))
                    }
                    OpenLessSemanticButton(t("保存到本机", "Save locally"), modifier = Modifier.fillMaxWidth(), onClick = {
                        val rows = runCatching { ImeLocalTerms.parse(draft) }.getOrNull()
                        if (rows == null) notifyUser(t("格式或数量有误，原词表未修改", "Invalid list; previous terms unchanged"))
                        else if (save { prefs.edit().putStringSet(termKey, rows).apply() }) editing = null
                    })
                } else {
                    fun launch(type: Class<*>) {
                        runCatching { context.startActivity(Intent(context, type)) }.onFailure {
                            notifyUser(t("无法打开此页面", "Could not open page"))
                        }
                    }
                    OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
                        Column {
                            val contacts = t("联系人本地词库管理", "Local contact dictionary")
                            OpenLessNavigationRow(contacts, contacts, Modifier.fillMaxWidth(), t("授权导入 · 不上传", "Explicit import · local only"),
                                onClick = { launch(ImeContactsActivity::class.java) })
                            OpenLessNavigationRow(custom, custom, Modifier.fillMaxWidth(), t("粘贴或编辑", "Paste or edit"), onClick = { editing = ImeLocalTerms.CUSTOM })
                            OpenLessNavigationRow(hot, hot, Modifier.fillMaxWidth(), t("本地热词表", "Local hot list"), onClick = { editing = ImeLocalTerms.HOT })
                            val backup = t("本地配置备份与恢复", "Local backup and restore")
                            OpenLessNavigationRow(backup, backup, Modifier.fillMaxWidth(), t("迁移全部可迁移配置", "All transferable settings"),
                                onClick = { launch(OpenLessLocalMigrationActivity::class.java) })
                        }
                    }
                    AndroidView(factory = { WanxiangModelCard(it, MainUiTheme.from(it)) }, modifier = Modifier.fillMaxWidth())
                }
            }
        }
    }
}
