package com.github.kr328.clash.v2board

import android.content.Context
import com.github.kr328.clash.common.store.Store
import com.github.kr328.clash.common.store.asStoreProvider

data class SessionIdentity(val auth: String, val origin: String, val apiOrigin: String = origin, val revision: Long = 0) {
    override fun toString(): String = "SessionIdentity(redacted)"
}

class V2BoardSession(context: Context) {
    private val preferences = context.getSharedPreferences(FILE_NAME, Context.MODE_PRIVATE)
    private val store = Store(preferences.asStoreProvider())
    private val credentialStore = SecureCredentialStore(preferences)
    @Volatile private var credentials = credentialStore.load()
    private var sessionRevision = 0L
    private val verifiedBalance = VerifiedBalance()

    val authData: String get() = credentials.auth
    val userToken: String get() = credentials.token
    val authOrigin: String get() = credentials.origin
    @Synchronized fun identity(): SessionIdentity = credentials.let { SessionIdentity(it.auth, it.origin, it.apiOrigin, sessionRevision) }
    private fun configured(origin: String): Boolean = origin.isNotBlank() &&
        (origin == ConfigManager.getServerUrl() || origin in ConfigManager.getDomains())
    @Synchronized fun isCurrent(identity: SessionIdentity): Boolean = identity.auth.isNotBlank() && configured(identity.origin) && PanelEndpoints.isBound(identity.origin, identity.apiOrigin) && this.identity() == identity

    var email: String by store.string(
        key = "email",
        defaultValue = "",
    )

    var planName: String by store.string(
        key = "plan_name",
        defaultValue = "",
    )

    var resetDay: Int by store.int(
        key = "reset_day",
        defaultValue = 0,
    )

    var expiredAt: Long by store.long(
        key = "expired_at",
        defaultValue = 0L,
    )

    /** Null means no verified amount for this account/session in this process. */
    val balance: Int?
        @Synchronized get() = verifiedBalance.current()

    var hasEverLoggedIn: Boolean by store.boolean(
        key = "has_ever_logged_in",
        defaultValue = false,
    )

    // 存储当前登录用户对应的订阅UUID，用于多账号场景下精确匹配订阅
    var v2boardProfileUuid: String by store.string(
        key = "v2board_profile_uuid",
        defaultValue = "",
    )

    // email → profile UUID 映射（JSON格式），用于多账号切换时找到各自的订阅
    private var profileUuidByEmail: String by store.string(
        key = "profile_uuid_by_email",
        defaultValue = "{}",
    )

    /**
     * 根据 email 查找对应的订阅 UUID
     */
    private fun getProfileUuidForEmail(email: String): String? {
        if (email.isBlank()) return null
        return try {
            val json = org.json.JSONObject(profileUuidByEmail)
            val key = accountKey(email) ?: return null
            json.optString(key, "").takeIf { it.isNotBlank() }
        } catch (_: Exception) {
            null
        }
    }

    private fun accountKey(account: String): String? =
        credentials.let { value ->
            if (!value.valid) null else {
                val scope = if (value.origin == value.apiOrigin) value.origin else "${value.origin}|${value.apiOrigin}"
                "$scope|${account.trim().lowercase(java.util.Locale.ROOT)}"
            }
        }

    val isLoggedIn: Boolean get() = credentials.let { it.valid && configured(it.origin) }

    init {
        if (!isLoggedIn) {
            credentials = SessionCredentials()
            credentialStore.save(credentials)
            resetAccount()
        }
    }

    @Synchronized
    fun bindProfile(identity: SessionIdentity, uuid: String): Boolean {
        if (!isCurrent(identity)) return false
        val account = email.trim()
        if (account.isNotBlank()) {
            val mappings = runCatching { org.json.JSONObject(profileUuidByEmail) }
                .getOrElse { org.json.JSONObject() }
            accountKey(account)?.let { key ->
                mappings.put(key, uuid)
                profileUuidByEmail = mappings.toString()
            }
        }
        v2boardProfileUuid = uuid
        return true
    }

    @Synchronized
    fun save(authData: String, userToken: String, email: String, origin: String, apiOrigin: String) {
        val candidate = SessionCredentials(authData, userToken, origin, apiOrigin)
        if (!candidate.valid || !configured(candidate.origin)) return
        // Even a newly verified login that returns the same token is a new
        // session for in-flight requests and account metadata.
        sessionRevision++
        resetAccount()
        credentials = candidate
        credentialStore.save(candidate)
        if (email.isNotBlank()) selectAccount(email)
        hasEverLoggedIn = true
    }

    private fun selectAccount(account: String) {
        if (account.isBlank() || email.equals(account.trim(), ignoreCase = true)) return
        resetAccount()
        email = account.trim()
        v2boardProfileUuid = getProfileUuidForEmail(email).orEmpty()
    }

    @Synchronized
    fun updateSubscription(identity: SessionIdentity, data: org.json.JSONObject): Boolean {
        if (!isCurrent(identity)) return false
        // A verified native login may already identify its account. Do not
        // let a stale/mismatched subscription response relabel that session
        // or its profile mapping before applying any account metadata.
        val responseEmail = if (data.isNull("email")) null else {
            data.opt("email") as? String ?: return false
        }
        if (!PanelAccountBinding.accepts(email, responseEmail)) return false
        responseEmail?.let(::selectAccount)
        planName = data.optJSONObject("plan")?.optString("name", "").orEmpty()
        resetDay = data.optInt("reset_day", 0)
        expiredAt = java.util.concurrent.TimeUnit.SECONDS.toMillis(data.optLong("expired_at", 0L).coerceAtLeast(0))
        return true
    }

    @Synchronized
    internal fun beginBalanceRefresh(identity: SessionIdentity): VerifiedBalance.Ticket? {
        if (!isCurrent(identity)) return null
        return verifiedBalance.begin()
    }

    @Synchronized
    internal fun updateBalance(identity: SessionIdentity, request: VerifiedBalance.Ticket, amount: Int, responseEmail: String?): Boolean {
        if (!isCurrent(identity)) return false
        // A user/info response for an explicitly different account cannot amend
        // this wallet, even if the same credential happened to be returned.
        if (!responseEmail.isNullOrBlank() && email.isNotBlank() &&
            !email.equals(responseEmail.trim(), ignoreCase = true)) {
            verifiedBalance.invalidate(request)
            return false
        }
        return verifiedBalance.accept(request, amount)
    }

    private fun resetAccount() {
        email = ""
        planName = ""
        resetDay = 0
        expiredAt = 0L
        verifiedBalance.clear()
        preferences.edit().remove("balance").apply()
        v2boardProfileUuid = ""
    }

    @Synchronized
    fun clear() {
        sessionRevision++
        credentials = SessionCredentials()
        credentialStore.save(credentials)
        // Keep the account-specific mappings, never the previous active identity.
        resetAccount()
    }

    companion object {
        private const val FILE_NAME = "v2board_session"
    }
}
