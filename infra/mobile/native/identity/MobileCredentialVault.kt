package org.openvietgis.secure

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Refresh-only vault, app-private and excluded from backup. No plaintext fallback. */
class MobileCredentialVault(private val activity: Activity, messenger: BinaryMessenger) {
    private val channel = MethodChannel(messenger, "org.openvietgis/mobile_identity_vault")
    private val alias = "org.openvietgis.mobile.refresh.v1"
    private val directory = File(activity.noBackupFilesDir, "mobile-identity-v1")
    private val scopePattern = Regex("[a-f0-9]{64}")
    private val refreshPattern = Regex("ovg_mr_[A-Za-z0-9_-]{43}")

    init {
        channel.setMethodCallHandler { call, result ->
            try {
                val scope = call.argument<String>("scope")
                if (scope == null || !scopePattern.matches(scope)) {
                    result.error("INVALID_SCOPE", "Invalid vault scope", null)
                } else when (call.method) {
                    "save" -> {
                        val token = call.argument<String>("refresh")
                        if (token == null || !refreshPattern.matches(token)) throw IllegalArgumentException()
                        save(scope, token); result.success(null)
                    }
                    "take" -> result.success(take(scope))
                    "delete" -> { delete(scope); result.success(null) }
                    else -> result.notImplemented()
                }
            } catch (_: Exception) {
                result.error("VAULT_UNAVAILABLE", "Secure credential storage unavailable", null)
            }
        }
    }
    private fun file(scope: String) = AtomicFile(File(directory, scope))
    private fun unlocked() {
        if (Build.VERSION.SDK_INT < 31) throw IllegalStateException()
        val guard = activity.getSystemService(Context.KEYGUARD_SERVICE) as KeyguardManager
        if (!guard.isDeviceSecure || guard.isDeviceLocked) throw IllegalStateException()
    }
    private fun delete(scope: String) {
        val f = file(scope)
        f.delete()
        val base = f.baseFile
        if (base.exists() || File(base.path + ".bak").exists() || File(base.path + ".new").exists()) throw IllegalStateException()
    }
    private fun key(create: Boolean): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val current = store.getKey(alias, null)
        if (current is SecretKey) return current
        if (!create) throw IllegalStateException()
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)
            .setUnlockedDeviceRequired(true)
            .build())
        return gen.generateKey()
    }
    private fun save(scope: String, refresh: String) {
        unlocked()
        if (!directory.exists() && !directory.mkdirs()) throw IllegalStateException()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key(true))
        cipher.updateAAD(scope.toByteArray(Charsets.US_ASCII))
        val bytes = refresh.toByteArray(Charsets.US_ASCII)
        try {
            val encrypted = cipher.doFinal(bytes)
            val iv = cipher.iv
            if (iv.size != 12) throw IllegalStateException()
            val f = file(scope)
            val stream = f.startWrite()
            try { stream.write(iv + encrypted); f.finishWrite(stream) }
            catch (e: Exception) { f.failWrite(stream); throw e }
        } finally { bytes.fill(0) }
    }
    // Destructive read: a crash or uncertain refresh must not replay an old token.
    private fun take(scope: String): String? {
        unlocked()
        val f = file(scope)
        if (!f.baseFile.exists() && !File(f.baseFile.path + ".bak").exists()) return null
        val raw = f.openRead().use { input ->
            val buffer = ByteArray(128)
            var n = 0
            while (n < buffer.size) {
                val count = input.read(buffer, n, buffer.size - n)
                if (count < 0) break
                n += count
            }
            if (n != 78 || input.read() != -1) throw IllegalStateException()
            buffer.copyOf(n)
        }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(false), GCMParameterSpec(128, raw.copyOfRange(0,12)))
        cipher.updateAAD(scope.toByteArray(Charsets.US_ASCII))
        val clear = cipher.doFinal(raw.copyOfRange(12,raw.size))
        try {
            val token = clear.toString(Charsets.US_ASCII)
            if (!refreshPattern.matches(token)) throw IllegalStateException()
            delete(scope)
            return token
        } finally { clear.fill(0); raw.fill(0) }
    }
    fun close() { channel.setMethodCallHandler(null) }
}
