package com.openless.app

import android.Manifest
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.openless.app.mainui.capture.MicrophoneCaptureService
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/** Real APK/native/OS checks, including when the device UI is locked. No host editor writes. */
@RunWith(AndroidJUnit4::class)
class ImeDeviceCrashRegressionTest {
    @Test fun bundledNestedDictionariesInitializeAndDecodeChineseOnInstalledApk() {
        val context=InstrumentationRegistry.getInstrumentation().targetContext
        OpenLessRime.initialize(context)
        assertTrue(OpenLessRime.isReady)
        assertNull(OpenLessRime.lastInitError)
        val shared=File(context.filesDir,"rime-shared-1.17.0-ice-da1fbe60-v1")
        assertTrue(File(shared,"en_dicts/en.dict.yaml").isFile)
        val session=OpenLessRime.request("create","","private").getString("session")
        try {
            var state=OpenLessRime.request("state",session)
            for(letter in "nihao")state=OpenLessRime.request("key",session,letter.code.toString())
            val candidates=state.getJSONArray("candidates")
            assertTrue((0 until candidates.length()).any{candidates.getString(it)=="你好"})
        } finally {OpenLessRime.request("destroy",session)}
    }
    @Test fun retiredForegroundRequestSurvivesOsDeadlineWithoutCaptureAdmission() {
        val context=InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(context.checkSelfPermission(Manifest.permission.RECORD_AUDIO)==PackageManager.PERMISSION_GRANTED)
        // A launch can outlive its admission. Even a malformed/retired request owes
        // the OS a foreground acknowledgement, but must never open the microphone.
        context.startForegroundService(Intent(context,MicrophoneCaptureService::class.java)
            .setAction("com.openless.app.capture.PROMOTE"))
        Thread.sleep(7000) // Android's foreground-start deadline must actually elapse.
        val manager=context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        @Suppress("DEPRECATION")
        val active=manager.getRunningServices(100)
        assertFalse(active.any{it.service.className==MicrophoneCaptureService::class.java.name})
    }
}
