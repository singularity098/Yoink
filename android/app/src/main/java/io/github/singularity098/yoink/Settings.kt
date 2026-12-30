package io.github.singularity098.yoink

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Settings, in SharedPreferences. The GitHub token is encrypted with a key
 * that lives in the Android Keystore (the phone's keyring) and never
 * leaves it.
 */
class Settings(context: Context) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
    private val saved = context.getSharedPreferences("saved_apks", Context.MODE_PRIVATE)

    var theme: Int
        get() = prefs.getInt("theme", 0)
        set(v) = prefs.edit().putInt("theme", v).apply()

    /** Check every app for updates when Yoink opens. */
    var checkOnStart: Boolean
        get() = prefs.getBoolean("check_on_start", true)
        set(v) = prefs.edit().putBoolean("check_on_start", v).apply()

    /** The fingerprint of the token whose (read-only) access warning was dismissed; another token warns again. */
    var tokenWarningDismissed: String
        get() = prefs.getString("token_warning_dismissed", null).orEmpty()
        set(v) = prefs.edit().putString("token_warning_dismissed", v).apply()

    /** Download every app in a plan before installing any, so the installs come one after another. */
    var downloadFirst: Boolean
        get() = prefs.getBoolean("download_first", false)
        set(v) = prefs.edit().putBoolean("download_first", v).apply()

    /** Download several apps at once. */
    var parallelDownloads: Boolean
        get() = prefs.getBoolean("parallel_downloads", false)
        set(v) = prefs.edit().putBoolean("parallel_downloads", v).apply()

    /** Whether Yoink has asked for the notifications permission (Android 13+), to ask once. */
    var askedNotifications: Boolean
        get() = prefs.getBoolean("asked_notifications", false)
        set(v) = prefs.edit().putBoolean("asked_notifications", v).apply()

    /** The order of the list: one of [Sort]'s keys. */
    var sort: String
        get() = prefs.getString("sort", null) ?: Sort.Added.key
        set(v) = prefs.edit().putString("sort", v).apply()

    var sortReversed: Boolean
        get() = prefs.getBoolean("sort_reversed", false)
        set(v) = prefs.edit().putBoolean("sort_reversed", v).apply()

    /** How the list is split into sections: one of [Grouping]'s keys. */
    var groupBy: String
        get() = prefs.getString("group_by", null) ?: Grouping.Group.key
        set(v) = prefs.edit().putString("group_by", v).apply()

    /** The sections folded away, by [Section.key]. */
    var collapsed: Set<String>
        get() = prefs.getStringSet("collapsed", null).orEmpty().toSet()
        set(v) = prefs.edit().putStringSet("collapsed", v).apply()

    /** The folder (a document tree URI) installed APKs are copied to; null: none. */
    var apkFolder: String?
        get() = prefs.getString("apk_folder", null)
        set(v) = prefs.edit().apply { if (v == null) remove("apk_folder") else putString("apk_folder", v) }.apply()

    /** The name of the APK last saved to the folder for app [id], to replace it with the next. */
    fun savedApk(id: String): String? = saved.getString(id, null)

    fun setSavedApk(id: String, name: String?) =
        saved.edit().apply { if (name == null) remove(id) else putString(id, name) }.apply()

    var token: String?
        get() = prefs.getString("token", null)?.let { runCatching { decrypt(it) }.getOrNull() }
        set(v) {
            if (v.isNullOrBlank()) prefs.edit().remove("token").apply()
            else prefs.edit().putString("token", encrypt(v.trim())).apply()
        }

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build()
        )
        return gen.generateKey()
    }

    private fun encrypt(text: String): String {
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.ENCRYPT_MODE, key())
        val out = c.iv + c.doFinal(text.toByteArray())
        return Base64.encodeToString(out, Base64.NO_WRAP)
    }

    private fun decrypt(stored: String): String {
        val bytes = Base64.decode(stored, Base64.NO_WRAP)
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, 12))
        return c.doFinal(bytes, 12, bytes.size - 12).decodeToString()
    }

    private companion object {
        const val ALIAS = "yoink-token"
    }
}
