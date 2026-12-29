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

    /**
     * Report success only if the new ciphertext was committed, the previous
     * ciphertext was durably removed, or its dedicated key was invalidated.
     * Never install a candidate in memory on an unverified failure.
     */
    fun save(value: SessionCredentials): CredentialPersistence = persistCredentialChange(
        valid = value.valid,
        seal = {
            if (Build.VERSION.SDK_INT >= 23) {
                val key = requireNotNull(Api23.key(create = true))
                val json = JSONObject().put("auth", value.auth).put("token", value.token)
                    .put("origin", value.origin).put("api_origin", value.apiOrigin)
                Base64.encodeToString(SessionCipher.seal(key, json.toString().toByteArray(Charsets.UTF_8)), Base64.NO_WRAP)
            } else null
        },
        write = { sealed ->
            // Credential and account metadata are one durable preference
            // transaction. A crash can never pair the new sealed account
            // with the previously persisted email/plan.
            val edit = prefs.edit().remove("auth_data").remove("user_token").remove("auth_origin")
                .remove("email").remove("plan_name").remove("reset_day").remove("expired_at").remove("balance")
            if (sealed == null) edit.remove(SEALED) else edit.putString(SEALED, sealed)
            edit.commit()
        },
        retireAlias = { Build.VERSION.SDK_INT >= 23 && Api23.retire() },
    )

    companion object {
        private const val SEALED = "sealed_credentials_v1"
    }

    @RequiresApi(23)
    private object Api23 {
        private const val ALIAS = "lxseek.v2board.session.v1"

        // Only this account's dedicated ciphertext alias; never delete other
        // keystore entries. A fresh KeyStore receipt proves the key is absent.
        fun retire(): Boolean {
            val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            if (store.containsAlias(ALIAS)) store.deleteEntry(ALIAS)
            val verified = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            return !verified.containsAlias(ALIAS) && verified.getKey(ALIAS, null) == null
        }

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


/** Logout is Persisted when the sealed record is durably removed, or
 * MemoryOnly when its inaccessible key is the only confirmed receipt. */
internal enum class CredentialPersistence { Persisted, MemoryOnly, Failed }

/** Small deterministic durability policy; adapters report real receipts only.
 * Android SharedPreferences can mutate its in-process map even if commit()
 * reports false. Never infer disk durability from a read of that map. */
internal fun persistCredentialChange(
    valid: Boolean,
    seal: () -> String?,
    write: (String?) -> Boolean,
    retireAlias: () -> Boolean,
): CredentialPersistence {
    val ciphertext = if (valid) try { seal() } catch (_: Exception) { null } else null
    fun commit(sealed: String?): Boolean = try { write(sealed) } catch (_: Exception) { false }
    if (ciphertext != null && commit(ciphertext)) return CredentialPersistence.Persisted

    // A failed ciphertext commit might have updated memory (and possibly
    // partially reached storage). Explicitly remove it and the old record.
    if (commit(null)) return if (valid) CredentialPersistence.MemoryOnly else CredentialPersistence.Persisted
    // Deleting the dedicated key is a safe fallback only after a fresh
    // independent readback. Failure/unavailable keystore is never success.
    val retired = try { retireAlias() } catch (_: Exception) { false }
    return if (retired) CredentialPersistence.MemoryOnly else CredentialPersistence.Failed
}
