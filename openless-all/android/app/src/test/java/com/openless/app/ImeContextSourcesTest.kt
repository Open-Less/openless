package com.openless.app

import android.Manifest
import android.content.Context
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class ImeContextSourcesTest {
    @Test fun sourcesRequireBothExplicitOptInAndPermission() {
        val app = RuntimeEnvironment.getApplication()
        val prefs = app.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        for ((source, permission) in listOf("contacts" to Manifest.permission.READ_CONTACTS, "calendar" to Manifest.permission.READ_CALENDAR)) {
            prefs.edit().remove("ime_context_$source").commit()
            shadowOf(app).grantPermissions(permission)
            assertFalse(ImeContextSources.allowed(app, source))
            assertTrue(ImeContextSources.read(app, source).isEmpty())
            prefs.edit().putBoolean("ime_context_$source", true).commit()
            assertTrue(ImeContextSources.allowed(app, source))
            shadowOf(app).denyPermissions(permission)
            assertFalse(ImeContextSources.allowed(app, source))
            assertTrue(ImeContextSources.read(app, source).isEmpty())
            prefs.edit().remove("ime_context_$source").commit()
        }
    }
}
