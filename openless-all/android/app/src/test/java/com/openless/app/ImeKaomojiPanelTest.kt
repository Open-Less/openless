package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.view.ViewGroup
import android.widget.HorizontalScrollView
import android.widget.ScrollView
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], qualifiers = "xxhdpi", application = Application::class, manifest = Config.NONE)
class ImeKaomojiPanelTest {
    private fun views(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { views(view.getChildAt(it)) } else emptyList()

    private fun View.key(description: String) = views(this).filterIsInstance<TextView>()
        .single { it.contentDescription == description }

    private fun measure(panel: View) {
        panel.measure(View.MeasureSpec.makeMeasureSpec(840, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(480, View.MeasureSpec.EXACTLY))
        panel.layout(0, 0, 840, 480)
    }

    @Test fun navigationStaysFixedAndChangingCategoriesResetsScroll() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            var closed = 0; var deleted = 0
            val panel = ImeKaomojiPanel(owner.get(), ImePalette.resolve(false), { error("not text") },
                { closed++ }, onBackspace = { deleted++ })
            owner.get().setContentView(panel); measure(panel)
            val tabs = views(panel).filterIsInstance<HorizontalScrollView>().single()
            tabs.scrollTo(1000, 0)
            assertTrue(tabs.scrollX > 0)
            assertFalse(panel.key("返回") in views(tabs))
            assertFalse(panel.key("删除") in views(tabs))
            val grid = views(panel).filterIsInstance<ScrollView>().single()
            grid.scrollTo(0, 100)
            assertTrue(grid.scrollY > 0)
            panel.key("手势").performClick()
            assertEquals(0, grid.scrollY)
            assertTrue(panel.key("手势").isSelected)
            assertFalse(panel.key("常用").isSelected)
            panel.key("删除").performClick()
            assertEquals(1, deleted); assertEquals(0, closed)
            panel.key("返回").performClick()
            assertEquals(1, closed)
        }
    }

    @Test fun privatePanelNeverShowsOrChangesHistoryAndRevokedClearIsIgnored() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            val prefs = context.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().putString("ime_kaomoji_recent", "🐶").apply()
            var allowed = false
            var inserted = 0
            fun open() = ImeKaomojiPanel(context, ImePalette.resolve(false), { inserted++; true }, {},
                allowHistory = { allowed })
            val privatePanel = open()
            assertFalse(views(privatePanel).any { it.contentDescription == "最近" })
            privatePanel.key("输入 😀").performClick()
            assertEquals(1, inserted)
            assertEquals("🐶", prefs.getString("ime_kaomoji_recent", ""))
            allowed = true
            val panel = open()
            panel.key("最近").performClick(); panel.key("清空最近使用").performClick()
            allowed = false
            panel.key("确认清空最近使用").performClick()
            panel.key("输入 😀").performClick()
            assertEquals(2, inserted)
            assertEquals("🐶", prefs.getString("ime_kaomoji_recent", ""))
            assertTrue(panel.key("常用").isSelected)
        }
    }

    @Test fun mixedRecentsPreserveOrderAndClearOnlyOnConfirmation() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            val prefs = context.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().putString("ime_kaomoji_recent", "😀\n😀\nunknown").putBoolean("other", true).apply()
            val panel = ImeKaomojiPanel(context, ImePalette.resolve(true), { it != "😉" }, {}, showBack = false)
            context.setContentView(panel); measure(panel)
            assertFalse(views(panel).any { it.contentDescription in listOf("返回", "删除") })
            panel.key("输入 😉").performClick()
            panel.key("开心").performClick(); panel.key("输入 (＾▽＾)").performClick()
            panel.key("自然").performClick(); panel.key("输入 🐶").performClick()
            panel.key("最近").performClick(); measure(panel)
            val expected = "🐶\n(＾▽＾)\n😀"
            assertEquals(expected, prefs.getString("ime_kaomoji_recent", ""))
            assertEquals(expected.split('\n'), views(panel).filterIsInstance<TextView>()
                .filter { it.contentDescription?.startsWith("输入 ") == true }.map { it.text.toString() })
            assertTrue(panel.key("输入 🐶").textSize > panel.key("输入 (＾▽＾)").textSize)
            assertTrue(panel.key("输入 🐶").width < panel.key("输入 (＾▽＾)").width)
            panel.key("清空最近使用").performClick(); panel.key("取消").performClick()
            assertEquals(expected, prefs.getString("ime_kaomoji_recent", ""))
            panel.key("清空最近使用").performClick(); panel.key("确认清空最近使用").performClick()
            assertFalse(prefs.contains("ime_kaomoji_recent"))
            assertTrue(prefs.getBoolean("other", false))
            assertTrue(views(panel).filterIsInstance<TextView>().any { it.text == "暂无最近使用" })
        }
    }
}
