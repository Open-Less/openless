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
        manager.setPrimaryClip(ClipData.newPlainText("actor","actor-must-not-auto-read"));listener.onPrimaryClipChanged()
        assertEquals(before,OpenLessClipboardHistory.load(service))
        prefs.edit().putBoolean("ime_actor_enabled",false).commit()
        manager.setPrimaryClip(ClipData.newPlainText("normal","permitted-public-copy"));listener.onPrimaryClipChanged()
        assertTrue(OpenLessClipboardHistory.load(service).any{it.text=="permitted-public-copy"})
        OpenLessClipboardHistory.clearNonFavorites(service)
        prefs.edit().clear().commit()
    }
}
