package com.oo

import android.app.Activity

class DeepLinkPlugin(private val activity: Activity) {

    companion object {
        private var pendingUrlValue: String = ""

        @JvmStatic
        fun setPendingUrl(url: String) {
            if (url.isNotEmpty()) {
                pendingUrlValue = url
            }
        }
    }

    // Returns the pending URL that launched the app (or empty string), then clears it.
    fun pendingUrl(): String {
        if (pendingUrlValue.isNotEmpty()) {
            return pendingUrlValue.also { pendingUrlValue = "" }
        }
        val intent = activity.intent ?: return ""
        val data = intent.data ?: return ""
        return data.toString().also {
            intent.data = null
            activity.intent = intent
        }
    }
}
