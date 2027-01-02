package com.openless.app.mainui.screens

import android.content.res.Configuration
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, qualifiers = "w320dp-h800dp-mdpi")
class NativeSettingsHomeViewTest {
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    @Test fun displayedLocalizedNamesAndAndroidKeywordsAreSearchableWithoutRebuildingRows() {
        val previous = Locale.getDefault()
        try {
            for ((locale, name) in listOf(Locale.SIMPLIFIED_CHINESE to "键盘设置", Locale.US to "Keyboard settings")) {
                Locale.setDefault(locale)
                val opened = mutableListOf<NativeSettingsRoute>()
                val home = NativeSettingsHomeView(RuntimeEnvironment.getApplication(), MainUiTheme.light(), opened::add)
                val rows = all(home).filterIsInstance<MainSettingsRow>()
                home.filter(name)
                assertEquals(1, rows.count { it.visibility == View.VISIBLE })
                rows.single { it.visibility == View.VISIBLE }.performClick()
                assertEquals(Page.KEYBOARD, opened.single().page)
                assertNull(opened.single().parent)
                home.filter("haptic")
                assertEquals(1, rows.count { it.visibility == View.VISIBLE })
                assertTrue(rows.single { it.visibility == View.VISIBLE }.contentDescription.toString().contains("键盘设置") || locale == Locale.US)
                home.filter("unknown-setting-query")
                assertTrue(rows.none { it.visibility == View.VISIBLE })
                home.filter("")
                assertEquals(10, rows.count { it.visibility == View.VISIBLE })
                assertEquals(rows, all(home).filterIsInstance<MainSettingsRow>())
                assertFalse(all(home).filterIsInstance<TextView>().any { it.text.contains("Apple 系统语音") || it.text.contains("完全访问") })
            }
        } finally { Locale.setDefault(previous) }
    }
    @Test fun groupsPlaceHighFrequencyFirstDeviceRemoteTogetherAndDiagnosticsLast() {
        val previous = Locale.getDefault()
        try {
            for (locale in listOf(Locale.SIMPLIFIED_CHINESE, Locale.US)) {
                Locale.setDefault(locale)
                val opened = mutableListOf<NativeSettingsRoute>()
                val home = NativeSettingsHomeView(RuntimeEnvironment.getApplication(), MainUiTheme.light(), opened::add)
                val rows = all(home).filterIsInstance<MainSettingsRow>()
                assertEquals(10, rows.size)
                rows.forEach { it.performClick() }
                // High-frequency keyboard/speech first, account next, system/appearance
                // (INPUT/APPEARANCE) grouped, help/about, diagnostics/developer last.
                assertEquals(listOf(Page.KEYBOARD, Page.CHANNELS, Page.ACCOUNT, Page.INPUT, Page.APPEARANCE, Page.HELP, Page.RELEASE_NOTES, Page.PRIVACY, Page.LICENSE, Page.DEVELOPER), opened.map { it.page })
                // Every destination is a real existing page, no duplicates.
                assertEquals(opened.map { it.page }.distinct(), opened.map { it.page })
                // Group titles in order.
                val titles = all(home).filterIsInstance<MainSettingsGroup>().filter { it.visibility == View.VISIBLE }.map { g ->
                    (g.getChildAt(0) as? TextView)?.text?.toString().orEmpty()
                }
                assertEquals(5, titles.size)
                assertTrue(titles.first().contains(if (locale == Locale.US) "Keyboard" else "输入"))
                assertTrue(titles.last().contains(if (locale == Locale.US) "Diagnostics" else "诊断"))
            }
        } finally { Locale.setDefault(previous) }
    }
    @Test fun chineseAndEnglishKeywordsHitHighFrequencyDeviceRemoteAndDiagnosticsRows() {
        val previous = Locale.getDefault()
        try {
            // query -> expected page (high-frequency, system/appearance, diagnostics-last)
            val cases = listOf(
                "键盘设置" to Page.KEYBOARD, "Keyboard settings" to Page.KEYBOARD,
                "词库" to Page.KEYBOARD, "dictionary" to Page.KEYBOARD,
                "语音设置" to Page.CHANNELS, "Speech settings" to Page.CHANNELS,
                "润色" to Page.CHANNELS, "polishing" to Page.CHANNELS,
                "翻译" to Page.CHANNELS, "translation" to Page.KEYBOARD, // translation keyword also on keyboard row (experimental AI translation alias); speech matched below via polishing
                "权限" to Page.INPUT, "permissions" to Page.INPUT,
                "外接键盘" to Page.INPUT, "external keyboard" to Page.INPUT,
                // Real remote pairing lives under Keyboard settings (IME experiments
                // page, LAN remote microphone pairing row); it must not point to
                // the permissions (INPUT) row or the account row.
                "远程" to Page.KEYBOARD, "remote" to Page.KEYBOARD,
                "配对" to Page.KEYBOARD, "pairing" to Page.KEYBOARD,
                "诊断" to Page.DEVELOPER, "diagnostics" to Page.DEVELOPER,
                "开发者" to Page.DEVELOPER, "developer" to Page.DEVELOPER,
            )
            for (locale in listOf(Locale.SIMPLIFIED_CHINESE, Locale.US)) {
                Locale.setDefault(locale)
                val opened = mutableListOf<NativeSettingsRoute>()
                val home = NativeSettingsHomeView(RuntimeEnvironment.getApplication(), MainUiTheme.light(), opened::add)
                val rows = all(home).filterIsInstance<MainSettingsRow>()
                for ((query, expected) in cases) {
                    opened.clear()
                    home.filter(query)
                    val visible = rows.filter { it.visibility == View.VISIBLE }
                    assertTrue("$query ($locale) should match at least one row", visible.isNotEmpty())
                    visible.forEach { it.performClick() }
                    assertTrue("$query ($locale) expected $expected in ${opened.map { it.page }}", expected in opened.map { it.page })
                }
                home.filter("")
                assertEquals(10, rows.count { it.visibility == View.VISIBLE })
            }
        } finally { Locale.setDefault(previous) }
    }
    @Test fun remoteAndPairingQueriesUniquelyHitKeyboardSettingsNotAccountOrPermissions() {
        val previous = Locale.getDefault()
        try {
            for (locale in listOf(Locale.SIMPLIFIED_CHINESE, Locale.US, Locale.JAPANESE)) {
                Locale.setDefault(locale)
                val opened = mutableListOf<NativeSettingsRoute>()
                val home = NativeSettingsHomeView(RuntimeEnvironment.getApplication(), MainUiTheme.light(), opened::add)
                val rows = all(home).filterIsInstance<MainSettingsRow>()
                for (query in listOf("远程", "配对", "remote", "pairing")) {
                    opened.clear()
                    home.filter(query)
                    val visible = rows.filter { it.visibility == View.VISIBLE }
                    assertEquals("$query ($locale) should uniquely hit one row", 1, visible.size)
                    visible.single().performClick()
                    assertEquals("$query ($locale) should open keyboard settings",
                        Page.KEYBOARD, opened.single().page)
                }
                // Account (ACCOUNT) and permissions (INPUT) rows must never match remote terms.
                home.filter("")
                assertEquals(rows.size, rows.count { it.visibility == View.VISIBLE })
            }
        } finally { Locale.setDefault(previous) }
    }
    @Test fun narrowLargeFontLayoutKeepsRowsAndFootersInsideTheirGroupsAndHidesOrphanSeparators() {
        val context = RuntimeEnvironment.getApplication().let { app -> app.createConfigurationContext(Configuration(app.resources.configuration).apply { fontScale = 2f }) }
        val home = NativeSettingsHomeView(context, MainUiTheme.dark(), {})
        home.measure(View.MeasureSpec.makeMeasureSpec(288, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED))
        home.layout(0, 0, 288, home.measuredHeight)
        for (row in all(home).filterIsInstance<MainSettingsRow>()) {
            assertTrue(row.height >= context.dp(52))
            assertTrue(row.width <= 288)
            for (label in all(row).filterIsInstance<TextView>()) {
                assertTrue(label.right <= (label.parent as View).width)
                assertTrue(label.bottom <= (label.parent as View).height)
            }
        }
        home.filter("haptic")
        val group = all(home).filterIsInstance<MainSettingsGroup>().single { it.visibility == View.VISIBLE }
        val controls = (0 until group.rows.childCount).map { group.rows.getChildAt(it) }
        assertEquals(1, controls.count { it is MainSettingsRow && it.visibility == View.VISIBLE })
        assertTrue(controls.filter { it !is MainSettingsRow }.all { it.visibility == View.GONE })
    }
}
