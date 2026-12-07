package com.openless.app

import android.app.Application
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImeWriterOwnerTest {
    @Test fun inFlightAndRetiredUnknownBlockActualActorLegacyAndVoiceAdmission() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply { isAccessible=true }
            .set(service, EditorInfo().apply { inputType=InputType.TYPE_CLASS_TEXT })
        var writes = 0
        val connection = object: BaseInputConnection(View(service),true) {
            override fun commitText(text:CharSequence?, position:Int):Boolean { writes++; return true }
            override fun setComposingText(text:CharSequence?, position:Int):Boolean { writes++; return true }
            override fun deleteSurroundingText(before:Int, after:Int):Boolean { writes++; return true }
        }
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply { isAccessible=true }.set(service,connection)
        val type = OpenLessImeService::class.java
        val owner = type.getDeclaredField("liveWriterOwner").apply { isAccessible=true }.get(service) as ImeWriterOwner
        fun assertAdmissionBlocked() {
            type.getDeclaredMethod("startLiveImeIfAllowed").apply { isAccessible=true }.invoke(service)
            assertNull(type.getDeclaredField("liveIme").apply { isAccessible=true }.get(service))
            type.getDeclaredMethod("commitEnglishChar",String::class.java).apply { isAccessible=true }.invoke(service,"x")
            type.getDeclaredMethod("commitImeText",String::class.java).apply { isAccessible=true }.invoke(service,"late voice")
            assertEquals(false,type.getDeclaredMethod("liveHandoff",Boolean::class.javaPrimitiveType).apply { isAccessible=true }.invoke(service,false))
            assertEquals(0,writes)
        }
        owner.beginWrite()
        assertAdmissionBlocked()
        owner.newEditor() // cannot clear an outstanding old writer
        assertAdmissionBlocked()
        owner.quarantine() // receipt arrives after its renderer has been detached
        owner.endWrite()
        assertAdmissionBlocked()
        owner.newEditor()
        assertFalse(owner.blocked)
    }
}
