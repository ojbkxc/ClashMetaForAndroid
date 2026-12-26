package com.github.kr328.clash.v2board

import android.content.Context
import com.github.kr328.clash.common.store.Store
import com.github.kr328.clash.common.store.asStoreProvider

class V2BoardSession(context: Context) {
    private val store = Store(
        context
            .getSharedPreferences(FILE_NAME, Context.MODE_PRIVATE)
            .asStoreProvider()
    )

    var authData: String by store.string(
        key = "auth_data",
        defaultValue = "",
    )

    var userToken: String by store.string(
        key = "user_token",
        defaultValue = "",
    )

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

    var balance: Int by store.int(
        key = "balance",
        defaultValue = 0,
    )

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
            val key = json.keys().asSequence().firstOrNull { it.equals(email.trim(), ignoreCase = true) }
                ?: return null
            json.optString(key, "").takeIf { it.isNotBlank() }
        } catch (_: Exception) {
            null
        }
    }

    val isLoggedIn: Boolean
        get() = authData.isNotBlank()

    @Synchronized
    fun bindProfile(auth: String, uuid: String): Boolean {
        if (auth.isBlank() || auth != authData) return false
        val account = email.trim()
        if (account.isNotBlank()) {
            val mappings = runCatching { org.json.JSONObject(profileUuidByEmail) }
                .getOrElse { org.json.JSONObject() }
            val key = mappings.keys().asSequence().firstOrNull { it.equals(account, ignoreCase = true) }
            mappings.put(key ?: account, uuid)
            profileUuidByEmail = mappings.toString()
        }
        v2boardProfileUuid = uuid
        return true
    }

    @Synchronized
    fun save(authData: String, userToken: String, email: String = "") {
        if (this.authData != authData) resetAccount()
        this.authData = authData
        this.userToken = userToken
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
    fun updateSubscription(auth: String, data: org.json.JSONObject): Boolean {
        if (auth.isBlank() || authData != auth) return false
        if (!data.isNull("email")) selectAccount(data.optString("email"))
        planName = data.optJSONObject("plan")?.optString("name", "").orEmpty()
        resetDay = data.optInt("reset_day", 0)
        expiredAt = java.util.concurrent.TimeUnit.SECONDS.toMillis(data.optLong("expired_at", 0L).coerceAtLeast(0))
        return true
    }

    @Synchronized
    fun updateBalance(auth: String, amount: Int): Boolean {
        if (auth.isBlank() || authData != auth) return false
        balance = amount
        return true
    }

    private fun resetAccount() {
        email = ""
        planName = ""
        resetDay = 0
        expiredAt = 0L
        balance = 0
        v2boardProfileUuid = ""
    }

    @Synchronized
    fun clear() {
        authData = ""
        userToken = ""
        // Keep the account-specific mappings, never the previous active identity.
        resetAccount()
    }

    companion object {
        private const val FILE_NAME = "v2board_session"
    }
}
