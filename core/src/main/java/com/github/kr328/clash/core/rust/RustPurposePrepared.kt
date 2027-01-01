package com.github.kr328.clash.core.rust

import kotlinx.serialization.json.*

/** Prepared by the trusted offline compiler, after the service has verified package
 * identity/signing/VPN scope. Never send this object or its JSON over Binder/UI. */
data class RustPurposeAppBinding(
    val packageName: String,
    val uid: Int,
    val target: String,
    val fingerprint: String,
) {
    override fun toString(): String = "RustPurposeAppBinding"
}

/** Service-owned snapshot shared by the JNI request and the independent
 * receipt check. Keep names, hosts and fingerprints out of logs and Binder. */
class RustPurposeWebsites(val rows: List<Row>, val domains: List<Domain>) {
    class Row(val purpose: String, val target: String, val fingerprint: String)
    class Domain(val row: Int, val pattern: String)
}

internal data class RustPurposeRule(val type: String, val payload: String, val proxy: String) {
    override fun toString(): String = "RustPurposeRule"
}
internal data class RustPurposeTarget(val type: String, val members: List<String>, val fingerprint: String) {
    override fun toString(): String = "RustPurposeTarget"
}
internal class RustPurposePlan(
    val profileId: String,
    val revision: String,
    val sourceDigest: String,
    val runtimeDigest: String,
    val mode: String,
    val rules: List<RustPurposeRule>,
    val targets: Map<String, RustPurposeTarget>,
    val websiteStatus: List<String>,
    val appStatus: List<String>,
    val apps: List<RustPurposeAppBinding>,
) {
    fun guardFrame(): String = buildJsonObject {
        put("profileId", profileId)
        put("revision", revision)
        putJsonArray("bindings") {
            apps.forEach { app ->
                addJsonObject {
                    put("uid", app.uid)
                    put("packageName", app.packageName)
                    put("target", app.target)
                }
            }
        }
    }.toString()
}

/** Credentials stay in the ephemeral prepared string, not in a live receipt.
 * This decoder alone does not authorize/start a policy. */
