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
            "cloud_sync_e2ee_begin_sign_in","cloud_sync_e2ee_poll_sign_in","cloud_sync_e2ee_sign_out",
            "cloud_sync_e2ee_sign_in_with_token","cloud_sync_e2ee_refresh_backup_metadata")
        val calls=mutableListOf<String>()
        private val worker=ArrayDeque<Runnable>()
        var github=false;var custom=false;var syncSignedIn=false;var consent=false
        var syncState = "disabled"
        private fun status()=JSONObject().put("authState",if(syncSignedIn)"signed_in" else "signed_out")
            .put("syncState",syncState).put("serviceOrigin",if(custom)"https://custom.example" else "https://apic.openless.top:9443")
            .put("canCheckBackupMetadata",consent).put("account",JSONObject().put("login","not-the-github-account"))
        private val queue=NativeCommandQueue(Executor{worker.addLast(it)},Executor{it.run()}){cmd,_->
            calls+=cmd
            val value:Any=when(cmd){
                "get_native_account_status"->JSONObject().put("signedIn",github).put("login",if(github)"actual-github-user" else "")
                "cloud_sync_e2ee_status"->status()
                "cloud_sync_e2ee_poll_sign_in"->{github=true;JSONObject().put("status","signed_in")
                    .put("account",JSONObject().put("githubId","12345").put("login","actual-github-user"))}
                "sign_out_native_account"->{github=false;JSONObject.NULL}
                "cloud_sync_e2ee_sign_in_with_token"->{syncSignedIn=true;status()}
                "cloud_sync_e2ee_sign_out"->{syncSignedIn=false;status()}
                "cloud_sync_e2ee_refresh_backup_metadata"->{check(consent);status()}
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
    private fun row(v:View,label:String)=all(v).filterIsInstance<MainSettingsRow>().single{it.contentDescription==label}
    private fun view(a:Activity,h:Host,flow:NativeAccountFlow=NativeAccountFlow())=
        NativeAccountSettingsView(a,h,NativeMainCapabilities(h.commands,false,false,false),flow,MainUiTheme.light())
    @Test fun passwordModesAndRestoreUseDedicatedSheetsWithoutFabricatingBackendSuccess() {
        english@ run {
            Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
                for ((state, label, fields) in listOf(Triple("disabled", "Set password and enable sync", 2), Triple("unlock_required", "Unlock cloud sync with password", 1), Triple("ready", "Change sync password", 3))) {
                    val h = Host().apply { github = true; syncState = state }
                    val v = view(owner.get(), h); owner.get().setContentView(v); h.pump()
                    val before = h.calls.toList()
                    row(v, label).performClick()
                    val sheet = ShadowDialog.getLatestDialog() as NativeSheetDialog
                    assertEquals(NativeSheetDialog.Presentation.SETTINGS_FORM, sheet.presentation)
                    val inputs = all(sheet.window!!.decorView).filterIsInstance<android.widget.EditText>()
                    assertEquals(fields, inputs.size)
                    assertTrue(inputs.none { it.isSaveEnabled })
                    assertFalse(sheet.getButton(DialogInterface.BUTTON_POSITIVE).isEnabled)
                    inputs.forEach { it.setText("test-only-password") }
                    sheet.onBackPressed(); h.pump()
                    assertTrue(inputs.all { it.text.isEmpty() }); assertEquals(before, h.calls)
                    if (state == "ready") {
                        row(v, "Restore and merge conflicts").performClick()
                        val restore = ShadowDialog.getLatestDialog() as NativeSheetDialog
                        assertEquals(NativeSheetDialog.Presentation.SETTINGS_FORM, restore.presentation)
                        assertTrue(text(restore.window!!.decorView).contains("Not loaded"))
                        assertFalse(text(restore.window!!.decorView).contains("0 conflicts"))
                        restore.dismiss()
                    }
                    v.close()
                }
            }
        }
    }
    @Test fun githubPollRefreshReentryAndLogoutUseOAuthAuthorityNotE2eeAuth(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val a=owner.get();val h=Host();val flow=NativeAccountFlow().apply{
                ticket=NativeAccountFlow.Ticket("flow","ABCD",Uri.parse("https://github.com/login/device"),1)
            }
            var v=view(a,h,flow);a.setContentView(v);h.pump()
            val reads=h.calls.toList()
            row(v,"Copy authorization code").performClick()
            val clipboard=a.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            assertEquals("ABCD",clipboard.primaryClip!!.getItemAt(0).text.toString())
            assertEquals(reads,h.calls)
            row(v,"Check authorization").performClick();h.pump()
            assertFalse(h.syncSignedIn)
            assertTrue(text(v).contains("actual-github-user"));assertNull(flow.ticket)
            assertFalse(text(v).contains("not-the-github-account"))
            assertFalse(all(v).filterIsInstance<MainSettingsRow>().any{it.contentDescription=="Sign in with GitHub"})
            row(v,"Refresh account status").performClick();h.pump()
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
            assertTrue(text(v).any{it.contains("required protocol consent")})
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
            row(v,"Check cloud backup status").performClick();h.pump()
            assertEquals(1,h.calls.count{it=="cloud_sync_e2ee_refresh_backup_metadata"})
            row(v,"Sign out").performClick()
            (ShadowDialog.getLatestDialog() as NativeSheetDialog).getButton(DialogInterface.BUTTON_POSITIVE).performClick();h.pump()
            assertFalse(h.github);assertTrue(h.syncSignedIn)
            assertTrue(text(v).contains("Connected to custom sync server"))
            assertFalse(h.calls.any{it.contains("prepare_enable")||it.contains("create_vault")})
            v.close()
        }
    }
}
