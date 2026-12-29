package com.github.kr328.clash.v2board

import android.content.Context
import com.github.kr328.clash.common.store.Store
import com.github.kr328.clash.common.store.asStoreProvider
import com.github.kr328.clash.common.util.AccountImportFence

data class SessionIdentity(val auth: String, val origin: String, val apiOrigin: String = origin, val revision: Long = 0) {
    override fun toString(): String = "SessionIdentity(redacted)"
}

class V2BoardSession(context: Context) {
    private val filesDir = context.filesDir
    private var currentImport: AccountProfileSync? = null
    // Failed explicit account transition must not let a delayed request for
    // the retained old credentials start a fresh import behind the user's back.
    private var accountTransitionPending = false
    private val preferences = context.getSharedPreferences(FILE_NAME, Context.MODE_PRIVATE)
    private val store = Store(preferences.asStoreProvider())
    private val credentialStore = SecureCredentialStore(preferences)
    @Volatile private var credentials = credentialStore.load()
    // The session can be valid without being safely written to disk.
    @Volatile var loginPersisted: Boolean = credentials.valid
        private set
    private var sessionRevision = 0L
    private val verifiedBalance = VerifiedBalance()

    val authData: String get() = credentials.auth
    val userToken: String get() = credentials.token
    val authOrigin: String get() = credentials.origin
    @Synchronized fun identity(): SessionIdentity = credentials.let { SessionIdentity(it.auth, it.origin, it.apiOrigin, sessionRevision) }
    private fun configured(origin: String): Boolean = origin.isNotBlank() &&
        (origin == ConfigManager.getServerUrl() || origin in ConfigManager.getDomains())
    @Synchronized fun isCurrent(identity: SessionIdentity): Boolean = identity.auth.isNotBlank() && configured(identity.origin) && PanelEndpoints.isBound(identity.origin, identity.apiOrigin) && this.identity() == identity

    // The retained identity may be used to retry an explicit transition,
    // not to authorize background requests from the old account.
    @Synchronized internal fun canRefresh(identity: SessionIdentity): Boolean =
        !accountTransitionPending && isCurrent(identity)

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

    // Previous UUID-only mappings remain on disk without authorizing reuse.
    private val confirmedBindingsKey = "confirmed_profile_bindings_v1"

    private fun accountKey(account: String): String? = credentials.let { value ->
        if (!value.valid) null else AccountProfileBinding.accountKey(value.origin, value.apiOrigin, account)
    }

    val isLoggedIn: Boolean get() = credentials.let { it.valid && configured(it.origin) }

    init {
        revokeImport()
        if (!isLoggedIn) {
            val revokedOrigin = credentials.valid
            credentials = SessionCredentials()
            loginPersisted = false
            // Preserve the previous origin-revocation policy, but do not
            // proactively retire a valid key on a temporary load failure.
            // Startup is not an explicit logout receipt.
            if (revokedOrigin) credentialStore.save(credentials)
            resetAccount()
        }
    }

    private fun revokeImport(): Boolean {
        currentImport = null
        return AccountImportFence.revoke(filesDir)
    }

    @Synchronized
    fun confirmedProfileBinding(identity: SessionIdentity): AccountProfileBinding? {
        if (!isCurrent(identity) || accountTransitionPending) return null
        val key = accountKey(email) ?: return null
        return try {
            val row = org.json.JSONObject(preferences.getString(confirmedBindingsKey, "{}") ?: "{}")
                .optJSONObject(key) ?: return null
            AccountProfileBinding.read(row.optString("uuid"), row.optString("sourceSha256"))
        } catch (_: Exception) { null }
    }

    @Synchronized
    fun beginProfileSync(identity: SessionIdentity, source: String): AccountProfileSync? {
        if (!isCurrent(identity) || accountTransitionPending) return null
        if (!revokeImport()) return null
        val generation = AccountImportFence.issue(filesDir, source) ?: return null
        return AccountProfileSync(generation, confirmedProfileBinding(identity),
            accountKey(email), AccountImportFence.digest(source)).also { currentImport = it }
    }

    @Synchronized
    fun isProfileSyncCurrent(identity: SessionIdentity, ticket: AccountProfileSync, source: String): Boolean =
        isCurrent(identity) && currentImport === ticket && ticket.accountKey == accountKey(email) &&
            ticket.sourceSha256 == AccountImportFence.digest(source) &&
            AccountImportFence.matches(filesDir, ticket.generation, source)

    @Synchronized
    fun bindProfile(identity: SessionIdentity, ticket: AccountProfileSync, uuid: String, source: String): Boolean {
        if (!isProfileSyncCurrent(identity, ticket, source)) return false
        // A missing account identifier cannot authorize account-plan display.
        // The valid authenticated subscription may still be imported.
        val key = ticket.accountKey ?: return true
        val binding = AccountProfileBinding.confirmed(uuid, source) ?: return false
        val mappings = try {
            org.json.JSONObject(preferences.getString(confirmedBindingsKey, "{}") ?: "{}")
        } catch (_: Exception) { org.json.JSONObject() }
        mappings.put(key, org.json.JSONObject().put("uuid", binding.uuid).put("sourceSha256", binding.sourceSha256))
        return preferences.edit().putString(confirmedBindingsKey, mappings.toString()).commit()
    }

