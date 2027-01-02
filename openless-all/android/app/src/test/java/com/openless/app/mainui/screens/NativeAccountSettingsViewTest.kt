package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.DialogInterface
import android.net.Uri
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONObject
import org.junit.After
import org.junit.Before
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.util.ArrayDeque
import java.util.Locale
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],manifest=Config.NONE)
class NativeAccountSettingsViewTest {
    private lateinit var locale:Locale
    @Before fun setup(){locale=Locale.getDefault();Locale.setDefault(Locale.US)}
    @After fun cleanup(){Locale.setDefault(locale)}
    private class Host:NativeUiGateway {
        val commands=setOf("get_native_account_status","sign_out_native_account","cloud_sync_e2ee_status",
            "cloud_sync_e2ee_begin_sign_in","cloud_sync_e2ee_poll_sign_in","cloud_sync_e2ee_sign_out", "restore_native_sign_in", "cloud_sync_e2ee_cancel_sign_in",
            "cloud_sync_e2ee_sign_in_with_token","cloud_sync_e2ee_refresh_backup_metadata", "cloud_sync_e2ee_configure_server",
            "cloud_sync_e2ee_prepare_enable", "cloud_sync_e2ee_create", "cloud_sync_e2ee_unlock", "cloud_sync_e2ee_change_password",
            "cloud_sync_e2ee_set_enabled", "cloud_sync_e2ee_sync_now", "cloud_sync_e2ee_lock", "cloud_sync_e2ee_preview_restore",
            "cloud_sync_e2ee_apply_restore", "cloud_sync_e2ee_delete_remote")
        val calls=mutableListOf<String>()
        val arguments=mutableListOf<Pair<String, JSONObject>>()
        var fail: String? = null
        var failReason = "fixture failure"
        var nextStep = "create"
        var pending: JSONObject? = null
        var pollResult = "signed_in"
        var slowDown = false
        fun ticket(expiry: Long = System.currentTimeMillis() + 900_000) = JSONObject().put("authorizationSessionId", "flow")
            .put("userCode", "ABCD-EFGH").put("verificationUri", "https://github.com/login/device")
            .put("intervalSeconds", 1).put("expiresAtEpochMillis", expiry)
        private val worker=ArrayDeque<Runnable>()
        var github=false;var custom=false;var syncSignedIn=false;var consent=false
        var syncState = "disabled"
        var enabledOverride: Boolean? = null
        var keyOverride: String? = null
        private fun status()=JSONObject().put("authState",if(syncSignedIn)"signed_in" else "signed_out")
            .put("syncState",syncState).put("enabled", enabledOverride ?: (syncState != "disabled")).put("keyState", keyOverride ?: if(syncState == "ready") "unlocked" else "locked")
            .put("remoteRevision", "revision-proof").put("vaultId", if (syncState == "disabled") JSONObject.NULL else "vault-proof").put("serviceOrigin",if(custom)"https://custom.example" else "https://apic.openless.top:9443")
            .put("canCheckBackupMetadata",consent).put("account",JSONObject().put("login","not-the-github-account"))
        private val queue=NativeCommandQueue(Executor{worker.addLast(it)},Executor{it.run()}){cmd,raw->
            calls+=cmd; arguments += cmd to JSONObject(raw)
            if (fail == cmd) error(failReason)
            val value:Any=when(cmd){
                "get_native_account_status"->JSONObject().put("signedIn",github).put("login",if(github)"actual-github-user" else "")
                "cloud_sync_e2ee_status"->status()
                "cloud_sync_e2ee_begin_sign_in" -> ticket().also { pending = it }
                "restore_native_sign_in" -> pending ?: JSONObject.NULL
                "cloud_sync_e2ee_cancel_sign_in" -> { pending = null; JSONObject.NULL }
                "cloud_sync_e2ee_poll_sign_in" -> {
                    if (pollResult == "signed_in") { github=true; pending=null }
                    if (pollResult in setOf("expired", "denied")) pending=null
                    JSONObject().put("status",pollResult).put("slowDown",slowDown)
                        .put("account",JSONObject().put("githubId","12345").put("login","actual-github-user"))
                }
                "sign_out_native_account"->{github=false;JSONObject.NULL}
                "cloud_sync_e2ee_sign_in_with_token"->{syncSignedIn=true;status()}
                "cloud_sync_e2ee_sign_out"->{syncSignedIn=false;status()}
                "cloud_sync_e2ee_refresh_backup_metadata"->{check(consent);status()}
                "cloud_sync_e2ee_prepare_enable" -> JSONObject().put("nextStep", nextStep).put("status", status())
                "cloud_sync_e2ee_create", "cloud_sync_e2ee_unlock", "cloud_sync_e2ee_apply_restore" -> { syncState="ready"; nextStep="ready"; status() }
                "cloud_sync_e2ee_change_password", "cloud_sync_e2ee_sync_now", "cloud_sync_e2ee_configure_server" -> status()
                "cloud_sync_e2ee_set_enabled" -> { syncState=if(JSONObject(raw).getBoolean("enabled")) "ready" else "disabled"; status() }
                "cloud_sync_e2ee_delete_remote" -> { syncState="disabled"; status() }
                "cloud_sync_e2ee_lock" -> { syncState="unlock_required"; status() }
                "cloud_sync_e2ee_preview_restore" -> JSONObject().put("previewId", "preview-proof").put("counts", JSONObject().put("dictionary", 42))
                    .put("conflicts", org.json.JSONArray().put(JSONObject().put("id", "conflict-proof").put("kind", "style")))
                    .put("deviceSettingsToReview", org.json.JSONArray())
                else->error("Unexpected operation: $cmd")
            }
            JSONObject().put("value",value).toString()
        }
        override fun openScope()=queue.openScope()
        override fun initialize(context:Context,scope:NativeCommandQueue.Scope,onResult:(Result<JSONObject>)->Unit):NativeCommandQueue.Call=error("not used")
        override fun <T> invoke(scope:NativeCommandQueue.Scope,command:String,args:JSONObject,decode:(Any)->T,onResult:(Result<T>)->Unit)=
            queue.submitDecoded(scope,command,args.toString(),{decode(JSONObject(it).get("value"))},onResult)
        fun pump(){repeat(10){while(worker.isNotEmpty())worker.removeFirst().run();shadowOf(Looper.getMainLooper()).idle()}}
    }
    private fun all(v:View):List<View> = listOf(v)+if(v is ViewGroup)(0 until v.childCount).flatMap{all(v.getChildAt(it))}else emptyList()
    private fun text(v:View)=all(v).filterIsInstance<TextView>().map{it.text.toString()}
    private fun row(v:View,label:String)=all(v).filterIsInstance<MainSettingsRow>().single{it.contentDescription.toString().substringBefore(", ")==label}
    private fun view(a:Activity,h:Host,flow:NativeAccountFlow=NativeAccountFlow()): NativeAccountSettingsView {
        flow.resume(h, h.commands)
        return NativeAccountSettingsView(a,h,NativeMainCapabilities(h.commands,false,false,false),flow,MainUiTheme.light())
    }
    @Test fun mergeFailuresExplainRecoveryAndNeverReplayTheWrite() {
        for ((reason, expected) in listOf(
            "sync_documents_unsupported" to "cannot restore losslessly",
            "sync_restore_rolled_back" to "local changes were rolled back",
            "recovery_required" to "writes are paused",
            "stale_preview" to "Reopen the preview",
            "sync_conflict_choice_required" to "every conflict")) {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                val h = Host().apply { github = true; syncState = "ready"; fail = "cloud_sync_e2ee_apply_restore"; failReason = "$reason SECRET_PAYLOAD" }
                val v = view(owner.get(), h); h.pump()
                row(v, "Restore and merge conflicts").performClick(); h.pump()
                val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
                all(sheet.window!!.decorView).filterIsInstance<TextView>().single { it.text.toString() == "Merge cloud and local data" }.performClick(); h.pump()
                assertEquals(1, h.calls.count { it == "cloud_sync_e2ee_apply_restore" })
                assertTrue(text(v).any { it.contains(expected) })
                assertFalse(text(v).any { it.contains("SECRET_PAYLOAD") })
                assertEquals("cloud_sync_e2ee_status", h.calls.last())
                v.refresh(); h.pump()
                assertEquals(1, h.calls.count { it == "cloud_sync_e2ee_apply_restore" })
                v.close()
            }
        }
    }
    @Test fun disabledUnlockedConflictStillOffersRestoreInsteadOfPasswordSetup() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val host = Host().apply { github = true; syncState = "conflict"; enabledOverride = false; keyOverride = "unlocked" }
            val view = view(owner.get(), host); host.pump()
            assertTrue(text(view).contains("Restore and merge conflicts"))
            assertTrue(text(view).contains("Continue enabling automatic sync"))
            assertFalse(text(view).contains("Set password and enable sync"))
            row(view, "Restore and merge conflicts").performClick(); host.pump()
            assertTrue(host.calls.contains("cloud_sync_e2ee_preview_restore"))
            assertFalse(host.calls.contains("cloud_sync_e2ee_apply_restore"))
            view.close()
        }
    }
    @Test fun loginAutomaticallyCopiesCodeAndOpensBrowserOnlyAfterNativePersistenceAck() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val a=owner.get(); val h=Host(); val flow=NativeAccountFlow(); val v=view(a,h,flow); a.setContentView(v); h.pump()
            row(v,"Sign in with GitHub").performClick()
            assertNull(shadowOf(a).nextStartedActivity); assertNull(h.pending)
            h.pump()
            val intent=shadowOf(a).nextStartedActivity!!
            assertEquals(android.content.Intent.ACTION_VIEW,intent.action)
            assertEquals("https://github.com/login/device",intent.dataString)
            assertNotNull(h.pending)
            val clipboard=a.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            assertEquals("ABCD-EFGH",clipboard.primaryClip!!.getItemAt(0).text.toString())
            assertTrue(text(v).contains("ABCD-EFGH")); assertTrue(text(v).any { it.contains("Expires in") })
            flow.pause(); flow.resume(h,h.commands); h.pump()
            assertNull(shadowOf(a).nextStartedActivity) // Never bounce back to browser on resume.
            all(v).filterIsInstance<TextView>().single { it.text.toString()=="Reopen browser" }.performClick()
            assertEquals(intent.data,shadowOf(a).nextStartedActivity!!.data)
            v.close(); flow.pause()
        }
    }
    @Test fun returningFromBrowserAutomaticallyPollsAndCommitsAccount() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h=Host(); val flow=NativeAccountFlow(); val v=view(owner.get(),h,flow); h.pump()
            row(v,"Sign in with GitHub").performClick(); h.pump()
            flow.pause(); shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(2)); h.pump()
            assertFalse(h.calls.contains("cloud_sync_e2ee_poll_sign_in"))
            flow.resume(h,h.commands); shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(250)); h.pump()
            assertTrue(h.github); assertNull(h.pending); assertNull(flow.ticket)
            assertTrue(text(v).contains("actual-github-user")); v.close(); flow.pause()
        }
    }
    @Test fun processDeathRestoresTicketWithoutOpeningBrowserThenCompletesLogin() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h=Host(); var flow=NativeAccountFlow(); var v=view(owner.get(),h,flow); h.pump()
            row(v,"Sign in with GitHub").performClick(); h.pump()
            assertNotNull(h.pending); shadowOf(owner.get()).nextStartedActivity
            flow.pause(); v.close()
            flow=NativeAccountFlow(); v=view(owner.get(),h,flow); h.pump()
            assertEquals("ABCD-EFGH",flow.ticket!!.code); assertNull(shadowOf(owner.get()).nextStartedActivity)
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(1100)); h.pump()
            assertTrue(h.github); assertNull(h.pending); assertNull(flow.ticket)
            v.close(); flow.pause()
        }
    }
    @Test fun expiryAndCancellationClearDurableSessionAndStopPolling() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            for (expired in listOf(false,true)) {
                val h=Host().apply { pollResult="pending" }; val flow=NativeAccountFlow(); val v=view(owner.get(),h,flow); h.pump()
                row(v,"Sign in with GitHub").performClick(); h.pump()
                if (expired) { flow.ticket=flow.ticket!!.copy(expiresAtMillis=System.currentTimeMillis()-1); flow.pollNow() }
                else all(v).filterIsInstance<TextView>().single { it.text.toString()=="Cancel sign-in" }.performClick()
                h.pump(); assertNull(h.pending); assertNull(flow.ticket)
                val before=h.calls.count { it=="cloud_sync_e2ee_poll_sign_in" }
                shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(10)); h.pump()
                assertEquals(before,h.calls.count { it=="cloud_sync_e2ee_poll_sign_in" }); v.close(); flow.pause()
            }
        }
    }
    @Test fun failedStartDoesNotOpenBrowserAndScreenDisposalDoesNotLoseNativeTicket() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h=Host().apply { fail="cloud_sync_e2ee_begin_sign_in" }; val flow=NativeAccountFlow(); var v=view(owner.get(),h,flow); h.pump()
            row(v,"Sign in with GitHub").performClick(); h.pump()
            assertNull(shadowOf(owner.get()).nextStartedActivity); assertNull(flow.ticket)
            h.fail=null; row(v,"Sign in with GitHub").performClick(); flow.pause(); v.close(); h.pump()
            assertNotNull(h.pending); assertNotNull(flow.ticket)
            assertNull(shadowOf(owner.get()).nextStartedActivity)
            v=view(owner.get(),h,flow); h.pump()
            assertEquals(android.content.Intent.ACTION_VIEW,shadowOf(owner.get()).nextStartedActivity!!.action)
            v.close(); flow.pause()
        }
    }
    class NoBrowserActivity : Activity() {
        override fun startActivity(intent: android.content.Intent) { throw android.content.ActivityNotFoundException("test browser absent") }
    }
    @Test fun missingBrowserKeepsRecoverableSessionAndProvidesManualFallback() {
        Robolectric.buildActivity(NoBrowserActivity::class.java).setup().use { owner ->
            val h=Host(); val flow=NativeAccountFlow(); val v=view(owner.get(),h,flow); h.pump()
            row(v,"Sign in with GitHub").performClick(); h.pump()
            assertNotNull(h.pending); assertNotNull(flow.ticket)
            assertTrue(text(v).any { it.contains("Visit github.com/login/device manually") })
            all(v).filterIsInstance<TextView>().single { it.text.toString()=="Cancel sign-in" }.performClick(); h.pump()
            assertNull(h.pending); v.close(); flow.pause()
        }
    }
    @Test fun slowDownSurvivesForegroundResumeAndNeverPollsBeforeTheNewInterval() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h=Host().apply { pollResult="pending"; slowDown=true }; val flow=NativeAccountFlow(); val v=view(owner.get(),h,flow); h.pump()
            row(v,"Sign in with GitHub").performClick(); h.pump()
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(1100)); h.pump()
            assertEquals(6L,flow.ticket!!.seconds)
            val before=h.calls.count { it=="cloud_sync_e2ee_poll_sign_in" }
            flow.pause(); flow.resume(h,h.commands)
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(5)); h.pump()
            assertEquals(before,h.calls.count { it=="cloud_sync_e2ee_poll_sign_in" })
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(1100)); h.pump()
            assertEquals(before+1,h.calls.count { it=="cloud_sync_e2ee_poll_sign_in" }); v.close(); flow.pause()
        }
    }
    @Test fun failedAccountReadDoesNotHideLoginAndFailedCancelDoesNotContinuePolling() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h=Host().apply { fail="get_native_account_status" }; val flow=NativeAccountFlow(); val v=view(owner.get(),h,flow); h.pump()
            h.fail=null; row(v,"Sign in with GitHub").performClick(); h.pump()
            h.fail="cloud_sync_e2ee_cancel_sign_in"
            all(v).filterIsInstance<TextView>().single { it.text.toString()=="Cancel sign-in" }.performClick(); h.pump()
            val before=h.calls.count { it=="cloud_sync_e2ee_poll_sign_in" }
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofSeconds(10)); h.pump()
            assertEquals(before,h.calls.count { it=="cloud_sync_e2ee_poll_sign_in" })
            assertTrue(text(v).any { it.contains("Automatic polling stopped") })
            h.fail=null; flow.cancel(); h.pump(); assertNull(h.pending)
            v.close(); flow.pause()
        }
    }
    @Test fun cancellationAfterCommittedSuccessReconcilesActualAccountInsteadOfClaimingSignedOut() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h=Host(); val flow=NativeAccountFlow(); val v=view(owner.get(),h,flow); h.pump()
            row(v,"Sign in with GitHub").performClick(); h.pump()
            h.github=true // Token committed while the public poll callback is not yet delivered.
            flow.cancel(); h.pump()
            assertTrue(flow.account!!.getBoolean("signedIn")); assertNull(flow.ticket); assertNull(h.pending)
            assertTrue(text(v).contains("actual-github-user")); v.close(); flow.pause()
        }
    }
    @Test fun passwordModesAndRestoreUseDedicatedSheetsWithoutFabricatingBackendSuccess() {
        english@ run {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                for ((state, label, fields) in listOf(Triple("disabled", "Set password and enable sync", 2), Triple("unlock_required", "Unlock cloud sync with password", 1), Triple("ready", "Change sync password", 3))) {
                    val h = Host().apply { github = true; syncState = state }
                    val v = view(owner.get(), h); owner.get().setContentView(v); h.pump()
                    row(v, label).performClick()
                    if (state == "disabled") {
                        (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
                    }
                    val before = h.calls.toList()
                    val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
                    assertEquals(NativeSheetDialog.Presentation.SETTINGS_FORM, sheet.presentation)
                    val inputs = all(sheet.window!!.decorView).filterIsInstance<android.widget.EditText>()
                    assertEquals(fields, inputs.size)
                    assertTrue(inputs.none { it.isSaveEnabled })
                    assertTrue(sheet.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled)
                    inputs.forEach { it.setText("test-only-password") }
                    sheet.onBackPressed(); h.pump()
                    assertTrue(inputs.all { it.text.isEmpty() }); assertEquals(before, h.calls)
                    if (state == "ready") {
                        row(v, "Restore and merge conflicts").performClick(); h.pump()
                        val restore = ShadowDialog.getLatestDialog() as NativeSheetDialog
                        assertEquals(NativeSheetDialog.Presentation.SETTINGS_FORM, restore.presentation)
                        assertTrue(text(restore.window!!.decorView).contains("42"))
                        assertFalse(text(restore.window!!.decorView).contains("0 conflicts"))
                        restore.dismiss()
                    }
                    v.close()
                }
            }
        }
    }
    @Test fun enableAfterFailedStatusReadRetriesInsteadOfSilentlyReturning() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true; fail = "cloud_sync_e2ee_status" }
            val v = view(owner.get(), h); owner.get().setContentView(v); h.pump()
            val reads = h.calls.count { it == "cloud_sync_e2ee_status" }
            touchControl(row(v, "Set password and enable sync")); h.pump()
            assertEquals(reads + 1, h.calls.count { it == "cloud_sync_e2ee_status" })
            assertTrue(text(v).any { it.contains("Could not complete") })
            h.fail = null
            touchControl(row(v, "Set password and enable sync")); h.pump()
            assertTrue((ShadowDialog.getLatestDialog() as NativeSheetDialog).isShowing)
            assertFalse(h.calls.contains("cloud_sync_e2ee_prepare_enable"))
            v.close()
        }
    }
    @Test fun unknownEnableStepReportsFailureInsteadOfLeavingAnInertAction() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true; nextStep = "future_step" }
            val v = view(owner.get(), h); owner.get().setContentView(v); h.pump()
            touchControl(row(v, "Set password and enable sync"))
            touchControl((ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE)); h.pump()
            assertTrue(text(v).any { it.contains("Could not read") })
            assertFalse(h.calls.contains("cloud_sync_e2ee_create"))
            v.close()
        }
    }

    @Test fun realTouchOnEncryptedSyncSwitchOpensConsentAndCanFinishSetup() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true }; val v = view(owner.get(), h); owner.get().setContentView(v); h.pump()
            val toggle = all(v).filterIsInstance<NativeSwitch>().single()
            touchControl(toggle)
            var consent = ShadowDialog.getLatestDialog() as NativeSheetDialog
            assertTrue(consent.isShowing)
            assertFalse(toggle.isChecked) // Do not claim enabled before Core confirms it.
            assertFalse(h.calls.contains("cloud_sync_e2ee_prepare_enable"))
            touchControl(consent.getButton(DialogInterface.BUTTON_NEGATIVE)); h.pump()
            assertFalse(h.calls.contains("cloud_sync_e2ee_prepare_enable"))
            touchControl(toggle)
            consent = ShadowDialog.getLatestDialog() as NativeSheetDialog
            touchControl(consent.getButton(DialogInterface.BUTTON_POSITIVE)); h.pump()
            val password = ShadowDialog.getLatestDialog() as NativeSheetDialog
            all(password.window!!.decorView).filterIsInstance<android.widget.EditText>().forEach { it.setText("123456") }
            touchControl(password.getButton(DialogInterface.BUTTON_POSITIVE)); h.pump()
            assertEquals(1, h.calls.count { it == "cloud_sync_e2ee_create" })
            assertTrue(all(v).filterIsInstance<NativeSwitch>().single().isChecked)
            touchControl(all(v).filterIsInstance<NativeSwitch>().single()); h.pump()
            assertFalse(h.arguments.single { it.first == "cloud_sync_e2ee_set_enabled" }.second.getBoolean("enabled"))
            assertFalse(all(v).filterIsInstance<NativeSwitch>().single().isChecked)
            v.close()
        }
    }

    @Test fun setupConsentPasswordValidationAndCreateCarryExactRevisionWithoutRememberingKey() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true }; val v = view(owner.get(), h); h.pump()
            row(v, "Set password and enable sync").performClick()
            assertFalse(h.calls.contains("cloud_sync_e2ee_prepare_enable"))
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            val inputs = all(sheet.window!!.decorView).filterIsInstance<android.widget.EditText>()
            inputs[0].setText("123456"); inputs[1].setText("different")
            sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            assertFalse(h.calls.contains("cloud_sync_e2ee_create")); assertNotNull(inputs[1].error)
            inputs[1].setText("123456"); sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            val args = h.arguments.single { it.first == "cloud_sync_e2ee_create" }.second
            assertEquals("revision-proof", args.getString("observedRevision"))
            assertEquals("encrypted-full-snapshot-v2", args.getString("consentVersion"))
            assertFalse(args.getBoolean("rememberKey")); assertTrue(inputs.all { it.text.isEmpty() })
            assertTrue(all(v).filterIsInstance<MainSettingsRow>().any { it.contentDescription == "Sync now" })
            v.close()
        }
    }
    @Test fun rememberingSyncKeyIsExplicitAndPassedToCoreOnUnlock() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true; syncState = "unlock_required" }; val v = view(owner.get(), h); h.pump()
            row(v, "Unlock cloud sync with password").performClick()
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            val remember = all(sheet.window!!.decorView).filterIsInstance<NativeSwitch>().single()
            assertFalse(remember.isChecked)
            touchControl(remember)
            all(sheet.window!!.decorView).filterIsInstance<android.widget.EditText>().single().setText("password")
            sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            assertTrue(h.arguments.single { it.first == "cloud_sync_e2ee_unlock" }.second.getBoolean("rememberKey"))
            v.close()
        }
    }
    @Test fun syncLockUnlockChangeRestoreAndDeleteUseRealCommandsAndProofs() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true; syncState = "ready" }; val v = view(owner.get(), h); h.pump()
            row(v, "Sync now").performClick(); row(v, "Sync now").performClick(); h.pump()
            assertEquals(1, h.calls.count { it == "cloud_sync_e2ee_sync_now" })
            row(v, "Lock sync key").performClick(); h.pump()
            row(v, "Unlock cloud sync with password").performClick()
            var sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            all(sheet.window!!.decorView).filterIsInstance<android.widget.EditText>().single().setText("password")
            sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            assertEquals(1, h.calls.count { it == "cloud_sync_e2ee_unlock" })
            row(v, "Change sync password").performClick(); sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            val fields = all(sheet.window!!.decorView).filterIsInstance<android.widget.EditText>()
            fields[0].setText("old-password"); fields[1].setText("new-password"); fields[2].setText("new-password")
            sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            assertEquals("old-password", h.arguments.single { it.first == "cloud_sync_e2ee_change_password" }.second.getString("currentPassword"))
            row(v, "Restore and merge conflicts").performClick(); h.pump()
            sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            assertTrue(text(sheet.window!!.decorView).contains("42"))
            all(sheet.window!!.decorView).filterIsInstance<TextView>().single { it.text.toString() == "Merge cloud and local data" }.performClick(); h.pump()
            val restore = h.arguments.single { it.first == "cloud_sync_e2ee_apply_restore" }.second
            assertEquals("preview-proof", restore.getString("previewId")); assertEquals("merge", restore.getString("mode"))
            assertEquals("local", restore.getJSONArray("conflictChoices").getJSONObject(0).getString("side"))
            row(v, "Delete encrypted cloud backup").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            val deletion = h.arguments.single { it.first == "cloud_sync_e2ee_delete_remote" }.second
            assertEquals("vault-proof", deletion.getString("expectedVaultId")); assertEquals("revision-proof", deletion.getString("observedRevision"))
            assertTrue(deletion.getBoolean("confirmed")); v.close()
        }
    }
    @Test fun serverSheetAndAutomaticSyncSwitchSendValidatedArguments() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true; syncState = "ready" }; val v = view(owner.get(), h); h.pump()
            row(v, "Sync server").performClick()
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            val fields = all(sheet.window!!.decorView).filterIsInstance<android.widget.EditText>()
            fields[0].setText("http://not-secure.example")
            sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            assertFalse(h.calls.contains("cloud_sync_e2ee_configure_server"))
            fields[0].setText("https://custom.example/"); fields[1].setText("private-token")
            sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            val config = h.arguments.single { it.first == "cloud_sync_e2ee_configure_server" }.second
            assertEquals("https://custom.example", config.getString("origin")); assertEquals("private-token", config.getString("token"))
            assertEquals("", fields[1].text.toString())
            all(v).filterIsInstance<NativeSwitch>().single().isChecked = false; h.pump()
            assertFalse(h.arguments.single { it.first == "cloud_sync_e2ee_set_enabled" }.second.getBoolean("enabled"))
            v.close()
        }
    }
    @Test fun preparationForExistingVaultUnlocksInsteadOfCreatingAndCancellationDoesNothing() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true; nextStep = "unlock" }; val v = view(owner.get(), h); h.pump()
            row(v, "Set password and enable sync").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_NEGATIVE).performClick(); h.pump()
            assertFalse(h.calls.contains("cloud_sync_e2ee_prepare_enable"))
            row(v, "Set password and enable sync").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick(); h.pump()
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            assertEquals(1, all(sheet.window!!.decorView).filterIsInstance<android.widget.EditText>().size)
            assertFalse(h.calls.contains("cloud_sync_e2ee_create")); sheet.dismiss(); v.close()
        }
    }
    @Test fun failedSyncReadsStatusWithoutAutomaticRetryAndClosedViewCannotMutate() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val h = Host().apply { github = true; syncState = "ready"; fail = "cloud_sync_e2ee_sync_now" }
            val v = view(owner.get(), h); h.pump(); val reads = h.calls.count { it == "cloud_sync_e2ee_status" }
            row(v, "Sync now").performClick(); h.pump()
            assertEquals(1, h.calls.count { it == "cloud_sync_e2ee_sync_now" })
            assertEquals(reads + 1, h.calls.count { it == "cloud_sync_e2ee_status" })
            assertTrue(text(v).any { it.contains("Could not complete") })
            val before = h.calls.size; v.close(); v.refresh(); h.pump(); assertEquals(before, h.calls.size)
        }
    }
    @Test fun githubPollRefreshReentryAndLogoutUseOAuthAuthorityNotE2eeAuth(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val a=owner.get();val h=Host();val flow=NativeAccountFlow().apply{
                ticket=NativeAccountFlow.Ticket("flow","ABCD",Uri.parse("https://github.com/login/device"),1)
            }
            var v=view(a,h,flow);a.setContentView(v);h.pump()
            val reads=h.calls.toList()
            all(v).single { it.contentDescription == "Copy authorization code" }.performClick()
            val clipboard=a.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            assertEquals("ABCD",clipboard.primaryClip!!.getItemAt(0).text.toString())
            assertEquals(reads,h.calls)
            flow.pollNow();h.pump()
            assertFalse(h.syncSignedIn)
            assertTrue(text(v).contains("actual-github-user"));assertNull(flow.ticket)
            assertFalse(text(v).contains("not-the-github-account"))
            assertFalse(all(v).filterIsInstance<MainSettingsRow>().any{it.contentDescription=="Sign in with GitHub"})
            v.refresh();h.pump()
            assertTrue(text(v).contains("actual-github-user"))
            v.close();v=view(a,h);a.setContentView(v);h.pump() // New UI state still reads real process credential authority.
            assertTrue(text(v).contains("actual-github-user"))
            row(v,"Sign out").performClick()
            val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
            assertEquals(NativeSheetDialog.Presentation.ACTION_SHEET, sheet.presentation)
            sheet.getButton(DialogInterface.BUTTON_POSITIVE).performClick();h.pump()
            assertFalse(h.github);assertTrue(text(v).contains("Signed out of GitHub"))
            assertTrue(all(v).filterIsInstance<MainSettingsRow>().any{it.contentDescription=="Sign in with GitHub"})
            assertEquals(1,h.calls.count{it=="sign_out_native_account"})
            assertFalse(h.calls.contains("cloud_sync_e2ee_sign_out"))
            v.close()
        }
    }
    @Test fun newCustomSessionGatesBackupChecksAndNeverEnablesSyncOrClaimsGithubLogin(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val h=Host().apply{custom=true};val v=view(owner.get(),h);h.pump()
            row(v,"Connect to custom server").performClick();h.pump()
            assertTrue(h.syncSignedIn);assertFalse(h.github)
            assertTrue(text(v).contains("Connected to custom sync server"))
            assertTrue(text(v).contains("Signed out of GitHub"))
            assertFalse(all(v).filterIsInstance<MainSettingsRow>().any{it.contentDescription=="Check cloud backup status"})
            assertTrue(all(v).filterIsInstance<MainSettingsRow>().any{it.contentDescription=="Set password and enable sync"})
            assertFalse(h.calls.contains("cloud_sync_e2ee_refresh_backup_metadata"))
            assertTrue(h.calls.all{it in h.commands})
            row(v,"Disconnect sync").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick();h.pump()
            assertFalse(h.syncSignedIn);v.close()
        }
    }
    @Test fun existingProtocolEligibilityAllowsReadOnlyBackupCheckButGithubLogoutLeavesCustomIdentityAlone(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val h=Host().apply{github=true;custom=true;syncSignedIn=true;consent=true}
            val v=view(owner.get(),h);h.pump()
            assertFalse(h.calls.contains("cloud_sync_e2ee_refresh_backup_metadata"))
            row(v,"Sign out").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick();h.pump()
            assertFalse(h.github);assertTrue(h.syncSignedIn)
            assertTrue(text(v).contains("Connected to custom sync server"))
            assertFalse(h.calls.any{it.contains("prepare_enable")||it.contains("create_vault")})
            v.close()
        }
    }
}
