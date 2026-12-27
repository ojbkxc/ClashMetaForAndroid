package com.github.kr328.clash.v2board

import android.content.SharedPreferences
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.annotation.RequiresApi
import org.json.JSONObject
import java.security.KeyStore
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

internal data class SessionCredentials(val auth: String = "", val token: String = "", val origin: String = "", val apiOrigin: String = origin) {
    val valid: Boolean get() = auth.isNotBlank() && auth.length <= 16384 && token.length <= 16384 &&
        PanelEndpoints.isBound(origin, apiOrigin)
    override fun toString(): String = "SessionCredentials(redacted)"
}

/** Never migrate an unbound legacy credential by guessing the server it came from. */
internal class SecureCredentialStore(private val prefs: SharedPreferences) {
    fun load(): SessionCredentials {
        val loaded = if (Build.VERSION.SDK_INT >= 23) runCatching {
            val value = prefs.getString(SEALED, null) ?: return@runCatching SessionCredentials()
            require(value.length <= 140_000)
            val key = Api23.key(create = false) ?: return@runCatching SessionCredentials()
            val plain = SessionCipher.open(key, Base64.decode(value, Base64.NO_WRAP))
            val data = JSONObject(plain.toString(Charsets.UTF_8))
            val origin = data.getString("origin")
            // Old credentials were authorized only for their stored same-origin endpoint.
            // A new split-origin binding must be established through fresh panel login.
            SessionCredentials(data.getString("auth"), data.getString("token"), origin, data.optString("api_origin", origin))
        }.getOrDefault(SessionCredentials()) else SessionCredentials()
        // Old plaintext auth/token weren't bound to a verified origin. Clear them even if
        // Android Keystore is not usable. A new login will reconstruct the session.
        val edit = prefs.edit().remove("auth_data").remove("user_token").remove("auth_origin")
        if (!loaded.valid) edit.remove(SEALED)
        edit.commit()
        return loaded.takeIf { it.valid } ?: SessionCredentials()
    }

    fun save(value: SessionCredentials) {
        val sealed = if (value.valid && Build.VERSION.SDK_INT >= 23) runCatching {
            val key = requireNotNull(Api23.key(create = true))
            val json = JSONObject().put("auth", value.auth).put("token", value.token).put("origin", value.origin).put("api_origin", value.apiOrigin)
            Base64.encodeToString(SessionCipher.seal(key, json.toString().toByteArray(Charsets.UTF_8)), Base64.NO_WRAP)
        }.getOrNull() else null
        // On unsupported or unavailable Android Keystore, keep a working login only
        // in this process, never fall back to storing plaintext.
        val edit = prefs.edit().remove("auth_data").remove("user_token").remove("auth_origin")
        if (sealed == null) edit.remove(SEALED) else edit.putString(SEALED, sealed)
        edit.commit()
    }

    companion object {
        private const val SEALED = "sealed_credentials_v1"
    }

    @RequiresApi(23)
    private object Api23 {
        private const val ALIAS = "lxseek.v2board.session.v1"
        fun key(create: Boolean): SecretKey? {
            val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
            if (!create) return null
            return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
                init(KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setRandomizedEncryptionRequired(true)
                    .setKeySize(256)
                    .build())
            }.generateKey()
        }
    }
}
