package com.oo.qrscanner

import android.app.Activity
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class QRScannerPlugin(private val activity: Activity) {

    /// Returns "true" if the device has a camera.
    fun canScan(): String {
        return if (activity.packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_CAMERA_ANY))
            "true" else "false"
    }

    /// Launches a QR scan prompt and waits for completion.
    /// Returns the decoded string, or empty string on failure/cancel.
    fun scan(): String {
        val latch = CountDownLatch(1)
        var result = ""

        val options = GmsBarcodeScannerOptions.Builder()
            .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
            .build()
        val scanner = GmsBarcodeScanning.getClient(activity, options)

        activity.runOnUiThread {
            scanner.startScan()
                .addOnSuccessListener { barcode ->
                    result = barcode.rawValue.orEmpty()
                    latch.countDown()
                }
                .addOnCanceledListener {
                    latch.countDown()
                }
                .addOnFailureListener {
                    latch.countDown()
                }
        }

        latch.await(120, TimeUnit.SECONDS)
        return result
    }
}
