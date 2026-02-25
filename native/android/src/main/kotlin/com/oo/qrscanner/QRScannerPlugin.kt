package com.oo.qrscanner

import android.app.Activity
import android.content.Intent
import android.provider.MediaStore
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class QRScannerPlugin(private val activity: Activity) {

    /// Returns "true" if the device has a camera.
    fun canScan(): String {
        return if (activity.packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_CAMERA_ANY))
            "true" else "false"
    }

    /// Launches a QR scan intent. Blocks the calling thread until a result
    /// is available. Returns the decoded string, or empty string on failure.
    fun scan(): String {
        val latch = CountDownLatch(1)
        var result = ""

        // Use a simple barcode scanning intent (ZXing or ML Kit based)
        // For a production app, integrate CameraX + ML Kit barcode scanner
        activity.runOnUiThread {
            try {
                val intent = Intent("com.google.zxing.client.android.SCAN")
                intent.putExtra("SCAN_MODE", "QR_CODE_MODE")
                activity.startActivityForResult(intent, QR_SCAN_REQUEST_CODE)
            } catch (_: Exception) {
                latch.countDown()
            }
        }

        latch.await(120, TimeUnit.SECONDS)
        return result
    }

    companion object {
        const val QR_SCAN_REQUEST_CODE = 49374
    }
}
