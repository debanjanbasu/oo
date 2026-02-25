package com.oo.deeplink

import android.app.Activity

class DeepLinkPlugin(private val activity: Activity) {

    /// Returns the pending URL that launched the app (or empty string), then clears it.
    fun pendingUrl(): String {
        val intent = activity.intent ?: return ""
        val data = intent.data ?: return ""
        val url = data.toString()
        // Clear after consumption
        intent.data = null
        activity.intent = intent
        return url
    }
}
