package com.github.kr328.clash.service.route

import com.github.kr328.clash.core.rust.RustPurposeAppBinding
import com.github.kr328.clash.core.rust.RustPurposeLoadedReceipt
import com.github.kr328.clash.core.rust.RustPurposeWebsites
import com.github.kr328.clash.service.model.PurposeDomainCatalog
import kotlinx.serialization.json.*

/** Pure transaction projection. Legacy Go choices are visible but require
 * explicit Rust confirmation: their fingerprints cannot prove equivalence. */
internal object RustLocalPolicyService {
    const val MAX_APPS = 64
    val STALE = "0".repeat(64)

    fun projectWebsites(policy: LocalPurposePolicy) =
        policy.copy(routes = policy.routes.map { it.copy(fingerprint = STALE) })

    fun projectApps(policy: LocalAppPolicy) =
        policy.copy(engine = "rust", routes = policy.routes.map { it.copy(fingerprint = STALE) })

    /** Project the service's own catalogue for checking native output only.
     * A saved child, even if stale, shadows the category's target. */
    fun websites(source: String, bindings: List<LocalPurposeBinding>): RustPurposeWebsites {
        val rows = bindings.map {
            require(LocalPurposePolicy.acceptsPurpose(it.purpose))
            RustPurposeWebsites.Row(it.purpose, it.group, if (it.source == source) it.fingerprint else STALE)
        }
        val indices = rows.indices.associateBy { rows[it].purpose }
        require(indices.size == rows.size)
        val domains = buildList {
            addAll(rows.mapIndexedNotNull { i, row ->
                LocalPurposePolicy.websiteHost(row.purpose)?.let { RustPurposeWebsites.Domain(i, it) }
            }.sortedBy { it.pattern })
            for (id in LocalPurposePolicy.purposes) {
                val index = indices[id] ?: when (id) {
                    "openai", "claude", "gemini" -> indices["ai"]
                    "youtube", "netflix", "disneyplus" -> indices["streaming"]
                    else -> null
                } ?: continue
                for (pattern in PurposeDomainCatalog.patterns(id)) add(RustPurposeWebsites.Domain(index, pattern))
            }
        }
        return RustPurposeWebsites(rows, domains)
    }

    fun request(profileId: String, revision: String, sourceDigest: String,
                websites: RustPurposeWebsites, apps: List<RustPurposeAppBinding>): String =
        buildJsonObject {
            put("profileId", profileId); put("revision", revision); put("sourceDigest", sourceDigest)
            // Keep stale child website entries in the request: the compiler
            // must suppress otherwise-inherited category routes for that child.
            putJsonArray("websites") {
                websites.rows.forEach { binding -> addJsonObject {
                    put("purpose", binding.purpose); put("group", binding.target)
                    put("fingerprint", binding.fingerprint)
                } }
            }
            putJsonArray("apps") {
                require(apps.size <= MAX_APPS)
                apps.forEach { binding -> addJsonObject {
                    put("packageName", binding.packageName); put("uid", binding.uid)
                    put("target", binding.target); put("fingerprint", binding.fingerprint)
                } }
            }
        }.toString().also { require(it.toByteArray(Charsets.UTF_8).size <= 384 * 1024) }

    /** A preserved, read-only overlay must not look editable merely because
     * the preview has saved rows or an empty policy. */
    fun websiteSnapshotStatus(error: String?, profilePresent: Boolean, wiringEnabled: Boolean,
                              statuses: List<String>, liveMode: String?): String = error ?: when {
        !profilePresent -> "unavailable"
        !wiringEnabled -> "unsupported"
        statuses.any { it == "invalid" } -> "invalid"
        statuses.isEmpty() -> "follow_subscription"
        liveMode == null -> "pending"
        liveMode != "rule" -> "inactive"
        statuses.all { it == "applied" } -> "applied"
        else -> "pending"
    }

    fun websiteStatus(live: RustPurposeLoadedReceipt, rows: List<LocalPurposeBinding>, index: Int): String =
        websiteStatus(live.mode, live.websiteStatus, live.sourceTargetFingerprints, rows, index)

    fun websiteStatus(mode: String, statuses: List<String>, fingerprints: Map<String, String>,
                      rows: List<LocalPurposeBinding>, index: Int): String {
        if (statuses.size != rows.size || index !in rows.indices) return "pending"
        val binding = rows[index]
        if (statuses[index] != "prepared" || fingerprints[binding.group] != binding.fingerprint) return "invalid"
        return if (mode == "rule") "applied" else "inactive"
    }

    fun appStatus(live: RustPurposeLoadedReceipt, requested: List<RustPurposeAppBinding>, index: Int): String =
        appStatus(live.mode, live.appStatus, live.sourceTargetFingerprints, live.expectedApps, live.verifiedApps,
            requested, index)

    fun appStatus(mode: String, statuses: List<String>, fingerprints: Map<String, String>,
                  expected: List<RustPurposeAppBinding>, verified: List<RustPurposeAppBinding>,
                  requested: List<RustPurposeAppBinding>, index: Int): String {
        if (statuses.size != requested.size || index !in requested.indices) return "pending"
        val binding = requested[index]
        if (statuses[index] != "prepared" || binding !in expected ||
            binding !in verified || fingerprints[binding.target] != binding.fingerprint)
            return "invalid"
        return if (mode == "rule") "applied" else "inactive"
    }
}
