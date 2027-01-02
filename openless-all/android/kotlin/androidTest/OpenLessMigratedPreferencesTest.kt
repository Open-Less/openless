package com.openless.app

import android.content.ContextWrapper
import android.database.sqlite.SQLiteDatabase
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class OpenLessMigratedPreferencesTest {
    @Test fun prefersCommittedWalSettingsAndFollowsLaterWrites() {
        val base = InstrumentationRegistry.getInstrumentation().targetContext
        val root = File(base.cacheDir, "settings-test-${java.util.UUID.randomUUID()}")
        val context = object : ContextWrapper(base) { override fun getFilesDir() = root }
        try {
            val dir = File(root, "OpenLess").apply { mkdirs() }
            File(dir, "preferences.json").writeText("""{"androidOverlayTrigger":"always"}""")
            assertTrue(OpenLessAndroidPreferences.overlayDisplayAllowed(context))
            SQLiteDatabase.openOrCreateDatabase(File(dir, "openless.sqlite3"), null).use { db ->
                db.enableWriteAheadLogging()
                db.execSQL("CREATE TABLE store_document(name TEXT PRIMARY KEY, payload TEXT NOT NULL)")
                db.execSQL("INSERT INTO store_document VALUES(?, ?)", arrayOf("preferences.json", """{"androidOverlayTrigger":"never","chineseScriptPreference":"traditional"}"""))
                assertFalse(OpenLessAndroidPreferences.overlayDisplayAllowed(context))
                assertEquals("traditional", OpenLessAndroidPreferences.chineseScriptPreference(context))
                db.execSQL("UPDATE store_document SET payload=?", arrayOf("""{"androidOverlayTrigger":"background","chineseScriptPreference":"simplified"}"""))
                assertTrue(OpenLessAndroidPreferences.overlayDisplayAllowed(context))
                assertEquals("simplified", OpenLessAndroidPreferences.chineseScriptPreference(context))
            }
        } finally { root.deleteRecursively() }
    }
}
