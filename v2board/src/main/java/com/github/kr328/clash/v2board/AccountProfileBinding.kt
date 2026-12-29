package com.github.kr328.clash.v2board

import com.github.kr328.clash.common.util.AccountImportFence
import java.util.Locale
import java.util.UUID

/** A confirmed installed account association, never a legacy UUID-only guess. */
class AccountProfileBinding private constructor(val uuid: String, val sourceSha256: String) {
    fun matches(profileUuid: String, source: String): Boolean =
        uuid == profileUuid && sourceSha256 == AccountImportFence.digest(source)
    override fun toString(): String = "AccountProfileBinding(redacted)"
    companion object {
        fun read(uuid: String, sourceSha256: String): AccountProfileBinding? {
            val canonical = try { UUID.fromString(uuid).toString() } catch (_: IllegalArgumentException) { return null }
            return if (canonical == uuid && sourceSha256.matches(Regex("[0-9a-f]{64}")))
                AccountProfileBinding(uuid, sourceSha256) else null
        }
        fun confirmed(uuid: String, source: String): AccountProfileBinding? =
            read(uuid, AccountImportFence.digest(source))
        internal fun accountKey(origin: String, apiOrigin: String, account: String): String? =
            if (origin.isBlank() || apiOrigin.isBlank() || account.isBlank()) null else
                AccountImportFence.digest("panel-account-v1\u0000$origin\u0000$apiOrigin\u0000${account.trim().lowercase(Locale.ROOT)}")
    }
}

class AccountProfileSync internal constructor(
    val generation: String,
    val binding: AccountProfileBinding?,
    internal val accountKey: String?,
    internal val sourceSha256: String,
) {
    override fun toString(): String = "AccountProfileSync(redacted)"
}