class RustPurposePrepared private constructor(
    internal val yaml: String,
    internal val plan: RustPurposePlan,
) {
    val profileId: String get() = plan.profileId
    val revision: String get() = plan.revision
    val sourceDigest: String get() = plan.sourceDigest

    companion object {
        private const val MAX_WIRE = 16 * 1024 * 1024
        private const val MAX_YAML = 8 * 1024 * 1024
        private const val MAX_RULES = 32768
        private const val MAX_TARGETS = 8192
        private const val MAX_MEMBERS = 16384
        private const val MAX_APPS = 64
        private const val MAX_WEBSITES = 512
        private val uuid = Regex("[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}")
        private val digest = Regex("[0-9a-f]{64}")
        private val packageName = Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+")
        private val rowStates = setOf("prepared", "invalid", "needs_reselect", "identity_unverified")
        private val leafTypes = setOf(
            "hysteria2", "anytls", "vless", "http", "socks5",
            "ss", "vmess", "trojan", "tuic", "snell", "wireguard",
        )

        /** The caller supplies the exact profile, revision, source and local
         * rows used in the preparation request. */
        fun decode(
            wire: String, profileId: String, revision: String, sourceDigest: String,
            requestedApps: List<RustPurposeAppBinding>, websites: RustPurposeWebsites,
        ): RustPurposePrepared {
            try {
                require(wire.length <= MAX_WIRE && wire.toByteArray(Charsets.UTF_8).size <= MAX_WIRE)
                require(requestedApps.size <= MAX_APPS && websites.rows.size <= MAX_WEBSITES)
                require(websites.domains.size <= MAX_RULES)
                require(uuid.matches(profileId) && uuid.matches(revision) && digest.matches(sourceDigest))
                // Bounded even if a malformed compiler result nests hostile JSON.
                var depth = 0
                var quoted = false
                var escaped = false
                for (c in wire) {
                    if (escaped) escaped = false
                    else if (quoted && c == '\\') escaped = true
                    else if (c == '"') quoted = !quoted
                    else if (!quoted && (c == '{' || c == '[')) require(++depth <= 24)
                    else if (!quoted && (c == '}' || c == ']')) require(--depth >= 0)
                }
                require(!quoted && depth == 0)
                val root = Json.parseToJsonElement(wire) as? JsonObject ?: invalid()
                require(root.keys.all { it in setOf("ok", "error", "profileId", "revision", "sourceDigest",
                    "runtimeDigest", "mode", "yaml", "expected", "targets", "websiteStatus", "appStatus", "appliedApps") })
                require(root["ok"] == JsonPrimitive(true) &&
                    (root["error"] == null || root["error"] == JsonPrimitive("")))
                require(str(root, "profileId") == profileId && str(root, "revision") == revision &&
                    str(root, "sourceDigest") == sourceDigest)
                val runtimeDigest = str(root, "runtimeDigest")
                val mode = str(root, "mode")
                require(digest.matches(runtimeDigest) && mode in setOf("rule", "global"))
                val yaml = str(root, "yaml")
                require(yaml.isNotBlank() && yaml.length <= MAX_YAML)
                val bytes = yaml.toByteArray(Charsets.UTF_8)
                try {
                    require(bytes.size <= MAX_YAML && RustNodeShares.digestBytes(bytes) == runtimeDigest)
                } finally { bytes.fill(0) }
                val websiteState = states(root, "websiteStatus", websites.rows.size)
                val appState = states(root, "appStatus", requestedApps.size)
                val apps = arr(root, "appliedApps").let { values ->
                    require(values.size <= MAX_APPS)
                    values.map {
                        val row = obj(it)
                        require(row.keys == setOf("packageName", "uid", "target", "fingerprint"))
                        val uid = integer(row, "uid")
                        val pkg = str(row, "packageName")
                        val name = str(row, "target")
                        val fp = str(row, "fingerprint")
                        require(uid >= 10000 && pkg.length <= 255 && packageName.matches(pkg) &&
                            targetName(name) && digest.matches(fp))
                        RustPurposeAppBinding(pkg, uid, name, fp)
                    }
                }
                // No compiler-generated identity may exceed the user's exact verified request.
                val prepared = requestedApps.filterIndexed { i, _ -> appState[i] == "prepared" }
                require(prepared.size == apps.size && prepared.toSet() == apps.toSet() &&
                    apps.map { it.uid }.distinct().size == apps.size &&
                    apps.map { it.packageName.lowercase(java.util.Locale.ROOT) }.distinct().size == apps.size)

                val targets = obj(root["targets"]).let { values ->
                    require(values.size <= MAX_TARGETS)
                    var memberCount = 0L
                    values.mapValues { (name, value) ->
                        require(targetName(name))
                        val target = obj(value)
                        require(target.keys == setOf("type", "members", "fingerprint"))
                        val type = str(target, "type")
                        val fp = str(target, "fingerprint")
                        val members = arr(target, "members").map(::string)
                        memberCount += members.size
                        require(memberCount <= MAX_MEMBERS && digest.matches(fp) &&
                            type in leafTypes + "select" &&
                            members.all(::targetName) && members.distinct().size == members.size)
                        require(if (type == "select") members.isNotEmpty() else members.isEmpty())
                        RustPurposeTarget(type, members, fp)
                    }
                }
                // Only true leaves and flat selectors, never dynamic groups/providers.
                targets.values.filter { it.type == "select" }.forEach { group ->
                    require(group.members.all { targets[it]?.type?.let(leafTypes::contains) == true })
                }
                require(apps.all { targets[it.target]?.fingerprint == it.fingerprint })

                val appRules = apps.associate { "((Uid,${it.uid}) && (ProcessName,${it.packageName}))" to it.target }.toMutableMap()
                var seenApp = false
                val rules = arr(root, "expected").let { values ->
                    require(values.size in 1..MAX_RULES)
                    values.mapIndexed { i, value ->
                        val row = obj(value)
                        require(row.keys == setOf("type", "payload", "proxy"))
                        val type = str(row, "type")
                        val payload = str(row, "payload")
                        val proxy = str(row, "proxy")
                        require(text(proxy, 1024) && proxy.isNotEmpty() && text(payload, 4096))
                        when (type) {
                            "AND" -> {
                                require(i != values.lastIndex && appRules.remove(payload) == proxy)
                                seenApp = true
                            }
                            "Domain", "DomainSuffix", "DomainKeyword", "DomainRegex", "DomainWildcard",
                            "GeoSite", "GeoIP", "SrcGeoIP", "IPCIDR", "SrcIPCIDR", "IPSuffix", "SrcIPSuffix",
                            "SrcPort", "DstPort", "InPort", "InName", "InType", "InUser", "Network", "DSCP" ->
                                require(!seenApp && i != values.lastIndex && payload.isNotEmpty())
                            "Match" -> require(i == values.lastIndex && payload.isEmpty())
                            else -> invalid()
                        }
                        RustPurposeRule(type, payload, proxy)
                    }
                }
                require(rules.last().type == "Match" && appRules.isEmpty())
                verifyWebsites(websites, websiteState, targets, rules, apps.size)
                return RustPurposePrepared(yaml, RustPurposePlan(profileId, revision, sourceDigest,
                    runtimeDigest, mode, rules, targets, websiteState, appState, apps))
            } catch (_: Exception) {
                // Never retain/echo parser exceptions: JSON contains credentials.
                throw IllegalStateException("Rust 分流准备结果无法验证，原配置未修改")
            }
        }

        private fun verifyWebsites(
            websites: RustPurposeWebsites, states: List<String>, targets: Map<String, RustPurposeTarget>,
            rules: List<RustPurposeRule>, appCount: Int,
        ) {
            // The service has already rejected unknown or duplicate website IDs.
            websites.rows.forEachIndexed { i, row ->
                val current = row.fingerprint.any { it != '0' } &&
                    targets[row.target]?.fingerprint == row.fingerprint
                require(states[i] == if (current) "prepared" else "needs_reselect")
            }
            // The native compiler owns the authored prefix. The local domain
            // block must end immediately before the verified apps and MATCH.
            var end = rules.lastIndex - appCount
            for (domain in websites.domains.asReversed()) {
                if (states[domain.row] != "prepared") continue
                require(end > 0)
                val rule = rules[--end]
                val type = if (domain.pattern.startsWith("*.")) "DomainSuffix" else "Domain"
                require(rule.type == type && rule.payload == domain.pattern.removePrefix("*.") &&
                    rule.proxy == websites.rows[domain.row].target)
            }
        }

        private fun states(root: JsonObject, key: String, count: Int): List<String> =
            arr(root, key).map(::string).also { require(it.size == count && it.all { v -> v in rowStates }) }
        private fun obj(e: JsonElement?): JsonObject = e as? JsonObject ?: invalid()
        private fun str(o: JsonObject, key: String): String = string(o[key])
        private fun string(e: JsonElement?): String = (e as? JsonPrimitive)?.takeIf { it.isString }?.content ?: invalid()
        private fun arr(o: JsonObject, key: String): JsonArray = o[key] as? JsonArray ?: invalid()
        private fun integer(o: JsonObject, key: String): Int =
            (o[key] as? JsonPrimitive)?.takeUnless { it.isString }?.intOrNull ?: invalid()
        private fun text(s: String, bytes: Int): Boolean =
            s.length <= bytes && s.toByteArray(Charsets.UTF_8).size <= bytes && s.none { it.isISOControl() }
        private fun targetName(s: String): Boolean =
            s.isNotEmpty() && text(s, 512) && s.trim() == s && s !in setOf("GLOBAL", "DIRECT", "REJECT") &&
                s.none { it in ",()" }
        private fun invalid(): Nothing = throw IllegalArgumentException("invalid purpose preparation")
    }
}

/** Real readback from this specific attached Rust engine. A non-Rule mode is
 * explicitly inactive. Prepared source fingerprints are NOT native credential
 * fingerprints; verified target type/membership plus loaded source digest bind
 * them to this static profile generation. Never claim that traffic used a route. */
class RustPurposeLoadedReceipt internal constructor(
    val profileId: String,
    val revision: String,
    val sourceDigest: String,
    val runtimeDigest: String,
    val mode: String,
    val sourceTargetFingerprints: Map<String, String>,
    val websiteStatus: List<String>,
    val appStatus: List<String>,
    val expectedApps: List<RustPurposeAppBinding>,
    val verifiedApps: List<RustPurposeAppBinding>,
)
