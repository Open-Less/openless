package com.openless.app

import android.Manifest
import android.app.Application
import android.app.Activity
import android.content.Intent
import org.robolectric.Robolectric
import com.google.android.gms.auth.api.phone.SmsRetriever
import android.content.ContentProvider
import android.content.ContentValues
import android.database.MatrixCursor
import android.net.Uri
import android.provider.ContactsContract
import org.robolectric.RuntimeEnvironment
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowContentResolver
import org.robolectric.shadows.ShadowSystemClock
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeSystemDataTest {
    private lateinit var app:Application
    @Before fun setup(){app=RuntimeEnvironment.getApplication();shadowOf(app).denyPermissions(Manifest.permission.READ_CONTACTS);ImeContactNames.clear(app);ImeSystemCode.clear()}
    private class Provider:ContentProvider(){
        var queries=0
        override fun onCreate()=true
        override fun query(uri:Uri,projection:Array<out String>?,selection:String?,args:Array<out String>?,sort:String?):MatrixCursor{
            queries++;assertEquals(ContactsContract.Contacts.CONTENT_URI,uri)
            assertArrayEquals(arrayOf(ContactsContract.Contacts.DISPLAY_NAME_PRIMARY),projection)
            assertNull(selection);assertNull(args)
            return MatrixCursor(arrayOf(ContactsContract.Contacts.DISPLAY_NAME_PRIMARY)).apply{addRow(arrayOf(" 张三 "));addRow(arrayOf("张三"));addRow(arrayOf("Alice"));addRow(arrayOf("bad\nname"));addRow(arrayOf("x".repeat(65)))}
        }
        override fun getType(uri:Uri):String?=null
        override fun insert(uri:Uri,values:ContentValues?):Uri?=error("never write contacts")
        override fun delete(uri:Uri,selection:String?,args:Array<out String>?):Int=error("never write contacts")
        override fun update(uri:Uri,values:ContentValues?,selection:String?,args:Array<out String>?):Int=error("never write contacts")
    }
    @Test fun minimalProjectionExplicitGrantAtomicIndependentGroupAndRevocation(){
        val provider=Provider();ShadowContentResolver.registerProviderInternal(ContactsContract.AUTHORITY,provider)
        assertTrue(runCatching{ImeContactNames.query(app)}.isFailure);assertEquals(0,provider.queries)
        shadowOf(app).grantPermissions(Manifest.permission.READ_CONTACTS)
        val rows=ImeContactNames.query(app);assertEquals(listOf("张三","Alice"),rows)
        val before=ImeContactNames.stamp(app);val token=ImeContactNames.cancelImports()
        assertTrue(ImeContactNames.save(app,token,rows));assertNotEquals(before,ImeContactNames.stamp(app));assertEquals(rows,ImeContactNames.names(app))
        assertFalse(app.getSharedPreferences("openless_ime_ui",0).contains("contact_names"))
        val current=ImeContactNames.stamp(app);val lease=ImeContactNames.lease(app);assertTrue(lease.valid())
        shadowOf(app).denyPermissions(Manifest.permission.READ_CONTACTS)
        assertTrue(ImeContactNames.names(app).isEmpty());assertNotEquals(current,ImeContactNames.stamp(app));assertFalse(lease.valid());assertFalse(ImeContactNames.save(app,token,rows))
        shadowOf(app).grantPermissions(Manifest.permission.READ_CONTACTS);assertEquals(current,ImeContactNames.stamp(app));assertFalse(lease.valid())
        ImeContactNames.clear(app);assertFalse(lease.valid())
        assertTrue(ImeContactNames.names(app).isEmpty());assertFalse(ImeContactNames.save(app,token,rows))
    }
    @Test fun closingOldImporterDoesNotCancelNewerImport() {
        val previous = ImeContactNames.cancelImports()
        val current = ImeContactNames.cancelImports()
        ImeContactNames.cancelImport(previous)
        assertTrue(ImeContactNames.isCurrent(current))
        ImeContactNames.cancelImport(current)
        assertFalse(ImeContactNames.isCurrent(current))
    }

    @Test fun emptyContactImportPreservesExistingGroupAndActiveLease() {
        shadowOf(app).grantPermissions(Manifest.permission.READ_CONTACTS)
        val token = ImeContactNames.cancelImports()
        val original = listOf("测试甲")
        assertTrue(ImeContactNames.save(app, token, original))
        val stamp = ImeContactNames.stamp(app)
        val lease = ImeContactNames.lease(app)
        for (rows in listOf(emptyList(), listOf("   ", "bad\nname", "x".repeat(65)))) {
            assertFalse(ImeContactNames.save(app, token, rows))
            assertEquals(stamp, ImeContactNames.stamp(app))
            assertEquals(original, ImeContactNames.names(app))
            assertTrue(lease.valid())
        }
    }

    @Test fun contactRecallIsPrefixOnlyDecoderFirstBoundedAndDoesNotMutateSource(){
        val names=listOf("张三","老张","Alice","张四")
        assertEquals(listOf("张","张三","张四"),ImeContactNames.complete("zhang",listOf("张"),names))
        assertEquals(listOf("Alice"),ImeContactNames.complete("ali",emptyList(),names))
        assertTrue(ImeContactNames.complete("ang",emptyList(),names).isEmpty())
        assertEquals(names,listOf("张三","老张","Alice","张四"))
        assertEquals(256,ImeContactNames.normalize((0..300).map{"姓名$it"}).size)
        assertTrue(ImeContactNames.complete("",emptyList(),names).isEmpty())
        assertEquals(listOf("张"),ImeContactNames.complete("",listOf("张"),names))
        assertEquals(listOf("😀".repeat(64)),ImeContactNames.normalize(listOf("😀".repeat(64),"😀".repeat(65),"\uD800")))
        val base=(0..15).map{"候选$it"};val bounded=ImeContactNames.complete("张",base,(0..20).map{"张$it"});assertEquals(24,bounded.size);assertEquals(base,bounded.take(base.size))
    }
    @Test fun numericEditorShowsOneShotCapsuleAndNeverContinuesInAnotherConnection() {
        val service = Robolectric.buildService(OpenLessImeService::class.java).get()
        val base = android.inputmethodservice.InputMethodService::class.java
        fun field(name: String) = base.getDeclaredField(name).apply { isAccessible = true }
        for (name in listOf("mIsInputViewShown", "mDecorViewVisible")) field(name).setBoolean(service, true)
        val editor = android.view.inputmethod.EditorInfo().apply { inputType = android.text.InputType.TYPE_CLASS_NUMBER }
        field("mInputEditorInfo").set(service, editor)
        val view = android.view.View(service)
        val connection = android.view.inputmethod.BaseInputConnection(view, true)
        field("mStartedInputConnection").set(service, connection)
        val palette = ImePalette.resolve(false)
        val header = ImeKeyboardHeader(service, palette, view, null, {}, {}, {}, {})
        val panel = ImeTypingPanel(service, palette, header, {}, {}, { false }, {})
        service.javaClass.getDeclaredField("typingPanel").apply { isAccessible = true }.set(service, panel)
        val render = service.javaClass.getDeclaredMethod("renderClipboardQuickChip").apply { isAccessible = true }
        fun chip() = header.findViewWithTag<android.widget.TextView>("ime-toolbar-clipboard-capsule")
        ImeSystemCode.publish("验证码：012345")
        render.invoke(service)
        assertEquals("验证码：012345（点击填入）", chip().text.toString())
        chip().performClick()
        assertNull(chip())
        assertNull(ImeSystemCode.peek())
        assertEquals("0", connection.editable.toString())
        val other = android.view.inputmethod.BaseInputConnection(view, true)
        field("mStartedInputConnection").set(service, other)
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(500))
        assertEquals("0", connection.editable.toString())
        assertEquals("", other.editable.toString())
    }

    @Test fun smsNotifiesInlineAndProcessingNeverExtendsExpiry() {
        val received = android.os.SystemClock.elapsedRealtime()
        val main = shadowOf(android.os.Looper.getMainLooper())
        main.idleFor(Duration.ofMillis(25))
        var changes = 0
        ImeSystemCode.changed = { changes++ }
        try {
            ImeSystemCode.publish("OTP 1234", 500, received)
            assertEquals(1, changes)
            val offer = requireNotNull(ImeSystemCode.peek())
            assertEquals(received, offer.receivedAtMs)
            assertEquals(received + 500, offer.expires)
            main.idleFor(Duration.ofMillis(475))
            assertEquals(2, changes)
            assertNull(ImeSystemCode.peek())
            ImeSystemCode.publish("OTP 1234", 500, received)
            assertEquals(2, changes)
        } finally {
            ImeSystemCode.changed = null
            ImeSystemCode.clear()
        }
    }

    @Test fun smsOffersAreBoundToOneMessageAndIgnoreUntrustedExtras() {
        ImeSystemCode.publish("【服务】动态码为0123，请勿泄露")
        val first = ImeSystemCode.peek()!!
        assertEquals("0123", first.digits)
        ImeSystemCode.publish("Your security code is 87654321")
        ImeSystemCode.publish("普通短信 4321")
        assertNull(ImeSystemCode.take(first))
        val intent = Intent(android.provider.Telephony.Sms.Intents.SMS_RECEIVED_ACTION)
            .putExtra(SmsRetriever.EXTRA_SMS_MESSAGE, "验证码 9999")
        shadowOf(app).denyPermissions(Manifest.permission.RECEIVE_SMS)
        ImeSmsReceiver().onReceive(app, intent)
        shadowOf(app).grantPermissions(Manifest.permission.RECEIVE_SMS)
        ImeSmsReceiver().onReceive(app, intent)
        assertEquals("87654321", ImeSystemCode.take())
        ImeSystemCode.publish("OTP 4321", 500)
        shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(500))
        assertNull(ImeSystemCode.peek())
    }

    @Test fun rejectedFirstDigitKeepsOfferAndRetryConsumesOnlyOnce() {
        val main = android.os.Looper.getMainLooper()
        val paste = ImeCodePaste(android.os.Handler(main))
        ImeSystemCode.publish("OTP 0123")
        val offer = ImeSystemCode.peek()!!
        val writes = mutableListOf<String>()
        assertFalse(paste.startOffer(offer) { false })
        assertFalse(paste.startOffer(offer) { error("editor disconnected") })
        assertTrue(ImeSystemCode.peek() === offer)
        assertTrue(paste.startOffer(offer) { writes.add(it) })
        assertNull(ImeSystemCode.peek())
        assertFalse(paste.startOffer(offer) { writes.add(it) })
        shadowOf(main).idleFor(Duration.ofMillis(300))
        assertEquals("0123", writes.joinToString(""))
    }

    @Test fun staleOfferCannotReplaceOrConsumeNewerMessage() {
        val paste = ImeCodePaste(android.os.Handler(android.os.Looper.getMainLooper()))
        ImeSystemCode.publish("OTP 1234")
        val old = ImeSystemCode.peek()!!
        ImeSystemCode.publish("OTP 5678")
        val current = ImeSystemCode.peek()!!
        var calls = 0
        assertFalse(paste.startOffer(old) { calls++; true })
        assertEquals(0, calls)
        assertTrue(paste.startOffer(current) { ImeSystemCode.publish("OTP 9012"); paste.cancel(); true })
        assertEquals("9012", ImeSystemCode.take())
    }

    @Test fun pasteCommitsOneDigitEvery65msAndStopsOnRejectionOrCancellation() {
        val main = android.os.Looper.getMainLooper()
        val paste = ImeCodePaste(android.os.Handler(main))
        val output = mutableListOf<String>()
        paste.start("0123") { output.add(it) }
        shadowOf(main).idleFor(Duration.ofMillis(64))
        assertEquals(listOf("0"), output)
        shadowOf(main).idleFor(Duration.ofMillis(131))
        assertEquals(listOf("0", "1", "2", "3"), output)
        paste.start("4567") { output.add(it); false }
        shadowOf(main).idleFor(Duration.ofMillis(200))
        paste.start("8901") { output.add(it) }
        paste.cancel()
        shadowOf(main).idleFor(Duration.ofMillis(300))
        assertEquals("012348", output.joinToString(""))
    }

    @Test fun consentActivityIgnoresIntentInjectionAndUnsolicitedOrLateResults(){
        shadowOf(app).denyPermissions(Manifest.permission.RECEIVE_SMS)
        val data=Intent().putExtra(SmsRetriever.EXTRA_SMS_MESSAGE,"验证码 123456")
        val controller=Robolectric.buildActivity(ImeSmsConsentActivity::class.java,Intent(app,ImeSmsConsentActivity::class.java).putExtra(SmsRetriever.EXTRA_SMS_MESSAGE,"验证码 654321")).create().start().resume()
        val activity=controller.get();assertNull(ImeSystemCode.take())
        val deliver=ImeSmsConsentActivity::class.java.getDeclaredMethod("onActivityResult",Int::class.javaPrimitiveType,Int::class.javaPrimitiveType,Intent::class.java).apply{isAccessible=true}
        deliver.invoke(activity,73,Activity.RESULT_OK,data);assertNull(ImeSystemCode.take())
        // Fixture represents a successful protected GMS consent launch, not a real SMS/device.
        val started=ImeSmsConsentActivity::class.java.getDeclaredField("consentStarted").apply{isAccessible=true};started.setBoolean(activity,true)
        deliver.invoke(activity,73,Activity.RESULT_OK,data);assertEquals("123456",ImeSystemCode.take())
        deliver.invoke(activity,73,Activity.RESULT_OK,data);assertNull(ImeSystemCode.take())
        controller.pause().stop().destroy();started.setBoolean(activity,true);deliver.invoke(activity,73,Activity.RESULT_OK,data);assertNull(ImeSystemCode.take())
    }
    @Test fun systemConsentCodeIsAmbiguityRejectingMemoryOnlySingleUseAndExpires(){
        for(text in listOf("验证码 123456","Your verification code is 123456","OTP 123456"))assertEquals("123456",ImeSystemCode.extract(text))
        for(text in listOf("123456","验证码 123456 和 234567","验证码 12345678901","验证码 a1b2c3","验证码 "+"x".repeat(4096)))assertNull(ImeSystemCode.extract(text))
        ImeSystemCode.publish("验证码 123456");assertEquals("123456",ImeSystemCode.take());assertNull(ImeSystemCode.take())
        ImeSystemCode.publish("验证码 123456");ShadowSystemClock.advanceBy(Duration.ofSeconds(121));assertNull(ImeSystemCode.take())
        ImeSystemCode.publish("验证码 123456");ImeSystemCode.clear();assertNull(ImeSystemCode.take())
    }
}
