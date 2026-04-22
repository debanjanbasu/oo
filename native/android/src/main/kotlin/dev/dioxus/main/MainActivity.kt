package dev.dioxus.main

import android.content.Context
import android.content.Intent
import android.os.Bundle
import com.oo.DeepLinkPlugin

typealias BuildConfig = com.oo.BuildConfig

class MainActivity : WryActivity() {
    companion object {
        private var veilidAndroidInitialized = false
    }

    // JNI bridge into `native/android/veilid-init-bridge`: Veilid needs the Android
    // application context seeded before Rust starts `api_startup()`.
    private external fun initVeilidAndroid(ctx: Context)

    // JNI bridge into `native/runtime-nudge-bridge`: nudges Rust runtime on
    // activity/deep-link events so deep-link refresh can be push-driven.
    private external fun notifyAppActivityChanged()
    private external fun notifyDeepLinkChanged()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (!veilidAndroidInitialized) {
            initVeilidAndroid(applicationContext)
            veilidAndroidInitialized = true
        }
        cachePendingDeepLink(intent)
        notifyAppActivityChanged()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        cachePendingDeepLink(intent)
        notifyAppActivityChanged()
    }

    override fun onResume() {
        super.onResume()
        notifyAppActivityChanged()
    }

    private fun cachePendingDeepLink(intent: Intent?) {
        val url = intent?.data?.toString().orEmpty()
        if (url.isNotEmpty()) {
            DeepLinkPlugin.setPendingUrl(url)
            notifyDeepLinkChanged()
        }
    }
}
