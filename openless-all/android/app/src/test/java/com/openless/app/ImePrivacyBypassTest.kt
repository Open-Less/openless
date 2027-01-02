package com.openless.app

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle
import android.text.InputType
import android.view.inputmethod.EditorInfo
import android.inputmethodservice.InputMethodService
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImePrivacyBypassTest {
    @Test fun disabledCursorContextNeverReadsEditorTextOrCreatesAnOutboundContext() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val preferences = java.io.File(java.io.File(service.filesDir, "OpenLess"), "preferences.json")
        preferences.parentFile!!.mkdirs()
        val original = preferences.takeIf { it.exists() }?.readBytes()
        try {
            preferences.writeText("{\"cursorContextEnabled\":false}")
            InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply { isAccessible = true }
                .set(service, EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT; packageName = "editor.fixture" })
            var reads = 0
            val connection = object : android.view.inputmethod.BaseInputConnection(android.view.View(service), true) {
                override fun getTextBeforeCursor(length: Int, flags: Int): CharSequence { reads++; return "private before" }
                override fun getTextAfterCursor(length: Int, flags: Int): CharSequence { reads++; return "private after" }
            }
            InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply { isAccessible = true }.set(service, connection)
            val context = OpenLessImeService::class.java.getDeclaredMethod("captureCursorContext").apply { isAccessible = true }.invoke(service)
            assertNull(context)
            assertFalse(service.allowLiveCursorContext(computer = false))
            preferences.writeText("{\"cursorContextEnabled\":true}")
            assertTrue(service.allowLiveCursorContext(computer = false))
            assertFalse(service.allowLiveCursorContext(computer = true))
            assertEquals(0, reads)
        } finally {
            if (original == null) preferences.delete() else preferences.writeBytes(original)
        }
    }
    @Test fun cursorContextPermissionFailsClosedInsteadOfUsingStaleLegacyPreferences() {
        val context = org.robolectric.RuntimeEnvironment.getApplication()
        val directory = java.io.File(context.filesDir, "OpenLess").apply { mkdirs() }
        val prefs = java.io.File(directory, "preferences.json")
        val database = java.io.File(directory, "openless.sqlite3")
        val oldPrefs = prefs.takeIf { it.exists() }?.readBytes()
        val oldDb = database.takeIf { it.exists() }?.readBytes()
        try {
            prefs.delete(); database.delete()
            assertFalse(OpenLessAndroidPreferences.cursorContextEnabled(context))
            prefs.writeText("{\"cursorContextEnabled\":true}")
            database.writeText("unreadable authoritative database")
            assertFalse(OpenLessAndroidPreferences.cursorContextEnabled(context))
        } finally {
            if (oldPrefs == null) prefs.delete() else prefs.writeBytes(oldPrefs)
            if (oldDb == null) database.delete() else database.writeBytes(oldDb)
        }
    }
    @Test fun cursorContextOnlyAcceptsActualBooleansAndDefaultsOnlyForAbsentField() {
        val context = org.robolectric.RuntimeEnvironment.getApplication()
        val directory = java.io.File(context.filesDir, "OpenLess").apply { mkdirs() }
        val prefs = java.io.File(directory, "preferences.json")
        val original = prefs.takeIf { it.exists() }?.readBytes()
        try {
            prefs.writeText("{}")
            assertTrue(OpenLessAndroidPreferences.cursorContextEnabled(context))
            for (value in listOf("true", "false", "null", "0", "1", "\"true\"", "\"false\"", "\"invalid\"", "[]", "{}")) {
                prefs.writeText("{\"cursorContextEnabled\":$value}")
                assertEquals(value, value == "true", OpenLessAndroidPreferences.cursorContextEnabled(context))
            }
        } finally {
            if (original == null) prefs.delete() else prefs.writeBytes(original)
        }
    }
    @Test fun rejectedSpeechLeaseConfirmationCopiesWithoutAnyEditorWrite() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply{isAccessible=true}.set(service,EditorInfo().apply{inputType=InputType.TYPE_CLASS_TEXT})
        var writes=0
        val connection=object:android.view.inputmethod.BaseInputConnection(android.view.View(service),true){
            override fun commitText(text:CharSequence?,newCursorPosition:Int):Boolean {writes++;return true}
            override fun setComposingText(text:CharSequence?,newCursorPosition:Int):Boolean {writes++;return true}
            override fun deleteSurroundingText(beforeLength:Int,afterLength:Int):Boolean {writes++;return true}
        }
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,connection)
        OpenLessImeService::class.java.getDeclaredField("speechFrame").apply{isAccessible=true}.set(service,ImeSpeechFrame(1,"草稿","草稿",true,false,null))
        OpenLessImeService::class.java.getDeclaredField("speechNativeAllowed").apply{isAccessible=true}.setBoolean(service,false)
        val confirm=OpenLessImeService::class.java.getDeclaredMethod("confirmSpeechDraft").apply{isAccessible=true}
        val clip=service.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clip.setPrimaryClip(ClipData.newPlainText("existing","do-not-export"))
        confirm.invoke(service);confirm.invoke(service)
        assertEquals(0,writes)
        assertEquals("do-not-export",clip.primaryClip!!.getItemAt(0).text.toString())
        OpenLessImeService::class.java.getDeclaredMethod("copySpeechDraft").apply{isAccessible=true}.invoke(service)
        assertEquals(0,writes)
        assertEquals("草稿",clip.primaryClip!!.getItemAt(0).text.toString())
        assertNull(OpenLessImeService::class.java.getDeclaredField("speechFrame").apply{isAccessible=true}.get(service))
        OpenLessImeService::class.java.getDeclaredField("liveQuarantined").apply{isAccessible=true}.setBoolean(service,true)
        OpenLessImeService::class.java.getDeclaredMethod("commitImeText",String::class.java).apply{isAccessible=true}.invoke(service,"迟到的旧语音")
        assertEquals(0,writes)
    }
    @Test fun hiddenNotificationRetriesUnavailableClipBeforeNextCopy() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val manager = service.getSystemService(ClipboardManager::class.java)!!
        val listener = OpenLessImeService::class.java.getDeclaredField("clipboardHistoryListener")
            .apply { isAccessible = true }.get(service) as ClipboardManager.OnPrimaryClipChangedListener
        // Drive callbacks explicitly: availability recovers without a second notification.
        manager.clearPrimaryClip()
        listener.onPrimaryClipChanged()
        manager.setPrimaryClip(ClipData.newPlainText("copy", "recovered copy"))
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
            .idleFor(java.time.Duration.ofMillis(100))
        manager.setPrimaryClip(ClipData.newPlainText("copy", "next copy"))
        listener.onPrimaryClipChanged()
        assertEquals(listOf("next copy", "recovered copy"),
            OpenLessClipboardHistory.load(service).take(2).map { it.text })
        OpenLessClipboardHistory.clearNonFavorites(service)
    }

    @Test fun threeHiddenCopiesSurviveOpeningClipboardAndReload() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val type = OpenLessImeService::class.java
        val manager = service.getSystemService(ClipboardManager::class.java)!!
        service.getSharedPreferences("openless_ime_ui", 0).edit().putBoolean("ime_actor_enabled", false).commit()
        OpenLessClipboardHistory.clearNonFavorites(service)
        assertFalse(service.isInputViewShown)
        fun attach(name: String, value: Any) = InputMethodService::class.java.getDeclaredField(name)
            .apply { isAccessible = true }.set(service, value)
        attach("mInputEditorInfo", EditorInfo().apply { inputType = InputType.TYPE_NULL })
        val listener = type.getDeclaredField("clipboardHistoryListener").apply { isAccessible = true }
            .get(service) as ClipboardManager.OnPrimaryClipChangedListener
        val copies = listOf("第一条文本", "第二条文本", "第三条文本")
        manager.addPrimaryClipChangedListener(listener)
        try {
            copies.forEach { manager.setPrimaryClip(ClipData.newPlainText("copy", it)) }
        } finally {
            manager.removePrimaryClipChangedListener(listener)
        }
        attach("mInputEditorInfo", EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT })
        attach("mIsInputViewShown", true)
        attach("mDecorViewVisible", true)
        attach("mStartedInputConnection", android.view.inputmethod.BaseInputConnection(android.view.View(service), true))
        type.getDeclaredMethod("captureClipboard", Boolean::class.javaPrimitiveType).apply { isAccessible = true }.invoke(service, true)
        type.getDeclaredField("inputMode").apply { isAccessible = true }.set(service, OpenLessImeService.InputMode.CLIPBOARD)
        val open = type.getDeclaredMethod("importPanelClip").apply { isAccessible = true }
        assertEquals(false, open.invoke(service))
        val entries = OpenLessClipboardHistory.load(service)
        assertEquals(copies.reversed(), entries.take(3).map { it.text })
        assertEquals(entries, OpenLessClipboardHistory.load(service))
        OpenLessClipboardHistory.clearNonFavorites(service)
    }

    @Test fun oldListenerRejectsPrivateUnknownSensitiveSourcesWithActorOnAndOff() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        val editorField=InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply{isAccessible=true}
        for(name in listOf("mIsInputViewShown","mDecorViewVisible"))InputMethodService::class.java.getDeclaredField(name).apply{isAccessible=true}.setBoolean(service,true)
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,android.view.inputmethod.BaseInputConnection(android.view.View(service),true))
        assertTrue(service.isInputViewShown);assertNotNull(service.currentInputConnection)
        val listener=OpenLessImeService::class.java.getDeclaredField("clipboardHistoryListener").apply{isAccessible=true}.get(service) as ClipboardManager.OnPrimaryClipChangedListener
        val manager=service.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val prefs=service.getSharedPreferences("openless_ime_ui",0)
        OpenLessClipboardHistory.clearNonFavorites(service)
        val before=OpenLessClipboardHistory.load(service)
        for(actor in listOf(false,true)) {
            prefs.edit().putBoolean("ime_actor_enabled",actor).commit()
            for(editor in listOf<EditorInfo?>(null,EditorInfo(),EditorInfo().apply{inputType=InputType.TYPE_CLASS_TEXT;imeOptions=EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING},EditorInfo().apply{inputType=InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD})) {
                editorField.set(service,editor)
                assertTrue(service.isSensitiveField(editor))
                manager.setPrimaryClip(ClipData.newPlainText("private","must-not-persist-$actor"))
                listener.onPrimaryClipChanged()
                assertEquals(before,OpenLessClipboardHistory.load(service))
            }
            val normal=EditorInfo().apply{inputType=InputType.TYPE_CLASS_TEXT}
            editorField.set(service,normal);assertFalse(service.isSensitiveField(normal))
            val sensitive=ClipData.newPlainText("sensitive","source-secret-$actor").apply{description.extras=PersistableBundle().apply{putBoolean("android.content.extra.IS_SENSITIVE",true)}}
            manager.setPrimaryClip(sensitive);listener.onPrimaryClipChanged()
            assertEquals(before,OpenLessClipboardHistory.load(service))
        }
        // Actor mode must not suppress ordinary public clipboard history capture.
        prefs.edit().putBoolean("ime_actor_enabled",true).commit()
        org.robolectric.shadows.ShadowSystemClock.advanceBy(java.time.Duration.ofMillis(1))
        manager.setPrimaryClip(ClipData.newPlainText("actor","actor-public-copy"));listener.onPrimaryClipChanged()
        assertEquals("actor-public-copy",OpenLessClipboardHistory.load(service).first().text)
        prefs.edit().putBoolean("ime_actor_enabled",false).commit()
        // Robolectric's paused clock otherwise reuses the private clip's timestamp.
        org.robolectric.shadows.ShadowSystemClock.advanceBy(java.time.Duration.ofMillis(1))
        manager.setPrimaryClip(ClipData.newPlainText("normal","permitted-public-copy"));listener.onPrimaryClipChanged()
        assertEquals("permitted-public-copy",OpenLessClipboardHistory.load(service).first().text)
        OpenLessClipboardHistory.clearNonFavorites(service)
        prefs.edit().clear().commit()
    }
}
