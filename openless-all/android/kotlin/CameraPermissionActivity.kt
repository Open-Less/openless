package com.openless.app

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.os.Bundle
import android.util.Log

/** Translucent permission hop for the camera OCR overlay (same shape as the mic one). */
class CameraPermissionActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            OpenLessPermissionBridge.resolveCameraPermission(true)
            finish()
            return
        }
        requestPermissions(arrayOf(Manifest.permission.CAMERA), REQUEST_CAMERA)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_CAMERA) return
        val granted = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
        Log.i(TAG, "CAMERA permission result granted=$granted")
        OpenLessPermissionBridge.resolveCameraPermission(granted)
        finish()
    }

    override fun onDestroy() {
        if (isFinishing) {
            OpenLessPermissionBridge.resolveCameraPermission(
                checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
            )
        }
        super.onDestroy()
    }

    private companion object {
        const val TAG = "OpenLessCameraPermission"
        const val REQUEST_CAMERA = 9102
    }
}