    @Synchronized
    fun finishProfileSync(ticket: AccountProfileSync) {
        if (currentImport === ticket) revokeImport()
    }

    @Synchronized
    fun save(authData: String, userToken: String, email: String, origin: String, apiOrigin: String,
             prepare: () -> Boolean = { true }): Boolean {
        val candidate = SessionCredentials(authData, userToken, origin, apiOrigin)
        if (!candidate.valid || !configured(candidate.origin)) return false
        // Even a newly verified login that returns the same token is a new
        // session for in-flight requests and account metadata.
        accountTransitionPending = true
        if (!revokeImport() || !prepare()) return false
        val persistence = credentialStore.save(candidate)
        if (persistence == CredentialPersistence.Failed) {
            // commit() could have changed the in-memory preference map.
            // Retain the old identity only for an explicit retry; no old
            // account metadata or subscription writes are allowed.
            loginPersisted = false
            verifiedBalance.clear()
            return false
        }
        // Both a durable receipt and a verified key retirement prevent
        // ambiguous old credentials, but we also require an in-process
        // metadata reset before accepting the new account.
        try { resetAccount() } catch (_: Exception) {
            loginPersisted = false
            verifiedBalance.clear()
            return false
        }
        sessionRevision++
        credentials = candidate
        loginPersisted = persistence == CredentialPersistence.Persisted
        // Credential acceptance does not depend on optional metadata.
        // A failed email write is blank or matches the newly verified account,
        // and may be rediscovered by the verified panel response.
        try { if (email.isNotBlank()) this.email = email.trim() } catch (_: Exception) { }
        try { hasEverLoggedIn = true } catch (_: Exception) { }
        accountTransitionPending = false
        return true
    }

    private fun selectAccount(account: String): Boolean {
        if (account.isBlank() || email.equals(account.trim(), ignoreCase = true)) return true
        if (!revokeImport()) return false
        resetAccount()
        email = account.trim()
        return true
    }

    @Synchronized
    fun updateSubscription(identity: SessionIdentity, data: org.json.JSONObject): Boolean {
        if (!isCurrent(identity) || accountTransitionPending) return false
        // A verified native login may already identify its account. Do not
        // let a stale/mismatched subscription response relabel that session
        // or its profile mapping before applying any account metadata.
        val responseEmail = if (data.isNull("email")) null else {
            data.opt("email") as? String ?: return false
        }
        if (!PanelAccountBinding.accepts(email, responseEmail)) return false
        if (responseEmail != null && !selectAccount(responseEmail)) return false
        planName = data.optJSONObject("plan")?.optString("name", "").orEmpty()
        resetDay = data.optInt("reset_day", 0)
        expiredAt = java.util.concurrent.TimeUnit.SECONDS.toMillis(data.optLong("expired_at", 0L).coerceAtLeast(0))
        return true
    }

    @Synchronized
    fun markSubscriptionAbsent(identity: SessionIdentity, data: org.json.JSONObject): Boolean {
        if (!isCurrent(identity) || accountTransitionPending || !revokeImport()) return false
        if (!updateSubscription(identity, data)) return false
        planName = ""
        resetDay = 0
        expiredAt = 0L
        return true
    }

    @Synchronized
    internal fun beginBalanceRefresh(identity: SessionIdentity): VerifiedBalance.Ticket? {
        if (!isCurrent(identity) || accountTransitionPending) return null
        return verifiedBalance.begin()
    }

    @Synchronized
    internal fun updateBalance(identity: SessionIdentity, request: VerifiedBalance.Ticket, amount: Int, responseEmail: String?): Boolean {
        if (!isCurrent(identity) || accountTransitionPending) return false
        // A user/info response for an explicitly different account cannot amend
        // this wallet, even if the same credential happened to be returned.
        if (!responseEmail.isNullOrBlank() && email.isNotBlank() &&
            !email.equals(responseEmail.trim(), ignoreCase = true)) {
            verifiedBalance.invalidate(request)
            return false
        }
        val accepted = verifiedBalance.accept(request, amount)
        if (accepted && email.isBlank() && !responseEmail.isNullOrBlank()) {
            if (!revokeImport()) {
                verifiedBalance.invalidate(request)
                return false
            }
            email = responseEmail.trim()
        }
        return accepted
    }

    private fun resetAccount() {
        email = ""
        planName = ""
        resetDay = 0
        expiredAt = 0L
        verifiedBalance.clear()
        preferences.edit().remove("balance").apply()
    }

    @Synchronized
    fun clear(prepare: () -> Boolean = { true }): Boolean {
        accountTransitionPending = true
        if (!revokeImport() || !prepare()) return false
        if (credentialStore.save(SessionCredentials()) == CredentialPersistence.Failed) {
            loginPersisted = false
            verifiedBalance.clear()
            return false
        }
        sessionRevision++
        credentials = SessionCredentials()
        loginPersisted = false
        // No account is installed, and a real storage/key-retirement receipt
        // prevents old credentials being loaded. Metadata is best-effort here;
        // the next successful login must clear it before accepting an account.
        try { resetAccount() } catch (_: Exception) { verifiedBalance.clear() }
        accountTransitionPending = false
        return true
    }

    companion object {
        private const val FILE_NAME = "v2board_session"
    }
}
