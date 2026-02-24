package com.oo.biometric

import android.app.Activity
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class BiometricPlugin(private val activity: Activity) {

    private val manager: BiometricManager = BiometricManager.from(activity)

    /// Returns "true" if strong biometric authentication is available and enrolled.
    fun canCheck(): String {
        val result = manager.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG)
        return if (result == BiometricManager.BIOMETRIC_SUCCESS) "true" else "false"
    }

    /// Prompts for biometric authentication. Blocks the calling thread until
    /// the user responds. Returns "true" on success, "false" otherwise.
    fun authenticate(reason: String): String {
        val fragmentActivity = activity as? FragmentActivity
            ?: return "false"

        val latch = CountDownLatch(1)
        var success = false

        val executor = ContextCompat.getMainExecutor(activity)
        val callback = object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                success = true
                latch.countDown()
            }
            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                latch.countDown()
            }
            override fun onAuthenticationFailed() {
                // Individual attempt failed (e.g. finger not recognised).
                // BiometricPrompt keeps the dialog open for retries, so we
                // do NOT count down here — wait for success or final error.
            }
        }

        activity.runOnUiThread {
            val prompt = BiometricPrompt(fragmentActivity, executor, callback)
            val info = BiometricPrompt.PromptInfo.Builder()
                .setTitle("Authenticate")
                .setSubtitle(reason)
                .setNegativeButtonText("Cancel")
                .setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
                .build()
            prompt.authenticate(info)
        }

        latch.await(60, TimeUnit.SECONDS)
        return if (success) "true" else "false"
    }
}
