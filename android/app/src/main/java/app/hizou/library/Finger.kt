package app.hizou.library

import android.app.Activity
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Opening Hizou with a fingerprint. The password is encrypted with a key that never leaves the
 * phone's own key store, and that store only uses it right after a finger it knows was on the
 * sensor. Adding another finger in Android's settings makes the key useless for good.
 */
object Finger {
    private const val NAME = "hizou.gate"
    private const val HOW = "AES/GCM/NoPadding"

    private fun store() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    fun drop() { runCatching { store().deleteEntry(NAME) } }

    /** "" if it works here, "none" without a good enough sensor, "empty" if Android knows no finger yet. */
    fun can(activity: Activity): String {
        if (Build.VERSION.SDK_INT < 29) return if (activity.packageManager.hasSystemFeature(PackageManager.FEATURE_FINGERPRINT)) "" else "none"
        val all = activity.getSystemService(BiometricManager::class.java) ?: return "none"
        @Suppress("DEPRECATION")
        val now = if (Build.VERSION.SDK_INT >= 30) all.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG) else all.canAuthenticate()
        return when (now) {
            BiometricManager.BIOMETRIC_SUCCESS -> ""
            BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED -> "empty"
            else -> "none"
        }
    }

    private fun fresh(): SecretKey {
        drop()
        val spec = KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).setKeySize(256)
            .setUserAuthenticationRequired(true).setInvalidatedByBiometricEnrollment(true)
        // Every single use asks for the finger.
        if (Build.VERSION.SDK_INT >= 30) spec.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run { init(spec.build()); generateKey() }
    }

    /** Asks for the finger, then encrypts the password. `done` gets the result, or why there is none. */
    fun keep(activity: Activity, secret: String, done: (String?, String?) -> Unit) {
        val cipher = try { Cipher.getInstance(HOW).apply { init(Cipher.ENCRYPT_MODE, fresh()) } } catch (e: Exception) { drop(); return done(null, "broken") }
        ask(activity, activity.said(R.string.finger_keep), cipher, done) { c ->
            val text = c.doFinal(secret.toByteArray())
            Base64.encodeToString(byteArrayOf(c.iv.size.toByte()) + c.iv + text, Base64.NO_WRAP)
        }
    }

    /** Asks for the finger, then gives the password back. "gone": the key doesn't work any more. */
    fun open(activity: Activity, data: String, done: (String?, String?) -> Unit) {
        val all: ByteArray
        val cipher: Cipher
        try {
            all = Base64.decode(data, Base64.NO_WRAP)
            val key = store().getKey(NAME, null) as SecretKey
            cipher = Cipher.getInstance(HOW).apply { init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, all, 1, all[0].toInt())) }
        } catch (e: Exception) {
            return done(null, "gone")
        }
        ask(activity, activity.said(R.string.finger_open), cipher, done) { c -> String(c.doFinal(all, 1 + all[0], all.size - 1 - all[0])) }
    }

    private fun ask(activity: Activity, title: String, cipher: Cipher, done: (String?, String?) -> Unit, use: (Cipher) -> String) {
        val turn = activity.mainExecutor
        val ask = BiometricPrompt.Builder(activity).setTitle(title).setNegativeButton(activity.said(R.string.finger_password), turn) { _, _ -> done(null, "") }
        if (Build.VERSION.SDK_INT >= 29) ask.setConfirmationRequired(false)
        if (Build.VERSION.SDK_INT >= 30) ask.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
        try {
            ask.build().authenticate(BiometricPrompt.CryptoObject(cipher), CancellationSignal(), turn, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    val got = runCatching { use(result.cryptoObject!!.cipher!!) }.getOrNull()
                    done(got, if (got == null) "gone" else null)
                }

                override fun onAuthenticationError(code: Int, text: CharSequence?) {
                    val quiet = code == BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED || code == BiometricPrompt.BIOMETRIC_ERROR_CANCELED
                    done(null, if (quiet) "" else if (text.isNullOrBlank()) "broken" else text.toString())
                }
            })
        } catch (e: Exception) {
            done(null, "broken")
        }
    }
}
