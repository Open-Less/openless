package com.openless.app

import android.app.Activity
import android.app.AlertDialog
import android.app.Dialog
import android.content.pm.PackageManager
import android.os.Bundle
import android.util.Log
import rikka.shizuku.Shizuku

/** Optional presentation seam for the standalone app; the generated host has no Compose dependency. */
interface ShizukuPermissionDialogOwner {
    fun blockedPermissionDialog(activity: Activity, onOpenManager: () -> Unit): Dialog
}

/** Translucent activity that requests Shizuku binder permission from the user. */
class ShizukuPermissionActivity : Activity(), Shizuku.OnRequestPermissionResultListener {
    private var explanation: Dialog? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Shizuku.addRequestPermissionResultListener(this)
        if (OpenLessShizukuBridge.isLegacyShizukuBackend()) {
            OpenLessShizukuBridge.setLastPermissionMessageKey("unsupported_backend")
            finish()
            return
        }
        try {
            if (
                Shizuku.pingBinder() &&
                    Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED
            ) {
                OpenLessShizukuBridge.setLastPermissionMessageKey("already_granted")
                finish()
                return
            }
            if (!Shizuku.pingBinder()) {
                Log.w(TAG, "Shizuku binder unavailable during permission request")
                OpenLessShizukuBridge.setLastPermissionMessageKey("binder_unavailable")
                finish()
                return
            }
            if (Shizuku.shouldShowRequestPermissionRationale()) {
                showBlockedExplanation()
                return
            }
            Shizuku.requestPermission(REQUEST_CODE)
        } catch (error: Throwable) {
            Log.w(TAG, "Shizuku permission request failed", error)
            OpenLessShizukuBridge.setLastPermissionMessageKey("unsupported_backend")
            finish()
        }
    }

    private fun showBlockedExplanation() {
        fun complete(openManager: Boolean) {
            if (isFinishing || isDestroyed || explanation == null) return
            explanation = null
            if (openManager) OpenLessShizukuBridge.openShizukuApp(this)
            OpenLessShizukuBridge.setLastPermissionMessageKey("permission_permanently_denied")
            finish()
        }
        val owner = application as? ShizukuPermissionDialogOwner
        val dialog = owner?.blockedPermissionDialog(this) { complete(true) }
            ?: AlertDialog.Builder(this)
                .setMessage(R.string.openless_shizuku_permission_blocked)
                .setPositiveButton(R.string.openless_shizuku_open_manager) { _, _ -> complete(true) }
                .setNegativeButton(android.R.string.cancel) { _, _ -> complete(false) }
                .create()
        explanation = dialog
        dialog.setOnCancelListener { complete(false) }
        dialog.show()
    }

    override fun onRequestPermissionResult(requestCode: Int, grantResult: Int) {
        if (requestCode == REQUEST_CODE) {
            val granted = grantResult == PackageManager.PERMISSION_GRANTED
            Log.i(TAG, "Shizuku permission result granted=$granted")
            OpenLessShizukuBridge.setLastPermissionMessageKey(if (granted) "granted" else "denied")
            finish()
        }
    }

    override fun onDestroy() {
        explanation?.dismiss()
        explanation = null
        Shizuku.removeRequestPermissionResultListener(this)
        super.onDestroy()
    }

    companion object {
        private const val TAG = "OpenLessShizukuPerm"
        private const val REQUEST_CODE = 9201
    }
}
