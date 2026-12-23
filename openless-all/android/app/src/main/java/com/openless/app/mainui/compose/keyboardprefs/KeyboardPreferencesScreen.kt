package com.openless.app.mainui.compose.keyboardprefs

import android.widget.Toast
import com.openless.app.NativeKeyboardSettingsActivity.Destination
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.ui.Alignment
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessBackButton
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessLargeTitlePage
import com.openless.app.mainui.compose.designsystem.OpenLessListRow
import com.openless.app.mainui.compose.designsystem.OpenLessNavigationRow
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessSwitch
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.navigation.NativeSettingsRoute
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page

@Composable
internal fun KeyboardPreferencesScreen(onBack: () -> Unit, onOpen: (NativeSettingsRoute.Page) -> Unit, section: Destination = Destination.Home, onComputer: () -> Unit) {
    val context = LocalContext.current
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    fun t(zh: String, en: String) = if (chinese) zh else en
    val preferences = remember(context) { KeyboardPreferences(context) }
    var values by remember(preferences) { mutableStateOf(preferences.snapshot()) }
    DisposableEffect(preferences) {
        val unsubscribe = preferences.observe { values = preferences.snapshot() }
        onDispose { unsubscribe() }
    }

    @Composable
    fun option(id: KeyboardOption, title: String, subtitle: String? = null) {
        val checked = values.getValue(id)
        val enabled = !id.shortcut || values.getValue(KeyboardOption.Hardware)
        val change: (Boolean) -> Unit = { next ->
            if (!preferences.set(id, next)) {
                values = preferences.snapshot()
                Toast.makeText(context, t("暂时无法更改设置，请稍后重试", "Settings unchanged. Try again later."), Toast.LENGTH_SHORT).show()
            }
        }
        OpenLessListRow(
            title = title,
            subtitle = subtitle,
            enabled = enabled,
            modifier = Modifier.fillMaxWidth().testTag(id.key)
                .toggleable(checked, enabled, Role.Switch, change),
            trailing = {
                // The entire row is one accessible switch, including its label and explanation.
                OpenLessSwitch(checked, enabled, Modifier.clearAndSetSemantics {}, change)
            },
        )
    }

    @Composable
    fun destination(page: Page, title: String, subtitle: String) {
        OpenLessNavigationRow(title, "$title; $subtitle", Modifier.fillMaxWidth().testTag("keyboard.${page.name}"), subtitle) {
            onOpen(page)
        }
    }

    OpenLessLargeTitlePage(
        title = when (section) {
            Destination.Hardware -> t("外接键盘", "External keyboard")
            Destination.Typing -> t("打字习惯", "Typing habits")
            else -> t("键盘设置", "Keyboard settings")
        },
        modifier = Modifier.fillMaxSize().testTag("keyboard.preferences"),
        navigationIcon = { OpenLessBackButton(onBack) },
    ) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding(), verticalArrangement = Arrangement.spacedBy(OpenLessTheme.tokens.spacing.section)) {
            if (section == Destination.Typing) {
                // Intentionally not saved: this is a local scratch field, not a preference.
                // Aligned with Harmony SettingsTypingTest: blank box only, ephemeral
                // (remember, dropped by the per-destination SaveableStateProvider on
                // leave), focus + clear affordances, privacy caption. No save/send.
                var trial by remember { mutableStateOf("") }
                val trialFocus = remember { FocusRequester() }
                val keyboard = LocalSoftwareKeyboardController.current
                // MochiTextField forwards the caller modifier to its outer Column, which has no
                // focus target of its own, so a FocusRequester attached there cannot reach the
                // inner BasicTextField ("聚焦试打" silently focused the button itself). The trial
                // field therefore carries the requester directly; styling mirrors the text field
                // tokens and the 512-char cap/counter are enforced here.
                fun focusTrial() {
                    trialFocus.requestFocus()
                    keyboard?.show()
                }
                Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        BasicText(
                            t("空白试打", "Blank typing test"),
                            Modifier.weight(1f),
                            style = OpenLessTheme.tokens.typography.body.copy(fontWeight = FontWeight.Medium),
                        )
                        OpenLessSemanticButton(
                            label = t("聚焦试打", "Focus"),
                            state = OpenLessComponentState(),
                            modifier = Modifier.testTag("keyboard.typing.trial.focus"),
                            onClick = { focusTrial() },
                        )
                    }
                    OpenLessGlassSurface(Modifier.fillMaxWidth()) {
                        Box(Modifier.fillMaxWidth().heightIn(min = 96.dp).padding(14.dp)) {
                            if (trial.isEmpty()) {
                                BasicText(
                                    t("点这里试打（本地空白框，不保存、不发送）", "Try typing here (local blank box, not saved or sent)"),
                                    Modifier.clearAndSetSemantics { },
                                    style = OpenLessTheme.tokens.typography.body.copy(color = OpenLessTheme.tokens.colors.contentSecondary),
                                )
                            }
                            BasicTextField(
                                value = trial,
                                onValueChange = { trial = it.take(512) },
                                modifier = Modifier.fillMaxWidth()
                                    .focusRequester(trialFocus).testTag("keyboard.typing.trial"),
                                textStyle = OpenLessTheme.tokens.typography.body.copy(color = OpenLessTheme.tokens.colors.contentPrimary),
                                cursorBrush = SolidColor(OpenLessTheme.tokens.colors.contentPrimary),
                            )
                        }
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        BasicText(
                            t("退出清空 · 不保存 · 不发送 · 不联网", "Cleared on exit · not saved · not sent · offline"),
                            Modifier.weight(1f),
                            style = OpenLessTheme.tokens.typography.footnote.copy(color = OpenLessTheme.tokens.colors.contentSecondary),
                        )
                        BasicText(
                            "${trial.length} / 512",
                            style = OpenLessTheme.tokens.typography.footnote.copy(color = OpenLessTheme.tokens.colors.contentSecondary),
                        )
                        OpenLessSemanticButton(
                            label = t("清空试打", "Clear"),
                            state = OpenLessComponentState(enabled = trial.isNotEmpty()),
                            modifier = Modifier.testTag("keyboard.typing.trial.clear"),
                            onClick = { trial = ""; focusTrial() },
                        )
                    }
                }
            }
            // Home stays a one-screen hub: the two switches people flip most, then
            // navigation. Full English/spacing options live on the Typing page and
            // the external-keyboard options on their own page below, so no option
            // is listed twice on one page.
            if (section == Destination.Home) Group(t("常用设置", "Quick settings")) {
                option(KeyboardOption.Suggestions, t("英文单词提示", "Word suggestions"))
                Divider()
                option(KeyboardOption.DoubleSpace, t("双击空格插入句号", "Double-space for a period"))
                Divider()
                destination(Page.IME_APPEARANCE, t("外观与布局", "Appearance and layout"),
                    t("键盘高度、数字行、单手模式", "Height, number row and one-handed mode"))
                Divider()
                destination(Page.IME_FEEDBACK, t("按键反馈与手势", "Key feedback and gestures"),
                    t("震动、滑行输入、手写", "Vibration, glide typing and handwriting"))
                Divider()
                destination(Page.IME_SCHEMES, t("输入方案与词库", "Input schemes and dictionaries"),
                    t("拼音、五笔、模糊音、本地词库", "Pinyin, Wubi, fuzzy Pinyin and local terms"))
                Divider()
                val computer = t("连接电脑", "Connect to computer")
                OpenLessNavigationRow(computer, computer, Modifier.fillMaxWidth(), t("配对与输入到电脑", "Pair and send text"), onClick = onComputer)
            }
            if (section != Destination.Hardware) Group(t("验证码", "Verification codes")) {
                val label = t("短信验证码提示", "SMS code suggestions")
                OpenLessNavigationRow(label, label, Modifier.fillMaxWidth().testTag("keyboard.smsConsent"),
                    t("仅提示新短信中的验证码，点击填入", "New messages only. Tap a code to fill it.")) {
                    val granted = context.checkSelfPermission(android.Manifest.permission.RECEIVE_SMS) == android.content.pm.PackageManager.PERMISSION_GRANTED
                    val intent = if (granted) android.content.Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        android.net.Uri.parse("package:${context.packageName}"))
                    else android.content.Intent(context, com.openless.app.ImeSmsConsentActivity::class.java)
                    runCatching { context.startActivity(intent) }.onFailure {
                        Toast.makeText(context, t("暂时无法打开短信授权", "Can't open SMS permissions"), Toast.LENGTH_SHORT).show()
                    }
                }
            }
            if (section == Destination.Typing) Group(t("英文与自动排版", "English and automatic spacing")) {
                option(KeyboardOption.Suggestions, t("英文单词提示", "Word suggestions"))
                Divider()
                option(KeyboardOption.Capitalize, t("英文句首自动大写", "Capitalize sentences"))
                Divider()
                option(KeyboardOption.DoubleSpace, t("双击空格插入句号", "Double-space for a period"))
                Divider()
                option(KeyboardOption.SpaceLetters, t("中英自动空格", "Space between Chinese and English"))
                Divider()
                option(KeyboardOption.SpaceDigits, t("中数自动空格", "Space between Chinese and numbers"))
            }
            if (section != Destination.Typing) Group(t("外接键盘", "External keyboard"), t("关闭后由系统和应用处理按键，快捷键选择会保留。",
                "When off, the system and apps handle key presses. Your shortcut choices are saved.")) {
                option(KeyboardOption.Hardware, t("用 OpenLess 处理外接键盘输入", "Use OpenLess for external keyboards"))
                // Shortcut rows only appear while the master switch is on, so the
                // page opens with a single row instead of five greyed-out ones.
                // Choices are kept in preferences and restored when re-enabled.
                if (values.getValue(KeyboardOption.Hardware)) {
                    Divider()
                    option(KeyboardOption.Shift, t("单按 Shift 切换中英文", "Tap Shift to switch languages"))
                    Divider()
                    option(KeyboardOption.CtrlSpace, t("Ctrl + 空格切换中英文", "Ctrl + Space to switch languages"))
                    Divider()
                    option(KeyboardOption.Voice, t("语音快捷键", "Voice shortcuts"), t("F4、Ctrl+Shift+V 或语音键", "F4, Ctrl+Shift+V or Voice key"))
                    Divider()
                    option(KeyboardOption.NumberPad, t("数字小键盘选词", "Select candidates with the number pad"))
                }
            }
        }
    }
}

@Composable
private fun Group(title: String, footer: String? = null, rows: @Composable () -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
        BasicText(title, Modifier.semantics { heading() }, style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) { Column { rows() } }
        if (footer != null) BasicText(footer, style = tokens.typography.footnote.copy(color = tokens.colors.contentSecondary))
    }
}

@Composable
private fun Divider() {
    Spacer(Modifier.fillMaxWidth().height(1.dp).background(OpenLessTheme.tokens.colors.divider))
}
