package com.openless.app.mainui.screens

import android.os.Bundle
import com.openless.app.NativeKeyboardSettingsActivity
import com.openless.app.NativeKeyboardSettingsActivity.Destination
import com.openless.app.mainui.compose.keyboardprefs.KeyboardOption
import com.openless.app.mainui.compose.keyboardprefs.KeyboardPreferences
import com.openless.app.mainui.navigation.NativeSettingsRoute.Page
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = GatewayTestApplication::class)
class NativeKeyboardSettingsActivityTest {
    @Test fun systemEntrySharesExternalKeyboardSettingsAcrossRecreation() {
        val owner = Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java).setup()
        val prefs = KeyboardPreferences(owner.get())
        assertTrue(prefs.set(KeyboardOption.Hardware, true))
        assertTrue(prefs.set(KeyboardOption.Shift, true))
        val state = Bundle(); owner.saveInstanceState(state).pause().stop().destroy()
        Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java).create(state).start().resume().use { restored ->
            val values = KeyboardPreferences(restored.get()).snapshot()
            assertTrue(values.getValue(KeyboardOption.Hardware))
            assertTrue(values.getValue(KeyboardOption.Shift))
            assertFalse(values.getValue(KeyboardOption.CtrlSpace))
        }
    }

    @Test fun directEntryReturnsFromFuzzyToSchemesThenExitsWithoutAnExtraHome() {
        val intent = NativeKeyboardSettingsActivity.intent(org.robolectric.RuntimeEnvironment.getApplication(), Destination.Schemes)
        Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java, intent).setup().use { owner ->
            val activity = owner.get()
            assertEquals(Destination.Schemes, activity.destination)
            activity.open(Page.IME_FUZZY)
            activity.onBackPressedDispatcher.onBackPressed()
            assertEquals(Destination.Schemes, activity.destination)
            assertFalse(activity.isFinishing)
            activity.onBackPressedDispatcher.onBackPressed()
            assertTrue(activity.isFinishing)
        }
    }

    @Test fun systemEntryRestoresNestedRouteAndReturnsOneLevelAtATime() {
        val owner = Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java).setup()
        val activity = owner.get()
        assertEquals(Destination.Home, activity.destination)
        activity.open(Page.IME_SCHEMES)
        activity.open(Page.IME_FUZZY)
        val state = Bundle(); owner.saveInstanceState(state).pause().stop().destroy()
        Robolectric.buildActivity(NativeKeyboardSettingsActivity::class.java).create(state).start().resume().use { restored ->
            val a = restored.get()
            assertEquals(Destination.Fuzzy, a.destination)
            a.onBackPressedDispatcher.onBackPressed()
            assertEquals(Destination.Schemes, a.destination)
            a.onBackPressedDispatcher.onBackPressed()
            assertEquals(Destination.Home, a.destination)
            assertFalse(a.isFinishing)
            a.onBackPressedDispatcher.onBackPressed()
            assertTrue(a.isFinishing)
        }
    }
}
