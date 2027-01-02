package com.github.kr328.clash.common.log

/** Last operation actually entered, not a diagnosis of the remote cause.
 * Stable explicit codes; keep old values unchanged. */
enum class ProfileLoadStage(val code: Int) {
    ACTIVE_LOOKUP(1), IMPORTED_LOOKUP(2), BUNDLED_GEO(3), RUST_RELOAD_STOP(4),
    POLICY_SOURCE_READ(5), LOCAL_POLICY_READ(6), APP_POLICY_PREPARE(7),
    ROUTE_PAYLOAD(8), RUST_POLICY_REQUEST(9), RUST_POLICY_NATIVE_PREPARE(10),
    RUST_POLICY_RECEIPT_DECODE(11), RUST_START_WITH_PURPOSE(12), RUST_START_PROFILE(13),
    GO_START_PROFILE(14), ROUTE_LOAD_ACK(15), SELECTION_READ(16), SELECTION_RESTORE(17),
    RUST_TUN_ATTACH(18), RUST_PURPOSE_READBACK(19), READY_ACK(20),
    POST_LOAD_ACK(21), RUST_UNWIRED_POLICY(22), PROFILE_EDIT_RECHECK(23);
}

/** Exact service reasons only. Arbitrary exception text/parser lines never
 * retained, even when partly matching one of these strings. */
enum class ProfileFailureReason(val code: Int, private val key: String?) {
    UNKNOWN(0, null),
    MISSING(1, "vpn:rust:profile-missing"),
    SELECTION(2, "vpn:rust:profile-selection"),
    RELOAD(3, "vpn:rust:profile-reload"),
    RUNTIME(4, "vpn:rust:runtime"),
    CREDENTIALS(5, "subscription:rust:credentials"),
    PROTOCOL(6, "subscription:rust:protocol"),
    RULES(7, "subscription:rust:rules"),
    APP_ROUTES(8, "subscription:rust:app-routes"),
    WEBSITE_ROUTES(9, "subscription:rust:website-routes"),
    OPTIONS(10, "subscription:rust:options"),
    PROVIDERS(11, "subscription:rust:providers"),
    DNS(12, "subscription:rust:dns"),
    FORMAT(13, "subscription:rust:format"),
    GEO(14, "subscription:rust:geo"),
    LOADER(15, "subscription:rust:loader"),
    CORE(16, "subscription:rust:core"),
    DNS_ENABLE(17, "subscription:rust:dns:enable"),
    DNS_ENHANCED_MODE(18, "subscription:rust:dns:enhanced-mode"),
    DNS_FAKE_IP_RANGE(19, "subscription:rust:dns:fake-ip-range"),
    DNS_LISTEN(20, "subscription:rust:dns:listen"),
    DNS_IPV6(21, "subscription:rust:dns:ipv6"),
    DNS_FILTER(22, "subscription:rust:dns:filter"),
    DNS_NAMESERVER(23, "subscription:rust:dns:nameserver"),
    DNS_DEFAULT_NAMESERVER(24, "subscription:rust:dns:default-nameserver"),
    DNS_PROXY_NAMESERVER(25, "subscription:rust:dns:proxy-server-nameserver"),
    DNS_POLICY(26, "subscription:rust:dns:policy"),
    STORAGE_RECOVERY(27, "subscription:storage:recovery"),
    STORAGE(28, "subscription:storage"),
    NETWORK_SETTINGS(29, "vpn:rust:network-settings"),
    GO_PURPOSE_RESELECT(30, "purpose_routes_needs_reselect");

    companion object {
        fun fromReason(raw: String?): ProfileFailureReason =
            values().firstOrNull { it.key != null && it.key == raw } ?: UNKNOWN
    }
}

/** Reserved high numeric namespace in the existing PROFILE_FAILED detail:
 * legacy empty/0..999 remain readable without inventing failure context. */
data class ProfileLoadFailure(val stage: ProfileLoadStage, val reason: ProfileFailureReason) {
    val detail: Int get() = BASE + stage.code * STRIDE + reason.code
    val diagnosticText: String get() = "stage=" + stage.name + " reason=" + reason.name

    companion object {
        private const val BASE = 16_384
        private const val STRIDE = 64

        fun fromDetail(detail: Int?): ProfileLoadFailure? {
            if (detail == null || detail < BASE) return null
            val relative = detail - BASE
            val stage = ProfileLoadStage.values().firstOrNull { it.code == relative / STRIDE } ?: return null
            val reason = ProfileFailureReason.values().firstOrNull { it.code == relative % STRIDE } ?: return null
            return ProfileLoadFailure(stage, reason)
        }
    }
}
