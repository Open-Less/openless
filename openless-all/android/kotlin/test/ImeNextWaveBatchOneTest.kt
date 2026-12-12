package com.openless.app

import android.app.Activity
import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeNextWaveBatchOneTest {
    private fun parse(value: String) = ImeStructuredClipboard.parse(value)
    @Test fun codeNeedsAnExplicitCue() { assertTrue(parse("123456").isEmpty()); assertTrue(parse("order 123456").isEmpty()) }
    @Test fun codeIsMaskedButLeadingZeroIsPreserved() {
        val s = parse("验证码：001234，请勿泄露").single()
        assertEquals("001234", s.value); assertFalse(s.preview.contains("001234")); assertNull(s.redacted)
    }
    @Test fun ambiguousCodesAreRejected() { assertTrue(parse("验证码 123456，备用 987654").isEmpty()) }
    @Test fun codeCannotBeEmbeddedInAnIdentifier() { assertTrue(parse("验证码 abc123456def").isEmpty()) }
    @Test fun genericCodeWordIsNotEnough() { assertTrue(parse("source code 123456").isEmpty()) }
    @Test fun urlPreservesEncodingQueryAndFragment() {
        val value = "https://example.org/a%2Fb?q=0012&token=secret#part"
        val s = parse(value).single(); assertEquals(value,s.value); assertFalse(s.preview.contains("secret")); assertFalse(s.preview.contains("0012"))
    }
    @Test fun unsafeOrMalformedLinksAreRejected() {
        listOf("javascript:alert(1)","https://user:secret@example.org", "https://", "https://example.org/a b", "https://example.org/%xx").forEach { assertTrue(it,parse(it).isEmpty()) }
    }
    @Test fun trackingRequiresContextAndPreservesZeros() {
        assertTrue(parse("001234567890").isEmpty())
        val s=parse("快递单号：001234567890").single(); assertEquals("001234567890",s.value); assertEquals(ImeStructuredClipboard.Kind.TRACKING,s.kind);assertNotEquals(s.value,s.redacted)
    }
    @Test fun ambiguousTrackingIsRejected() { assertTrue(parse("运单号 001234567890 运单号 009876543210").isEmpty()) }
    @Test fun trackingMustContainDigits() { assertTrue(parse("tracking ABCDEFGHIJKL").isEmpty()) }
    @Test fun phonePreviewHidesMiddleDigits() {
        val s=parse("13812345678").single(); assertEquals("13812345678",s.value);assertEquals("138••••5678",s.redacted)
    }
    @Test fun internationalPhonePreservesPrefix() { assertEquals("+86 13812345678",parse("+86 13812345678").single().value) }
    @Test fun ambiguousAddressDoesNotAutoSplit() { assertTrue(parse("张三 北京市某路 13812345678").isEmpty()) }
    @Test fun emailIsMaskedAndLiteralCaseIsKept() {
        val s=parse("Alice+tag@Example.org").single();assertEquals("Alice+tag@Example.org",s.value);assertEquals("A•••@Example.org",s.redacted)
    }
    @Test fun malformedEmailIsRejected() { listOf("a@", "a@-bad.org", "a b@example.org", "a@example").forEach { assertTrue(parse(it).isEmpty()) } }
    @Test fun boundedInputAndControlBytesAreRejected() { assertTrue(parse("x".repeat(4097)).isEmpty());assertTrue(parse("https://example.org/\u0000").isEmpty()) }
    @Test fun otpNeverEntersHistory() {
        val c=RuntimeEnvironment.getApplication(); assertFalse(OpenLessClipboardHistory.recordCopy(c,"验证码 001234"));assertFalse(OpenLessClipboardHistory.recordCopy(c,"123456"))
        assertTrue(ImeStructuredClipboard.ephemeral("验证码 123456 987654"))
    }
    @Test fun parserHandlesTwoThousandIndependentSyntheticTokensWithoutMutation() {
        repeat(2000) { index ->
            val value = "https://example.org/item/$index?q=%2F&n=00$index"
            assertEquals(value,parse(value).single().value)
        }
    }
    @Test fun feedbackRecipesAreDistinctAndBounded() {
        val pulses=ImeFeedbackIntent.entries.map{ImeFeedbackRecipe.pulse(it,12,55)}
        assertEquals(5,pulses.distinct().size)
        ImeFeedbackIntent.entries.forEach { intent -> listOf(-1L,0L,12L,1000L).forEach { duration ->
            val pulse=ImeFeedbackRecipe.pulse(intent,duration,999); assertTrue(pulse.duration in 1..65); assertTrue(pulse.amplitude in 1..255)
        } }
    }
    @Test fun allRawDisplayBoundariesRoundTripIncludingLiteralCaretAndUnicode() {
        listOf("xian","xi'an","fangan","nihao".repeat(32),"a│b","a𠀀e\u0301").forEach { raw ->
            val count=raw.codePointCount(0,raw.length)
            for(cursor in 0..count) {
                val caret=raw.offsetByCodePoints(0,cursor)
                val display=ImePreeditMapping.display(raw,cursor);assertEquals(raw.length+1,display.length)
                for(target in 0..count) {
                    val offset=raw.offsetByCodePoints(0,target)
                    assertEquals(target,ImePreeditMapping.rawCursor(raw,cursor,offset+if(offset>caret)1 else 0))
                }
            }
        }
    }
    @Test fun preeditClickEditsWithoutCommittingOrCreatingTrailingActions() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val activity=owner.get(); var commits=0; val keys=mutableListOf<ImeKeyAction>(); val cursors=mutableListOf<Int>()
            val panel=ImeTypingPanel(activity,ImePalette.resolve(false),View(activity),{keys+=it},{},{false},{},onCommitRawPreedit={commits++},onPreeditCursor={cursors+=it;true})
            activity.setContentView(panel)
            panel.submitCandidates(emptyList(),"xi'an",displayFrame=true)
            panel.findViewWithTag<View>("ime-cand-preedit").performClick()
            assertEquals(0,commits)
            for(index in 0..3) assertNull(panel.findViewWithTag<View>("ime-preedit-action-$index"))
            assertEquals(View.GONE, panel.findViewWithTag<View>("ime-preedit-clear").visibility)
            assertTrue(keys.isEmpty()); assertTrue(cursors.isNotEmpty()); assertEquals(0,commits)
        }
    }
    @Test fun explicitImportRejectsSensitiveFieldsBeforePayloadAccessOrWrites() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        for(name in listOf("mIsInputViewShown","mDecorViewVisible")) InputMethodService::class.java.getDeclaredField(name).apply{isAccessible=true}.setBoolean(service,true)
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,android.view.inputmethod.BaseInputConnection(View(service),true))
        val editor=InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply{isAccessible=true}
        val import=OpenLessImeService::class.java.getDeclaredMethod("importStructuredClipboard").apply{isAccessible=true}
        val manager=service.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        manager.setPrimaryClip(ClipData.newPlainText("private","验证码 001234"))
        for(value in listOf<EditorInfo?>(null,EditorInfo(),EditorInfo().apply{inputType=InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD})) {
            editor.set(service,value);import.invoke(service)
            assertTrue((OpenLessImeService::class.java.getDeclaredField("structuredClipboard").apply{isAccessible=true}.get(service) as List<*>).isEmpty())
        }
    }
    @Test fun privateClipboardPanelShowsNoPersonalHistoryAndDisablesActions() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        OpenLessClipboardHistory.recordCopy(service, "private test history")
        val panel=ImeClipboardPanel(service,ImePalette.resolve(false),View(service),false,{}, { _, _, _ -> })
        OpenLessImeService::class.java.getDeclaredField("clipboardPanel").apply{isAccessible=true}.set(service,panel)
        InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply{isAccessible=true}.set(service,EditorInfo().apply{inputType=InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD})
        OpenLessImeService::class.java.getDeclaredMethod("renderClipboardPanel").apply{isAccessible=true}.invoke(service)
        assertNull(panel.findViewWithTag<View>("ime-edit-paste"))
        assertNull(panel.findViewWithTag<View>("ime-clip-item-0"))
    }
    @Test fun explicitImportIsMemoryOnlyAndExpiresAfterTwoMinutes() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        for(name in listOf("mIsInputViewShown","mDecorViewVisible")) InputMethodService::class.java.getDeclaredField(name).apply{isAccessible=true}.setBoolean(service,true)
        InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply{isAccessible=true}.set(service,EditorInfo().apply{inputType=InputType.TYPE_CLASS_TEXT})
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,android.view.inputmethod.BaseInputConnection(View(service),true))
        val manager=service.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        manager.setPrimaryClip(ClipData.newPlainText("explicit","验证码 001234"))
        val before=OpenLessClipboardHistory.load(service)
        OpenLessImeService::class.java.getDeclaredMethod("importStructuredClipboard").apply{isAccessible=true}.invoke(service)
        val field=OpenLessImeService::class.java.getDeclaredField("structuredClipboard").apply{isAccessible=true}
        assertEquals(1,(field.get(service) as List<*>).size)
        assertEquals(before,OpenLessClipboardHistory.load(service))
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(121))
        assertTrue((field.get(service) as List<*>).isEmpty())
        assertEquals(before,OpenLessClipboardHistory.load(service))
    }
    @Test fun fullWidthPreeditEditorRemainsInWindowAcrossNarrowWideAndLandscapeGeometry() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{})
            c.setContentView(panel);panel.submitCandidates(emptyList(),"xian".repeat(32),displayFrame=true)
            panel.findViewWithTag<View>("ime-cand-preedit").performClick()
            for(width in listOf(320,360,600,840,1440)) {
                val height=if(width>600)400 else 600
                panel.measure(View.MeasureSpec.makeMeasureSpec(width,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(height,View.MeasureSpec.EXACTLY));panel.layout(0,0,width,height)
                for(index in 0..3) assertNull(panel.findViewWithTag<View>("ime-preedit-action-$index"))
                val editor=panel.findViewWithTag<View>("ime-preedit-pill")
                val bounds=android.graphics.Rect(0,0,editor.width,editor.height);panel.offsetDescendantRectToMyCoords(editor,bounds)
                assertTrue("$width: $bounds",bounds.left>=0&&bounds.right<=width&&bounds.top>=0&&bounds.bottom<=height)
                assertEquals(View.GONE,panel.findViewWithTag<View>("ime-preedit-clear").visibility)
            }
        }
    }
    @Test fun quickToolsAreAlwaysDiscoverableWithoutEnablingTheActor() {
        val prefs=RuntimeEnvironment.getApplication().getSharedPreferences("next-wave-tools",0)
        assertFalse("phrases" in ImeToolbarConfig.order(prefs));assertTrue("symbols" in ImeToolbarConfig.order(prefs))
        assertNull(ImeToolbarConfig.tools["phrases"]);assertNull(ImeToolbarConfig.tools["symbols"])
    }
}
