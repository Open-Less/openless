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
            for ((locale, name) in listOf(Locale.SIMPLIFIED_CHINESE to "输入法与悬浮球", Locale.US to "Keyboard and floating overlay")) {
                Locale.setDefault(locale)
                val opened = mutableListOf<NativeSettingsRoute>()
                val home = NativeSettingsHomeView(RuntimeEnvironment.getApplication(), MainUiTheme.light(), opened::add)
                val rows = all(home).filterIsInstance<MainSettingsRow>()
                home.filter(name)
                assertEquals(1, rows.count { it.visibility == View.VISIBLE })
                rows.single { it.visibility == View.VISIBLE }.performClick()
                assertEquals(Page.INPUT, opened.single().page)
                assertNull(opened.single().parent)
                home.filter("Sherpa")
                assertEquals(1, rows.count { it.visibility == View.VISIBLE })
                assertTrue(rows.single { it.visibility == View.VISIBLE }.contentDescription.toString().contains("语音模型") || locale == Locale.US)
                home.filter("unknown-setting-query")
                assertTrue(rows.none { it.visibility == View.VISIBLE })
                home.filter("")
                assertEquals(9, rows.count { it.visibility == View.VISIBLE })
                assertEquals(rows, all(home).filterIsInstance<MainSettingsRow>())
                assertFalse(all(home).filterIsInstance<TextView>().any { it.text.contains("Apple 系统语音") || it.text.contains("完全访问") })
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
        home.filter("Sherpa")
        val group = all(home).filterIsInstance<MainSettingsGroup>().single { it.visibility == View.VISIBLE }
        val controls = (0 until group.rows.childCount).map { group.rows.getChildAt(it) }
        assertEquals(1, controls.count { it is MainSettingsRow && it.visibility == View.VISIBLE })
        assertTrue(controls.filter { it !is MainSettingsRow }.all { it.visibility == View.GONE })
    }
}
