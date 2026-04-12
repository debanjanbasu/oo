package com.oo.share

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Base64
import androidx.core.content.FileProvider
import org.json.JSONObject
import java.io.File

class SharePlugin(private val activity: Activity) {
    fun shareText(text: String): String {
        return try {
            if (text.startsWith("{\"text\":")) {
                shareTextAndImage(text)
            } else {
                sharePlainText(text)
            }
        } catch (_: Throwable) {
            // JSON parse or image write failed — fall back to plain text share
            try {
                sharePlainText(text)
            } catch (_: Throwable) {
                "false"
            }
        }
    }

    private fun sharePlainText(text: String): String {
        val intent = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, text)
        }
        activity.runOnUiThread {
            activity.startActivity(Intent.createChooser(intent, null))
        }
        return "true"
    }

    private fun shareTextAndImage(json: String): String {
        val obj = JSONObject(json)
        val textContent = obj.getString("text")
        val imageB64 = obj.optString("image", "")

        if (imageB64.isEmpty()) {
            return sharePlainText(textContent)
        }

        val imageBytes = Base64.decode(imageB64, Base64.DEFAULT)
        val cacheDir = File(activity.cacheDir, "shared")
        cacheDir.mkdirs()
        val imageFile = File(cacheDir, "shared_qr.webp")
        imageFile.writeBytes(imageBytes)

        val authority = "${activity.packageName}.fileprovider"
        val imageUri: Uri = FileProvider.getUriForFile(activity, authority, imageFile)

        val intent = Intent(Intent.ACTION_SEND).apply {
            type = "image/webp"
            putExtra(Intent.EXTRA_TEXT, textContent)
            putExtra(Intent.EXTRA_STREAM, imageUri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        activity.runOnUiThread {
            activity.startActivity(Intent.createChooser(intent, null))
        }
        return "true"
    }

    fun copyText(text: String): String {
        val clipboard = activity.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            ?: return "false"

        return try {
            val clip = ClipData.newPlainText("oo", text)
            activity.runOnUiThread {
                clipboard.setPrimaryClip(clip)
            }
            "true"
        } catch (_: Throwable) {
            "false"
        }
    }
}
