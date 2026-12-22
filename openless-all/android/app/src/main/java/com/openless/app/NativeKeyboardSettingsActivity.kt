package com.openless.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.compose.ui.platform.ComposeView
import androidx.activity.addCallback
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.core.view.WindowCompat
import com.openless.app.mainui.compose.designsystem.OpenLessAppearance
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.keyboardprefs.KeyboardAppearance
import com.openless.app.mainui.compose.keyboardprefs.KeyboardEditors
import com.openless.app.mainui.compose.keyboardprefs.KeyboardPreferencesScreen
import com.openless.app.mainui.compose.keyboardprefs.KeyboardSchemes
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import java.util.Locale

/** One Mochi destination for the main shell, IME and system; no backend startup required. */
class NativeKeyboardSettingsActivity : ComponentActivity() {
    internal enum class Destination(val parent: Destination? = null) {
        Home, Layout(Home), Feedback(Home), Schemes(Home), Fuzzy(Schemes), Toolbar(Layout), Dictionaries(Schemes), Typing(Home), Hardware(Home), Computer(Home)
    }
    internal companion object {
        private const val EXTRA_START = "com.openless.app.keyboard.START"
        fun intent(context: android.content.Context, destination: Destination) =
            android.content.Intent(context, NativeKeyboardSettingsActivity::class.java)
                .putExtra(EXTRA_START, destination.name)
    }
    private var start = Destination.Home
    internal var destination by mutableStateOf(Destination.Home)
        private set

    internal fun open(page: Page) {
        destination = when (page) {
            Page.IME_APPEARANCE -> Destination.Layout
            Page.IME_FEEDBACK -> Destination.Feedback
            Page.IME_SCHEMES -> Destination.Schemes
            Page.IME_FUZZY -> Destination.Fuzzy
            else -> Destination.Home
        }
    }

    private fun backToParent() {
        if (destination == start) return finish()
        destination = destination.parent ?: return finish()
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val saved = state?.getString("keyboard_destination")
        start = Destination.entries.firstOrNull { it.name == intent.getStringExtra(EXTRA_START) } ?: Destination.Home
        destination = Destination.entries.firstOrNull { it.name == saved } ?: start
        WindowCompat.setDecorFitsSystemWindows(window, false)
        onBackPressedDispatcher.addCallback(this) { backToParent() }
        val mode = getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("theme_mode", "system")
        val compose = ComposeView(this)
        compose.setContent {
            val dark = when (mode) {
                "light" -> false
                "dark" -> true
                else -> isSystemInDarkTheme()
            }
            OpenLessTheme(OpenLessMochiAdapter.tokens(OpenLessAppearance(dark = dark))) {
                val holder = rememberSaveableStateHolder()
                val current = destination
                holder.SaveableStateProvider(current.name) {
                    when (current) {
                        Destination.Home, Destination.Hardware, Destination.Typing -> KeyboardPreferencesScreen(::backToParent, ::open, current) { destination = Destination.Computer }
                        Destination.Computer -> com.openless.app.mainui.compose.keyboardprefs.ComputerScreen(::backToParent)
                        Destination.Layout, Destination.Feedback -> KeyboardAppearance(
                            if (current == Destination.Layout) Page.IME_APPEARANCE else Page.IME_FEEDBACK,
                            ::backToParent, { destination = Destination.Toolbar })
                        Destination.Schemes, Destination.Fuzzy -> KeyboardSchemes(
                            if (current == Destination.Schemes) Page.IME_SCHEMES else Page.IME_FUZZY,
                            ::backToParent, { open(Page.IME_FUZZY) }, { destination = Destination.Dictionaries })
                        Destination.Toolbar, Destination.Dictionaries -> KeyboardEditors(current == Destination.Toolbar, ::backToParent)
                    }
                }
            }
        }
        setContentView(compose)
    }

    override fun onSaveInstanceState(out: Bundle) {
        out.putString("keyboard_destination", destination.name)
        super.onSaveInstanceState(out)
    }

    override fun attachBaseContext(newBase: android.content.Context) {
        val tag = newBase.getSharedPreferences("openless_main_appearance", MODE_PRIVATE).getString("locale", null)
        if (tag == null) super.attachBaseContext(newBase) else {
            val config = android.content.res.Configuration(newBase.resources.configuration)
            config.setLocale(Locale.forLanguageTag(tag))
            super.attachBaseContext(newBase.createConfigurationContext(config))
        }
    }
}
