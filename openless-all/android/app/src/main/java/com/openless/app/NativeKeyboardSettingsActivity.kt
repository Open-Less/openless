package com.openless.app

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.view.Gravity
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import com.openless.app.mainui.components.*
import com.openless.app.mainui.navigation.NativeSettingsRoute
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import com.openless.app.mainui.screens.NativePrototypeSettingsView
import com.openless.app.mainui.screens.MainUiCopy

/** IME/system-settings entry uses the same L2/L3 views as the main app, without starting its backend. */
class NativeKeyboardSettingsActivity : Activity() {
    private var route = NativeSettingsRoute(Page.KEYBOARD)
    private val copy = MainUiCopy()
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val pages = state?.getStringArrayList("keyboard_route")?.mapNotNull { name -> Page.entries.find { it.name == name } }
        if (!pages.isNullOrEmpty()) runCatching { NativeSettingsRoute(pages.last(), ancestors = pages.dropLast(1)) }.getOrNull()?.let { route = it }
        WindowCompat.setDecorFitsSystemWindows(window, false)
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT) { backToParent() }
        }
        render()
    }
    override fun onSaveInstanceState(out: Bundle) {
        out.putStringArrayList("keyboard_route", ArrayList((route.ancestors + route.page).map { it.name }))
        super.onSaveInstanceState(out)
    }
    @Suppress("DEPRECATION")
    override fun onBackPressed() = backToParent()
    private fun backToParent() {
        val parent = route.parent
        if (parent == null) finish() else { route = parent; render() }
    }
    override fun attachBaseContext(newBase: android.content.Context) {
        val tag = newBase.getSharedPreferences("openless_main_appearance", MODE_PRIVATE).getString("locale", null)
        if (tag == null) super.attachBaseContext(newBase) else {
            val locale = java.util.Locale.forLanguageTag(tag)
            java.util.Locale.setDefault(locale)
            val config = android.content.res.Configuration(newBase.resources.configuration).apply { setLocale(locale) }
            super.attachBaseContext(newBase.createConfigurationContext(config))
        }
    }
    private fun render() {
        val theme = MainUiTheme.appearance(this, getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("theme_mode", "system") ?: "system")
        val root = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; background = theme.canvasDrawable(this@NativeKeyboardSettingsActivity) }
        val bar = FrameLayout(this)
        val names = when (route.page) {
            Page.IME_SCHEMES -> "输入方案与词库" to "Input schemes and dictionaries"
            Page.IME_APPEARANCE -> "外观与布局" to "Appearance and layout"
            Page.IME_FEEDBACK -> "按键反馈与手势" to "Key feedback and gestures"
            Page.IME_SMART -> "智能辅助与快捷" to "Smart assistance and shortcuts"
            Page.IME_EXPERIMENTS -> "跨端与实验能力" to "Cross-device and experiments"
            Page.IME_FUZZY -> "模糊音" to "Fuzzy Pinyin"
            else -> "键盘设置" to "Keyboard settings"
        }
        bar.addView(MainUiViews.text(this, copy.text(names.first, names.second), 17f, theme.text, true).apply { gravity = Gravity.CENTER },
            FrameLayout.LayoutParams(-1, -1).apply { marginStart = dp(68); marginEnd = dp(16) })
        bar.addView(MainUiViews.action(this, "‹", theme, false) { backToParent() }.apply {
            contentDescription = copy.text("返回上一级", "Back to parent"); background = dockGlass(this@NativeKeyboardSettingsActivity, theme)
            setPadding(0, 0, 0, 0)
        }, FrameLayout.LayoutParams(dp(48), dp(48), Gravity.START or Gravity.CENTER_VERTICAL).apply { marginStart = dp(16) })
        root.addView(bar, LinearLayout.LayoutParams(-1, dp(64)))
        val content = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(24), dp(12), dp(24), dp(24)) }
        content.addView(NativePrototypeSettingsView(this, theme, route.page, { route = route.child(it); render() }, {
            startActivity(Intent(this, MainActivity::class.java))
        }))
        if (route.page == Page.IME_SCHEMES) {
            content.addView(MainUiViews.action(this, copy.text("词库备份与高级维护", "Dictionary backup and advanced maintenance"), theme, false) {
                startActivity(Intent(this, OpenLessKeyboardSettingsActivity::class.java).putExtra("legacy_keyboard_maintenance", true))
            })
        }
        root.addView(ScrollView(this).apply { isFillViewport = true; addView(content) }, LinearLayout.LayoutParams(-1, 0, 1f))
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom); insets
        }
        setContentView(root)
    }
}
