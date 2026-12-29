package com.github.kr328.clash.service.route

import java.security.MessageDigest

/** App identity is host-side only. UID is a runtime value, not a persisted binding. */
internal data class VerifiedAppIdentity(val packageName: String, val uid: Int, val signingSha256: String)

internal data class AppIdentityRecord(
    val packageName: String,
    val uid: Int,
    val sharedUserId: String?,
    val system: Boolean,
    val installed: Boolean,
    val enabled: Boolean,
    val signingCertificates: List<ByteArray>?,
)

/** Narrow, testable host adapter. No Android or engine dependency. */
internal interface AppIdentitySource {
    fun eligibleUid(uid: Int): Boolean
    fun exactPackage(name: String): AppIdentityRecord?
    fun packagesForUid(uid: Int): List<String>?
}

internal object AppIdentityVerifier {
    private val packagePattern = Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+")
    internal fun validPackage(name: String): Boolean = name.length <= 255 && packagePattern.matches(name)

    /** Digest the *current* APK signer set, not historical signers accepted for upgrades.
     * Hash each certificate, sort exact digest encodings, domain-separate the set hash.
     * Stable ordering for multi-signer packages; rotation changes the identity. */
    fun signerDigest(certificates: List<ByteArray>?): String? {
        if (certificates == null || certificates.size !in 1..16 ||
            certificates.any { it.isEmpty() || it.size > 256 * 1024 }) return null
        fun sha(bytes: ByteArray) = MessageDigest.getInstance("SHA-256").digest(bytes)
        fun hex(bytes: ByteArray) = bytes.joinToString("") { (it.toInt() and 255).toString(16).padStart(2,'0') }
        val hashes = certificates.map { hex(sha(it)) }.sorted()
        if (hashes.distinct().size != hashes.size) return null
        val payload = "lxseek-app-current-signers-v1:" + hashes.size + ":" + hashes.joinToString(":")
        return hex(sha(payload.toByteArray(Charsets.US_ASCII)))
    }

    fun resolve(source: AppIdentitySource, name: String): VerifiedAppIdentity? {
        if (!validPackage(name)) return null
        return try {
            val app = source.exactPackage(name) ?: return null
            if (app.packageName != name || !source.eligibleUid(app.uid) ||
                !app.sharedUserId.isNullOrBlank() || app.system || !app.installed || !app.enabled ||
                source.packagesForUid(app.uid)?.singleOrNull() != name) return null
            val signer = signerDigest(app.signingCertificates) ?: return null
            VerifiedAppIdentity(name, app.uid, signer)
        } catch (_: Exception) { null }
    }
}

/** Identity handoff is atomic and owner-bound. Old work cannot install or verify
 * an app in a newer policy, and removal invalidates in-flight reads too. */
internal class AppPurposeFence {
    internal data class Policy(val profile: String, val revision: String, val byUid: Map<Int, VerifiedAppIdentity>)
    internal data class State(val owner: Any?, val policy: Policy?)
    @Volatile private var current = State(null, null)

    @Synchronized fun bind(owner: Any) { current = State(owner, null) }
    @Synchronized fun unbind(owner: Any) {
        if (current.owner === owner) current = State(null, null)
    }
    @Synchronized fun invalidate() { current = State(current.owner, null) }
    @Synchronized fun beginInstall(): State {
        val stage = State(current.owner, null)
        current = stage
        return stage
    }
    @Synchronized fun publish(stage: State, profile: String, revision: String,
                              identities: List<VerifiedAppIdentity>): Set<String> {
        if (current !== stage || stage.owner == null) return emptySet()
        val uidCounts = identities.groupingBy { it.uid }.eachCount()
        val nameCounts = identities.groupingBy { it.packageName }.eachCount()
        val unique = identities.filter { uidCounts[it.uid] == 1 && nameCounts[it.packageName] == 1 }
        current = State(stage.owner, Policy(profile, revision, unique.associateBy { it.uid }))
        return unique.mapTo(mutableSetOf()) { it.packageName }
    }
    @Synchronized fun invalidatePackage(owner: Any, name: String?, uid: Int?) {
        if (current.owner !== owner) return
        // Also supersede an in-progress install; no late verification from
        // before a package event can be republished after the event.
        val policy = current.policy
        current = State(owner, policy?.copy(byUid = policy.byUid.filterValues {
            if (name == null && uid == null) false else it.packageName != name && it.uid != uid
        }))
    }
    fun snapshot(owner: Any, profile: String, revision: String): State? {
        val state = current
        val policy = state.policy ?: return null
        return state.takeIf { it.owner === owner && policy.profile == profile &&
            policy.revision == revision && policy.byUid.isNotEmpty() }
    }
    @Synchronized fun revokeIfCurrent(state: State, uid: Int) {
        if (current !== state) return
        val policy = state.policy ?: return
        current = State(state.owner, policy.copy(byUid = policy.byUid - uid))
    }
    fun isPublished(profile: String, revision: String, identity: VerifiedAppIdentity): Boolean {
        val policy = current.policy ?: return false
        return policy.profile == profile && policy.revision == revision && policy.byUid[identity.uid] == identity
    }
    fun hasLiveOwner(): Boolean = current.owner != null
    fun isCurrent(state: State): Boolean = current === state
}
