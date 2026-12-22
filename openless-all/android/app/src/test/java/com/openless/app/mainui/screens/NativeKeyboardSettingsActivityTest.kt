package com.openless.app.mainui.screens

import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import com.openless.app.ImeHardwarePreferences
import com.openless.app.NativeKeyboardSettingsActivity
import com.openless.app.mainui.components.MainSettingsRow
import com.openless.app.mainui.components.NativeSwitch
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class)
class NativeKeyboardSettingsActivityTest {
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun rows(a: NativeKeyboardSettingsActivity) = all(a.window.decorView).filterIsInstance<MainSettingsRow>()
    @Test fun systemEntrySharesExternalKeyboardSettingsAcrossRecreation() {
        val previous = Locale.getDefault()
        try {
            Locale.setDefault(Locale.SIMPLIFIED_CHINESE)
            val owner = Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java).setup()
            val a = owner.get()
            rows(a).single { it.contentDescription.toString().contains("外接键盘已关闭") }.performClick()
            fun control(activity: NativeKeyboardSettingsActivity, key: String) = requireNotNull(activity.window.decorView.findViewWithTag<NativeSwitch>(key))
            touchControl(control(a, ImeHardwarePreferences.ENABLED))
            touchControl(control(a, ImeHardwarePreferences.SHIFT))
            val state = Bundle(); owner.saveInstanceState(state).pause().stop().destroy()
            Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java).create(state).start().resume().use { restored ->
                val activity = restored.get()
                assertTrue(control(activity, ImeHardwarePreferences.SHIFT).isChecked)
                assertFalse(control(activity, ImeHardwarePreferences.CTRL_SPACE).isChecked)
                activity.onBackPressed()
                assertTrue(rows(activity).any { it.contentDescription.toString().contains("外接键盘已开启") })
            }
        } finally { Locale.setDefault(previous) }
    }
    @Test fun systemEntryRestoresNestedRouteAndBothBackMechanismsReturnOneLevel() {
        val previous = Locale.getDefault()
        Locale.setDefault(Locale.US)
        try {
            val owner = Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java).setup()
            val a = owner.get()
            assertEquals(3, rows(a).size)
            rows(a).single { it.contentDescription.toString().startsWith("Input schemes") }.performClick()
            rows(a).single { it.contentDescription.toString().startsWith("Fuzzy Pinyin") }.performClick()
            assertTrue(all(a.window.decorView).any { it.tag == "ime_fuzzy_9" })
            val state = Bundle(); owner.saveInstanceState(state).pause().stop().destroy()
            Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java).create(state).start().resume().use { restored ->
                val activity = restored.get()
                assertTrue(all(activity.window.decorView).any { it.tag == "ime_fuzzy_9" })
                activity.onBackPressed()
                assertTrue(rows(activity).any { it.contentDescription.toString().startsWith("Chinese scheme") })
                all(activity.window.decorView).single { it.contentDescription == "Back to parent" }.performClick()
                assertEquals(3, rows(activity).size)
                assertFalse(activity.isFinishing)
                activity.onBackPressed(); assertTrue(activity.isFinishing)
            }
        } finally { Locale.setDefault(previous) }
    }
}
